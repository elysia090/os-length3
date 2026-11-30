use crate::critical::{analyze, elapsed, Task};
use crate::report::{
    time, Advice, Critical, Hot, Ns, Span, TraceReport, HOT_LIMIT, TIMELINE_LIMIT,
};
use serde_json::{Number, Value};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_EVENTS: usize = 250_000;

/// Convert the JSON number itself rather than a double (an epoch timestamp
/// may be too large for a double to preserve the difference between spans).
/// Chrome Trace Event timestamps are microseconds, regardless of displayTimeUnit.
fn ns(n: &Number) -> Option<i64> {
    let s = n.to_string();
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (s.as_str(), 0),
    };
    let (negative, digits) = mantissa
        .strip_prefix('-')
        .map_or((false, mantissa), |x| (true, x));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let digits = format!("{whole}{part}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let scale = i64::from(exponent) + 3 - part.len() as i64;
    let output_digits = digits.len() as i64 + scale;
    if output_digits <= 0 {
        return None;
    }
    if output_digits > 19 {
        return None;
    }
    let kept = digits.len().min(output_digits as usize);
    if digits[kept..].bytes().any(|b| b != b'0') {
        return None;
    }
    let mut v: i128 = digits[..kept].parse().ok()?;
    for _ in kept..output_digits as usize {
        v *= 10;
    }
    i64::try_from(if negative { -v } else { v }).ok()
}

fn decimal(v: &Value, key: &str) -> Option<i64> {
    ns(v[key].as_number()?)
}

#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Lane(i64, i64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Interval {
    start: i64,
    end: i64,
}

impl Interval {
    fn with_duration(start: i64, duration: i64) -> Option<Self> {
        (duration >= 0)
            .then(|| start.checked_add(duration))
            .flatten()
            .map(|end| Self { start, end })
    }
    fn until(start: i64, end: i64) -> Option<Self> {
        (start <= end).then_some(Self { start, end })
    }
    fn len(self) -> Ns {
        elapsed(self.start, self.end)
    }
    fn contains(self, other: Self) -> bool {
        self.start <= other.start && self.end >= other.end
    }
}

struct Event {
    lane: Lane,
    name: String,
    category: Option<String>,
    wall: Interval,
    cpu: Option<Interval>,
    id: Option<String>,
    clock: Option<String>,
    sequence: usize,
}

fn string(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::to_owned)
}
fn lane(v: &Value) -> Option<Lane> {
    Some(Lane(v["pid"].as_i64()?, v["tid"].as_i64()?))
}

fn event(
    v: &Value,
    lane: Lane,
    wall: Interval,
    cpu: Option<Interval>,
    sequence: usize,
) -> Option<Event> {
    let name = string(v, "name")?;
    let args = &v["args"];
    let cpu = cpu.filter(|c| c.len() <= wall.len());
    Some(Event {
        lane,
        name,
        category: string(v, "cat"),
        wall,
        cpu,
        id: string(args, "otter_id"),
        clock: string(args, "otter_clock"),
        sequence,
    })
}

#[derive(Default)]
struct Collected {
    events: Vec<Event>,
    skipped: usize,
    incomplete: usize,
    flows: usize,
    process: BTreeMap<i64, String>,
    thread: BTreeMap<Lane, String>,
}

