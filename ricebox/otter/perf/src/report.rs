use serde::Serialize;
use std::fmt::Write;

pub type Ns = u64;

#[derive(Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub label: String,
    #[serde(flatten)]
    pub measurement: Measurement,
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Measurement {
    Run(RunReport),
    Trace(TraceReport),
}

#[derive(Serialize)]
pub struct RunReport {
    pub program: String,
    pub sample_interval_ms: Option<u32>,
    pub requested_runs: u32,
    pub warmups: Vec<Run>,
    pub runs: Vec<Run>,
    pub median_successful_wall_ns: Option<Ns>,
    pub critical: Critical,
    pub next: Advice,
}

#[derive(Serialize)]
pub struct Run {
    pub outcome: Outcome,
    pub wall_ns: Ns,
    pub kernel_accounted_cpu: Option<Cpu>,
    pub sampler: Sampler,
    pub hot_processes: Vec<Hot>,
    pub timeline: Vec<Span>,
    pub timeline_omitted: usize,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Exit { code: u8 },
    Signal { number: i32 },
    LaunchError { message: String },
    MeasurementError { message: String },
}

impl Outcome {
    pub fn code(&self) -> u8 {
        match self {
            Self::Exit { code } => *code,
            Self::Signal { number } => (128 + number).clamp(1, 255) as u8,
            Self::LaunchError { .. } => 127,
            Self::MeasurementError { .. } => 2,
        }
    }
}

#[derive(Serialize)]
pub struct Cpu {
    pub user_ns: Ns,
    pub system_ns: Ns,
}

impl Cpu {
    pub fn total(&self) -> Ns {
        self.user_ns.saturating_add(self.system_ns)
    }
}

#[derive(Default, Serialize)]
pub struct Sampler {
    pub discovery: Option<&'static str>,
    pub backed_off_scans: u64,
    pub evidence: &'static str,
    pub scans: u64,
    pub scan_wall_ns: Ns,
    pub processes_seen: usize,
    pub cpu_observed_ns: Option<Ns>,
    pub clock_tick_ns: Option<Ns>,
    pub max_observed_live_processes: usize,
    pub discovery_read_failures: u64,
    pub scan_budget_hits: u64,
}

#[derive(Serialize)]
pub struct Hot {
    pub name: String,
    pub category: Option<String>,
    pub cpu_ns: Ns,
    pub count: usize,
}

#[derive(Serialize)]
pub struct Span {
    pub span_id: Option<String>,
    pub name: String,
    pub lane: String,
    pub start_ns: Ns,
    pub end_ns: Ns,
    pub evidence: &'static str,
}

