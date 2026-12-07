//! Native hosts run separate synchronous core calls on different blocking workers.
use super::{answer, answering};
use crate::shipto::{self, Failure};
use serde_json::{json, Value};
use std::{sync::Barrier, thread};

/// Pause after A has heard its refusal but before its API reply is formed; B finishes in between.
fn interrupted(code: u16, detail: &Value, other: impl FnOnce() -> Value) -> (Value, Value) {
    let gate = Barrier::new(2);
    thread::scope(|s| {
        let a = s.spawn(|| answering(|| {
            let message = shipto::refused_in(code, detail);
            gate.wait();
            gate.wait();
            Err(message)
        }));
        gate.wait();
        let b = other();
        gate.wait();
        (a.join().unwrap(), b)
    })
}

#[test]
fn local_success_cannot_clear_another_workers_remote_error() {
    let detail = json!({"rule":"bytes","operation":"A"});
    let (a, local) = interrupted(402, &detail, || answer("prompt_bundle", &json!({})));
    assert!(local.get("ok").is_some());
    assert_eq!((a["status"].as_u64(), &a["detail"]), (Some(402), &detail));
}

#[test]
fn identical_remote_messages_do_not_exchange_details_or_kinds() {
    let a_detail = json!({"rule":"bytes","operation":"A"});
    let b_detail = json!({"rule":"bytes","operation":"B"});
    let (a, b) = interrupted(402, &a_detail, || answering(|| Err(shipto::refused_in(402, &b_detail))));
    assert_eq!(a["error"], b["error"]);
    assert_eq!((&a["status"], &a["detail"]), (&json!(402), &a_detail));
    assert_eq!((&b["status"], &b["detail"]), (&json!(402), &b_detail));

    let unavailable = json!({"files":false,"operation":"A"});
    let (a, b) = interrupted(503, &unavailable, || answering(|| Err(shipto::refused_in(401, &json!({})))));
    assert_eq!((&a["status"], &a["detail"]), (&json!(503), &unavailable));
    assert_eq!((&b["status"], &b["detail"]), (&json!(401), &Value::Null)); // 401 deliberately reveals no body.
}

#[test]
fn each_answer_starts_empty_and_restores_its_callers_cli_failure() {
    let first = json!({"rule":"bytes","operation":"outside"});
    let message = shipto::refused_in(402, &first);
    let nested = answering(|| Err(message.clone()));
    assert_eq!(nested, json!({"error":message})); // Same words are not evidence of a Remote refusal.
    assert_eq!(shipto::last_failure(), Some((Failure::Status(402), message)));
    assert_eq!(shipto::last_detail(), first);
    shipto::forget_failure();
}

#[test]
fn a_second_refusal_between_reading_kind_and_detail_cannot_split_the_first() {
    let gate = Barrier::new(2);
    let a_detail = json!({"files":false,"operation":"A"});
    let b_detail = json!({"rule":"bytes","operation":"B"});
    let (a, b) = thread::scope(|s| {
        let a = s.spawn(|| {
            answering(|| {
                let message = shipto::refused_in(503, &a_detail);
                let kind = shipto::last_failure();
                gate.wait();
                gate.wait();
                // Standalone synchronous callers can still read these separately.
                assert_eq!(kind, Some((Failure::Status(503), message.clone())));
                assert_eq!(shipto::last_detail(), a_detail);
                Err(message)
            })
        });
        gate.wait();
        let b = answering(|| Err(shipto::refused_in(402, &b_detail)));
        gate.wait();
        (a.join().unwrap(), b)
    });
    assert_eq!((&a["status"], &a["detail"]), (&json!(503), &a_detail));
    assert_eq!((&b["status"], &b["detail"]), (&json!(402), &b_detail));
}