fn collect(events: &[Value]) -> Collected {
    let mut c = Collected::default();
    let mut boundaries = BTreeMap::<Lane, Vec<(i64, usize, bool, &Value)>>::new();
    for (sequence, raw) in events.iter().enumerate() {
        match raw["ph"].as_str() {
            Some("X") => {
                let span = (|| {
                    let wall = Interval::with_duration(decimal(raw, "ts")?, decimal(raw, "dur")?)?;
                    let cpu = decimal(raw, "tts")
                        .zip(decimal(raw, "tdur"))
                        .and_then(|(start, dur)| Interval::with_duration(start, dur));
                    event(raw, lane(raw)?, wall, cpu, sequence)
                })();
                match span {
                    Some(s) => c.events.push(s),
                    None => c.incomplete += 1,
                }
            }
            Some(ph @ ("B" | "E")) => match lane(raw).zip(decimal(raw, "ts")) {
                Some((lane, stamp)) => {
                    boundaries
                        .entry(lane)
                        .or_default()
                        .push((stamp, sequence, ph == "B", raw))
                }
                None => c.incomplete += 1,
            },
            Some("M") => {
                if let Some(label) = string(&raw["args"], "name") {
                    match raw["name"].as_str() {
                        Some("process_name") => {
                            if let Some(pid) = raw["pid"].as_i64() {
                                c.process.insert(pid, label);
                            }
                        }
                        Some("thread_name") => {
                            if let Some(lane) = lane(raw) {
                                c.thread.insert(lane, label);
                            }
                        }
                        _ => {}
                    }
                }
                c.skipped += 1;
            }
            Some("s" | "t" | "f") => {
                c.skipped += 1;
                c.flows += 1;
            }
            _ => c.skipped += 1,
        }
    }
    for (lane, mut points) in boundaries {
        points.sort_by_key(|p| (p.0, p.1));
        let mut stack: Vec<(i64, usize, &Value)> = Vec::new();
        for (ts, seq, begin, raw) in points {
            if begin {
                stack.push((ts, seq, raw));
                continue;
            }
            let Some((start, source_seq, source)) = stack.pop() else {
                c.incomplete += 1;
                continue;
            };
            if raw["name"]
                .as_str()
                .is_some_and(|n| source["name"].as_str() != Some(n))
                || (raw["args"]["otter_clock"].is_string()
                    && source["args"]["otter_clock"] != raw["args"]["otter_clock"])
            {
                c.incomplete += 2;
                continue;
            }
            let cpu = decimal(source, "tts")
                .zip(decimal(raw, "tts"))
                .and_then(|(a, b)| Interval::until(a, b));
            match event(source, lane, Interval { start, end: ts }, cpu, source_seq) {
                Some(span) => c.events.push(span),
                None => c.incomplete += 2,
            }
        }
        c.incomplete += stack.len();
    }
    c
}

/// Exclusive of recorded children only. A timeline's elapsed intervals do
/// not by themselves say anything about execution on a CPU. On a comparable
/// thread clock each direct child's inclusive CPU interval is subtracted
/// exactly once. A missing child clock leaves the parent's exclusive CPU
/// unknown; ambiguous overlap cannot be apportioned.
fn exclusive(events: &[Event]) -> Vec<Option<Ns>> {
    let mut lanes = BTreeMap::<Lane, Vec<usize>>::new();
    for (i, event) in events.iter().enumerate() {
        lanes.entry(event.lane).or_default().push(i);
    }
    let mut result = vec![None; events.len()];
    for (_, mut order) in lanes {
        let mut calibration = None;
        if order
            .iter()
            .filter_map(|&i| events[i].clock.as_deref())
            .any(|c| calibration.replace(c).is_some_and(|old| old != c))
        {
            continue;
        }
        order.sort_by_key(|&i| {
            (
                events[i].wall.start,
                std::cmp::Reverse(events[i].wall.end),
                events[i].sequence,
            )
        });
        let mut stack: Vec<usize> = Vec::new();
        // A single-thread CPU clock is monotonic across observed intervals.
        let mut known_end = BTreeMap::<Option<usize>, i64>::new();
        let mut own = BTreeMap::<usize, Option<Ns>>::new();
        let mut bad = false;
        for &i in &order {
            let item = &events[i];
            while stack
                .last()
                .is_some_and(|&p| events[p].wall.end <= item.wall.start)
            {
                stack.pop();
            }
            let p = stack.last().copied();
            if p.is_some_and(|p| {
                !events[p].wall.contains(item.wall)
                    || (events[p].wall == item.wall && item.wall.len() != 0)
                    || (events[p].clock.is_some()
                        && item.clock.is_some()
                        && events[p].clock != item.clock)
            }) {
                bad = true;
                break;
            }
            if let Some(c) = item.cpu {
                if known_end.insert(p, c.end).is_some_and(|end| end > c.start)
                    || p.and_then(|k| events[k].cpu)
                        .is_some_and(|parent| !parent.contains(c))
                {
                    bad = true;
                    break;
                }
            }
            if let Some(parent) = p {
                if let Some(old) = own.get_mut(&parent) {
                    *old = item
                        .cpu
                        .and_then(|child| old.and_then(|v: Ns| v.checked_sub(child.len())));
                }
            }
            own.insert(i, item.cpu.map(Interval::len));
            if item.wall.len() != 0 {
                stack.push(i);
            }
        }
        if !bad {
            for (i, v) in own {
                result[i] = v;
            }
        }
    }
    result
}