#[derive(Serialize)]
pub struct TraceReport {
    pub envelope_ns: Option<Ns>,
    pub envelope_evidence: &'static str,
    pub complete_spans: usize,
    pub skipped_events: usize,
    pub incomplete_spans: usize,
    pub ignored_flow_events: usize,
    pub exclusive_cpu_evidence: &'static str,
    pub exclusive_cpu_unknown_spans: usize,
    pub hot_spans: Vec<Hot>,
    pub critical: Critical,
    pub timeline: Vec<Span>,
    pub timeline_omitted: usize,
    pub next: Advice,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Critical {
    Unobserved {
        reason: String,
    },
    Inconsistent {
        reason: String,
    },
    RecordedGraph {
        clock: String,
        span_ids: Vec<String>,
        work_ns: Ns,
        envelope_ns: Ns,
        unattributed_ns: Ns,
        declared_dependencies: usize,
        /// A counterfactual in a declared graph, rather than extrapolated wall time.
        candidate: Option<Candidate>,
    },
}

#[derive(Serialize)]
pub struct Candidate {
    pub span_id: String,
    pub work_reduction_if_removed_ns: Ns,
}

#[derive(Serialize)]
pub struct Advice {
    pub basis: &'static str,
    pub action: String,
}

pub const TIMELINE_LIMIT: usize = 128;
pub const HOT_LIMIT: usize = 12;

/// Workload labels aren't terminal control sequences.
pub fn clean(value: &str, limit: usize) -> String {
    let mut out: String = value
        .chars()
        .take(limit)
        .map(|c| {
            if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    if value.chars().nth(limit).is_some() {
        out.push('…');
    }
    out
}

pub fn time(ns: Ns) -> String {
    let (divisor, unit) = match ns {
        0..=999 => (1.0, "ns"),
        1000..=999_999 => (1e3, "µs"),
        1_000_000..=999_999_999 => (1e6, "ms"),
        _ => (1e9, "s"),
    };
    format!("{:.2} {unit}", ns as f64 / divisor)
}

fn draw(out: &mut String, spans: &[Span], wall: Ns, heading: &str, path: &[String]) {
    if spans.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n{heading}   0 → {}", time(wall));
    const WIDTH: usize = 32;
    let at = |n: Ns| ((n as u128 * WIDTH as u128 / wall.max(1) as u128) as usize).min(WIDTH - 1);
    let on_path = |s: &Span| s.span_id.as_ref().is_some_and(|id| path.contains(id));
    let mut chosen: Vec<_> = spans.iter().collect();
    chosen.sort_by_key(|x| {
        (
            std::cmp::Reverse(on_path(x)),
            std::cmp::Reverse(x.end_ns - x.start_ns),
            x.start_ns,
        )
    });
    chosen.truncate(8);
    chosen.sort_by_key(|x| x.start_ns);
    for s in chosen {
        let left = at(s.start_ns);
        let right = at(s.end_ns);
        let bar = format!(
            "{}{}{}",
            " ".repeat(left),
            "━".repeat(right.saturating_sub(left) + 1),
            " ".repeat(WIDTH - right - 1)
        );
        let mark = if on_path(s) { ">" } else { " " };
        let _ = writeln!(
            out,
            " {mark}[{bar}] {}  {}",
            clean(&s.name, 52),
            clean(&s.lane, 32)
        );
    }
    if spans.len() > 8 {
        let _ = writeln!(out, "  … use --json for the timeline sample");
    }
}

fn hot(out: &mut String, rows: &[Hot], heading: &str) {
    if rows.is_empty() {
        let _ = writeln!(out, "\nHOT CPU   unobserved");
        return;
    }
    let _ = writeln!(out, "\nHOT CPU   {heading}");
    for h in rows.iter().take(6) {
        let _ = writeln!(
            out,
            "  {:>12}  {}{}  (×{})",
            time(h.cpu_ns),
            clean(&h.name, 56),
            h.category
                .as_ref()
                .map(|c| format!(" [{}]", clean(c, 24)))
                .unwrap_or_default(),
            h.count
        );
    }
}

fn critical(out: &mut String, state: &Critical) {
    match state {
        Critical::Unobserved { reason } | Critical::Inconsistent { reason } => {
            let label = if matches!(state, Critical::Inconsistent { .. }) {
                "inconsistent"
            } else {
                "unobserved"
            };
            let _ = writeln!(out, "\nCRITICAL   {label}: {}", clean(reason, 220));
        }
        Critical::RecordedGraph {
            span_ids,
            work_ns,
            envelope_ns,
            unattributed_ns,
            ..
        } => {
            let labels = span_ids
                .iter()
                .take(10)
                .map(|x| clean(x, 30))
                .collect::<Vec<_>>();
            let _ = writeln!(out, "\nCRITICAL WORK   recorded dependencies only");
            let _ = writeln!(
                out,
                "  {}{}",
                labels.join(" → "),
                if span_ids.len() > 10 { " → …" } else { "" }
            );
            let _ = writeln!(
                out,
                "  {} summed spans / {} endpoint wall / {} unattributed",
                time(*work_ns),
                time(*envelope_ns),
                time(*unattributed_ns)
            );
        }
    }
}

pub fn human(report: &Report) -> String {
    let mut out = String::new();
    match &report.measurement {
        Measurement::Run(r) => {
            let _ = writeln!(
                out,
                "OTTER / {}   {}",
                clean(&r.program, 56),
                clean(&report.label, 48)
            );
            for (i, run) in r.warmups.iter().chain(r.runs.iter()).enumerate() {
                let tag = if i < r.warmups.len() { "warmup" } else { "run" };
                let cpu = run
                    .kernel_accounted_cpu
                    .as_ref()
                    .map(|x| format!("  CPU {} accounted", time(x.total())))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "  {tag} {:>2}   wall {}{}   exit {}",
                    if tag == "warmup" {
                        i + 1
                    } else {
                        i + 1 - r.warmups.len()
                    },
                    time(run.wall_ns),
                    cpu,
                    run.outcome.code()
                );
                if let Outcome::LaunchError { message } | Outcome::MeasurementError { message } =
                    &run.outcome
                {
                    let _ = writeln!(out, "    {}", clean(message, 240));
                }
            }
            if let Some(m) = r.median_successful_wall_ns {
                let _ = writeln!(out, "  median wall of successful timed runs {}", time(m));
            }
            if let Some(last) = r.runs.last().or_else(|| r.warmups.last()) {
                hot(
                    &mut out,
                    &last.hot_processes,
                    "last run, sampled process CPU (lower bounds)",
                );
                let s = &last.sampler;
                if let Some(ms) = r.sample_interval_ms {
                    let _ = writeln!(out, "  sampler: {ms} ms target, {} scans, {} scan wall, {} read misses, {} capped scans, {} backed off",
                        s.scans, time(s.scan_wall_ns), s.discovery_read_failures, s.scan_budget_hits, s.backed_off_scans);
                }
                draw(
                    &mut out,
                    &last.timeline,
                    last.wall_ns,
                    "OBSERVED PROCESS PRESENCE (not CPU intervals)",
                    &[],
                );
            }
            critical(&mut out, &r.critical);
            let _ = writeln!(out, "\nMEASURE NEXT   {}", clean(&r.next.action, 310));
        }
        Measurement::Trace(t) => {
            let _ = writeln!(out, "OTTER / trace   {}", clean(&report.label, 48));
            let _ = writeln!(
                out,
                "  {} spans; {} incomplete; {} other events not used",
                t.complete_spans, t.incomplete_spans, t.skipped_events
            );
            if t.ignored_flow_events != 0 {
                let _ = writeln!(
                    out,
                    "  {} unbound flow records; not dependency edges",
                    t.ignored_flow_events
                );
            }
            if let Some(ns) = t.envelope_ns {
                let _ = writeln!(
                    out,
                    "  {} timestamp envelope, not an independently measured wall time",
                    time(ns)
                );
                let path = match &t.critical {
                    Critical::RecordedGraph { span_ids, .. } => span_ids.as_slice(),
                    _ => &[],
                };
                draw(
                    &mut out,
                    &t.timeline,
                    ns,
                    "OBSERVED TRACE SPANS (> recorded critical work)",
                    path,
                );
            }
            hot(
                &mut out,
                &t.hot_spans,
                "thread CPU exclusive of complete recorded children",
            );
            if t.exclusive_cpu_unknown_spans != 0 {
                let _ = writeln!(
                    out,
                    "  exclusive CPU unknown for {} spans",
                    t.exclusive_cpu_unknown_spans
                );
            }
            critical(&mut out, &t.critical);
            let _ = writeln!(out, "\nMEASURE NEXT   {}", clean(&t.next.action, 310));
        }
    }
    out
}
