use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_otter-perf"))
}

fn report(out: &Output) -> Value {
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}\nstdout = {}\nstderr = {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(report["schema"], "otter.perf/v1");
    report
}

struct Trace(PathBuf);
impl Trace {
    fn new(value: &Value) -> Trace {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "otter-trace-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
        Trace(path)
    }
    fn run(&self, flags: &[&str]) -> Output {
        bin()
            .args(["trace", "--json"])
            .args(flags)
            .arg(&self.0)
            .output()
            .unwrap()
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn graph() -> Value {
    json!({
        "displayTimeUnit":"ns",
        "traceEvents":[
            {"ph":"X","name":"ready","pid":1,"tid":1,"ts":0,"dur":0,"args":{"otter_id":"ready"}},
            {"ph":"X","name":"slow compile","pid":2,"tid":1,"ts":2,"dur":6,"tts":1,"tdur":5,"args":{"otter_id":"slow"}},
            {"ph":"X","name":"fast compile","pid":3,"tid":1,"ts":2,"dur":3,"tts":1,"tdur":2,"args":{"otter_id":"fast"}},
            {"ph":"X","name":"link","pid":1,"tid":1,"ts":9,"dur":2,"tts":1,"tdur":1,"args":{"otter_id":"link"}},
            {"ph":"X","name":"reply","pid":1,"tid":1,"ts":12,"dur":1,"args":{"otter_id":"reply"}},
            {"ph":"X","name":"background","pid":4,"tid":1,"ts":1,"dur":25,"args":{"otter_id":"off"}},
            {"ph":"s","id":42,"pid":1,"tid":1,"ts":1},
            {"ph":"f","id":42,"pid":2,"tid":1,"ts":8}
        ],
        "otter":{"schema":"otter.trace/v1","clock":"demo-monotonic","start":"ready","finish":"reply",
            "dependencies":[["ready","slow"],["ready","fast"],["slow","link"],["fast","link"],["link","reply"]]}
    })
}

#[test]
fn overlapping_workers_join_without_counting_background_or_gaps() {
    let a = Trace::new(&graph()).run(&["--require-critical", "--label", "warm trial"]);
    assert!(a.status.success());
    let r = report(&a);
    assert_eq!(r["label"], "warm trial");
    assert_eq!(r["envelope_ns"], 26_000);
    assert_eq!(r["ignored_flow_events"], 2);
    assert_eq!(
        r["critical"],
        json!({
            "state":"recorded_graph","clock":"demo-monotonic","span_ids":["ready","slow","link","reply"],
            "work_ns":9000,"envelope_ns":13000,"unattributed_ns":4000,"declared_dependencies":5,
            "candidate":{"span_id":"slow","work_reduction_if_removed_ns":3000}
        })
    );
    assert_eq!(r["hot_spans"][0]["cpu_ns"], 5000);
    assert_eq!(r["next"]["basis"], "recorded_graph_counterfactual");
}

#[test]
fn absent_explicit_causality_is_unobserved_even_with_flows() {
    let mut input = graph();
    input.as_object_mut().unwrap().remove("otter");
    let path = Trace::new(&input);
    assert!(path.run(&[]).status.success());
    let out = path.run(&["--require-critical"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(report(&out)["critical"]["state"], "unobserved");
}

#[test]
fn mismatched_clocks_and_overlapping_dependencies_are_declined() {
    let mut other_clock = graph();
    other_clock["traceEvents"][1]["args"]["otter_clock"] = json!("elsewhere");
    let x = Trace::new(&other_clock).run(&[]);
    assert_eq!(x.status.code(), Some(2));
    assert_eq!(report(&x)["critical"]["state"], "inconsistent");
    assert!(report(&x)["critical"]["reason"]
        .as_str()
        .unwrap()
        .contains("unaligned clock"));
    let mut overlap = graph();
    overlap["traceEvents"][3]["ts"] = json!(7);
    let x = Trace::new(&overlap).run(&[]);
    assert_eq!(x.status.code(), Some(2));
    assert!(report(&x)["critical"]["reason"]
        .as_str()
        .unwrap()
        .contains("overlaps"));
}

#[test]
fn cycles_and_missing_endpoints_do_not_become_partial_paths() {
    let mut cycle = graph();
    cycle["traceEvents"].as_array_mut().unwrap().extend([
        json!({"ph":"X","name":"a","pid":5,"tid":1,"ts":1,"dur":0,"args":{"otter_id":"a"}}),
        json!({"ph":"X","name":"b","pid":6,"tid":1,"ts":1,"dur":0,"args":{"otter_id":"b"}}),
    ]);
    cycle["otter"]["dependencies"]
        .as_array_mut()
        .unwrap()
        .extend([json!(["a", "b"]), json!(["b", "a"])]);
    let out = Trace::new(&cycle).run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(report(&out)["critical"]["reason"]
        .as_str()
        .unwrap()
        .contains("cycle"));
    let mut missing = graph();
    missing["otter"]["finish"] = json!("not captured");
    assert_eq!(
        report(&Trace::new(&missing).run(&[]))["critical"]["state"],
        "inconsistent"
    );
}

#[test]
fn human_report_never_replays_terminal_controls_from_input() {
    let hostile = json!([{"ph":"X","name":"\u{1b}]52;c;--\u{7}","pid":1,"tid":1,"ts":1,"dur":2,"tts":0,"tdur":1}]);
    let trace = Trace::new(&hostile);
    let out = bin().arg("trace").arg(&trace.0).output().unwrap();
    assert!(out.status.success());
    assert!(!out.stdout.contains(&0x1b));
    assert!(!out.stdout.contains(&7));
}

#[cfg(target_os = "linux")]
#[test]
fn json_is_isolated_from_child_output_and_failure_stops_repetitions() {
    let out = bin()
        .args([
            "run",
            "--json",
            "--sample-ms",
            "0",
            "--repeat",
            "2",
            "--",
            "/bin/sh",
            "-c",
            "printf 'child output\\n'; exit 7",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(out.stderr, b"child output\n");
    let r = report(&out);
    assert_eq!(r["runs"].as_array().unwrap().len(), 1);
    assert_eq!(r["runs"][0]["sampler"]["evidence"], "disabled");
    assert_eq!(r["runs"][0]["outcome"], json!({"kind":"exit","code":7}));
    assert_eq!(r["critical"]["state"], "unobserved");
    assert!(r["median_successful_wall_ns"].is_null());
}

#[cfg(target_os = "linux")]
#[test]
fn warmups_and_successes_measured_separately_and_signals_propagate() {
    let out = bin()
        .args([
            "run",
            "--json",
            "--sample-ms",
            "0",
            "--warmup",
            "1",
            "--repeat",
            "2",
            "--",
            "/bin/true",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let r = report(&out);
    assert_eq!(r["warmups"].as_array().unwrap().len(), 1);
    assert_eq!(r["runs"].as_array().unwrap().len(), 2);
    assert!(r["median_successful_wall_ns"]
        .as_u64()
        .is_some_and(|t| t > 0));
    let out = bin()
        .args(["run", "--json", "--", "/bin/sh", "-c", "kill -TERM $$"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(143));
    assert_eq!(
        report(&out)["runs"][0]["outcome"],
        json!({"kind":"signal","number":15})
    );
}

#[cfg(target_os = "linux")]
#[test]
fn run_samples_detached_work_neither_by_name_nor_system_wide() {
    let output = bin()
        .args(["run", "--json", "--", "/bin/sh", "-c", "sleep 0.20 & wait"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let r = report(&output);
    let sampler = &r["runs"][0]["sampler"];
    assert!(sampler["scans"].as_u64().unwrap() > 0);
    assert!(sampler["processes_seen"].as_u64().unwrap() <= 2);
    assert_eq!(r["critical"]["state"], "unobserved");
}

fn gate(which: Option<&str>, duration_a_us: u64) -> Value {
    let emit = if which == Some("A") {
        duration_a_us
    } else {
        100_000
    };
    let mut value = json!({"traceEvents":[
        {"ph":"X","name":"input","pid":1,"tid":1,"ts":0,"dur":0,"args":{"otter_id":"input"}},
        {"ph":"X","name":"A","pid":2,"tid":1,"ts":0,"dur":duration_a_us,"args":{"otter_id":"A"}},
        {"ph":"X","name":"B","pid":3,"tid":1,"ts":0,"dur":100_000,"args":{"otter_id":"B"}},
        {"ph":"X","name":"output","pid":1,"tid":1,"ts":emit,"dur":0,"args":{"otter_id":"output"}}
    ]});
    if let Some(w) = which {
        value["otter"] = json!({"schema":"otter.trace/v1","clock":"known",
            "start":"input","finish":"output","dependencies":[["input",w],[w,"output"]]});
    }
    value
}

#[test]
fn identical_timelines_do_not_identify_the_dependency_gating_output() {
    let a = gate(Some("A"), 100_000);
    let b = gate(Some("B"), 100_000);
    assert_eq!(a["traceEvents"], b["traceEvents"]);
    let run = |t: Value| report(&Trace::new(&t).run(&[]));
    assert_eq!(run(gate(None, 100_000))["critical"]["state"], "unobserved");
    let ac = run(a);
    let bc = run(b);
    assert_eq!(ac["critical"]["span_ids"], json!(["input", "A", "output"]));
    assert_eq!(bc["critical"]["span_ids"], json!(["input", "B", "output"]));
    let a_only = run(gate(Some("A"), 60_000));
    let b_only = run(gate(Some("B"), 60_000));
    assert_eq!(a_only["critical"]["envelope_ns"], 60_000_000);
    assert_eq!(b_only["critical"]["envelope_ns"], 100_000_000);
    assert_eq!(a_only["envelope_ns"], b_only["envelope_ns"]); // B still runs even after output
}