pub fn read(path: &Path) -> Result<TraceReport, String> {
    if !std::fs::metadata(path)
        .map_err(|e| format!("stat trace: {e}"))?
        .is_file()
    {
        return Err("trace input must be a regular file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("read trace: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("trace exceeds 32 MiB; export a narrower capture".into());
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid trace JSON: {e}"))?;
    scan(&value)
}

fn scan(value: &Value) -> Result<TraceReport, String> {
    let entries = value
        .as_array()
        .or_else(|| value["traceEvents"].as_array())
        .ok_or("expected a Chrome Trace Event array or object containing traceEvents")?;
    if entries.len() > MAX_EVENTS {
        return Err("trace exceeds 250,000 records; export a narrower capture".into());
    }
    let c = collect(entries);
    let e = &c.events;
    let clocks = exclusive(e);
    let mut groups = BTreeMap::<_, (Ns, usize)>::new();
    let mut earliest = i64::MAX;
    let mut latest = i64::MIN;
    let mut tasks = Vec::new();
    for (i, span) in e.iter().enumerate() {
        if let Some(t) = clocks[i] {
            if t != 0 {
                let group = groups.entry((&span.name, &span.category)).or_default();
                group.0 = group.0.saturating_add(t);
                group.1 += 1;
            }
        }
        earliest = earliest.min(span.wall.start);
        latest = latest.max(span.wall.end);
        if let Some(id) = &span.id {
            tasks.push(Task {
                id,
                clock: span.clock.as_deref(),
                start: span.wall.start,
                end: span.wall.end,
            });
        }
    }
    let critical = analyze(&tasks, value.get("otter"));
    let path_ids: std::collections::BTreeSet<_> = match &critical {
        Critical::RecordedGraph { span_ids, .. } => span_ids.iter().map(String::as_str).collect(),
        _ => std::collections::BTreeSet::new(),
    };
    let (mut pick, omitted) = if e.len() <= TIMELINE_LIMIT {
        ((0..e.len()).collect::<Vec<_>>(), 0)
    } else {
        let mut pick = (0..e.len()).collect::<Vec<_>>();
        pick.sort_by_key(|&i| {
            (
                std::cmp::Reverse(e[i].id.as_deref().is_some_and(|id| path_ids.contains(id))),
                std::cmp::Reverse(e[i].wall.len()),
                e[i].wall.start,
                e[i].lane,
                e[i].sequence,
            )
        });
        pick.truncate(TIMELINE_LIMIT);
        (pick, e.len() - TIMELINE_LIMIT)
    };
    pick.sort_by_key(|&i| (e[i].wall.start, e[i].lane, e[i].sequence));
    let timeline = pick
        .into_iter()
        .map(|i| {
            let s = &e[i];
            let fallback = format!("{}:{}", s.lane.0, s.lane.1);
            let lane = c
                .thread
                .get(&s.lane)
                .or_else(|| c.process.get(&s.lane.0))
                .map_or(fallback.clone(), |title| format!("{title} ({fallback})"));
            Span {
                span_id: s.id.clone(),
                name: s.name.clone(),
                lane,
                start_ns: elapsed(earliest, s.wall.start),
                end_ns: elapsed(earliest, s.wall.end),
                evidence: "observed_trace_span",
            }
        })
        .collect();
    let mut hot_spans: Vec<_> = groups
        .into_iter()
        .map(|((name, category), (cpu_ns, count))| Hot {
            name: name.clone(),
            category: category.clone(),
            cpu_ns,
            count,
        })
        .collect();
    hot_spans.sort_by(|a, b| {
        b.cpu_ns
            .cmp(&a.cpu_ns)
            .then(a.name.cmp(&b.name))
            .then(a.category.cmp(&b.category))
    });
    hot_spans.truncate(HOT_LIMIT);
    let next = match &critical {
        Critical::RecordedGraph { candidate: Some(top), .. } => Advice { basis: "recorded_graph_counterfactual",
            action: format!("Vary only the duration of {} and measure endpoint wall again. In the recorded graph, setting that span to zero lowers the longest sum by {}, including alternate chains. Gaps are not modeled.",
                top.span_id, time(top.work_reduction_if_removed_ns)) },
        Critical::RecordedGraph { .. } => Advice { basis: "recorded_graph",
            action: "No tested single-span contrast reduces the recorded bound. More observations may distinguish tied chains or account for time at the joins.".into() },
        Critical::Inconsistent { .. } => Advice { basis: "invalid_dependency_evidence",
            action: "Fix the reported clock or dependency inconsistency before attributing endpoint wall time.".into() },
        Critical::Unobserved { .. } => match hot_spans.first() {
            Some(top) => Advice { basis: "recorded_exclusive_thread_cpu",
                action: format!("{} has the most recorded exclusive CPU. An endpoint trace with explicit dependencies would test whether that explains wall time.",top.name) },
            None => Advice { basis: "no_cpu_or_dependency_evidence",
                action: "Capture thread CPU timestamps for hot work and explicit dependencies for the endpoint path. Long elapsed spans alone do not establish either.".into() },
        },
    };
    let cpu = clocks.iter().filter(|v| v.is_some()).count();
    Ok(TraceReport {
        envelope_ns: (!e.is_empty()).then(|| elapsed(earliest, latest)),
        envelope_evidence: "trace_timestamp_envelope_not_end_to_end_wall",
        complete_spans: e.len(),
        skipped_events: c.skipped,
        incomplete_spans: c.incomplete,
        ignored_flow_events: c.flows,
        exclusive_cpu_evidence: if cpu == 0 {
            "unobserved"
        } else {
            "thread_cpu_exclusive_of_complete_recorded_children"
        },
        exclusive_cpu_unknown_spans: e.len() - cpu,
        hot_spans,
        critical,
        timeline,
        timeline_omitted: omitted,
        next,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_epoch_timestamps_without_losing_submicroseconds() {
        let n = serde_json::from_str::<Number>("1700000000000000.123").unwrap();
        assert_eq!(ns(&n), Some(1_700_000_000_000_000_123));
        assert_eq!(ns(&serde_json::from_str("2e-3").unwrap()), Some(2));
        assert_eq!(ns(&serde_json::from_str("-0.123").unwrap()), Some(-123));
        assert_eq!(ns(&serde_json::from_str("1.9e-3").unwrap()), None); // no false alignment from rounding
        assert_eq!(ns(&serde_json::from_str("1e308").unwrap()), None);
    }

    #[test]
    fn exclusive_cpu_validates_same_thread_and_subtracts_nested_work() {
        let r = scan(&json!({"traceEvents":[
            {"ph":"B","name":"outer","pid":1,"tid":1,"ts":100,"tts":20},
            {"ph":"X","name":"inner","pid":1,"tid":1,"ts":102,"dur":4,"tts":21,"tdur":3},
            {"ph":"X","name":"parallel","pid":2,"tid":1,"ts":101,"dur":4,"tts":3,"tdur":2},
            {"ph":"E","pid":1,"tid":1,"ts":110,"tts":27}
        ]}))
        .unwrap();
        assert_eq!(
            r.hot_spans
                .iter()
                .map(|h| (h.name.as_str(), h.cpu_ns))
                .collect::<Vec<_>>(),
            vec![("outer", 4000), ("inner", 3000), ("parallel", 2000)]
        );
        assert!(matches!(r.critical, Critical::Unobserved { .. }));
    }

    #[test]
    fn crossing_spans_and_missing_child_cpu_are_never_double_counted() {
        let r = scan(&json!([
            {"ph":"X","name":"a","pid":0,"tid":0,"ts":0,"dur":5,"tts":0,"tdur":3},
            {"ph":"X","name":"b","pid":0,"tid":0,"ts":4,"dur":3,"tts":2,"tdur":2},
            {"ph":"X","name":"parent","pid":1,"tid":0,"ts":1,"dur":9,"tts":1,"tdur":5},
            {"ph":"X","name":"missing","pid":1,"tid":0,"ts":2,"dur":3}
        ]))
        .unwrap();
        assert!(r.hot_spans.is_empty());
        assert_eq!(r.exclusive_cpu_unknown_spans, 4);
    }
}
