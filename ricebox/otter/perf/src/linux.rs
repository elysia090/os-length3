// Discover by same-UID PID/PPID/start tick, attribute counters only to this
// invocation's verified descendants. No attach, environment reads, or agent.
use crate::report::{Advice, Cpu, Hot, Ns, Outcome, Run, Sampler, Span, HOT_LIMIT, TIMELINE_LIMIT};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

type Pid = u32;
const PIDS_PER_SCAN: usize = 1_024;
const PROCESSES_PER_RUN: usize = 16_384;

#[derive(PartialEq, Eq, Copy, Clone, PartialOrd, Ord)]
struct ProcessId {
    pid: Pid,
    start_ticks: u64,
}
struct ProcStat {
    id: ProcessId,
    ppid: Pid,
    name: String,
    cpu_ticks: u64,
    zombie: bool,
}

/// The command (which can contain ')' and non-UTF8) is not examined for
/// unowned processes. Only the numeric identity and parent fields are used.
fn fields(pid: Pid, raw: &[u8]) -> Option<(&[u8], std::str::SplitAsciiWhitespace<'_>)> {
    let left = raw.iter().position(|&b| b == b'(')?;
    let right = raw.iter().rposition(|&b| b == b')')?;
    if right <= left
        || std::str::from_utf8(&raw[..left])
            .ok()?
            .trim()
            .parse::<Pid>()
            .ok()?
            != pid
    {
        return None;
    }
    Some((
        &raw[left + 1..right],
        std::str::from_utf8(&raw[right + 1..])
            .ok()?
            .split_ascii_whitespace(),
    ))
}
fn relation(pid: Pid, raw: &[u8]) -> Option<(Pid, ProcessId)> {
    let (_, mut f) = fields(pid, raw)?;
    let parent = f.nth(1)?.parse().ok()?;
    let birth = f.nth(17)?.parse().ok()?; // after ppid, fields 5..22
    Some((
        parent,
        ProcessId {
            pid,
            start_ticks: birth,
        },
    ))
}
fn stat(pid: Pid, raw: &[u8]) -> Option<ProcStat> {
    let (name, mut f) = fields(pid, raw)?;
    let zombie = f.next()? == "Z";
    let ppid = f.next()?.parse().ok()?;
    let u: u64 = f.nth(9)?.parse().ok()?; // fields 5..14: utime
    let s: u64 = f.next()?.parse().ok()?; // stime, not cutime/cstime
    let birth = f.nth(6)?.parse().ok()?; // starttime, field 22
    Some(ProcStat {
        id: ProcessId {
            pid,
            start_ticks: birth,
        },
        ppid,
        name: String::from_utf8_lossy(name).into_owned(),
        cpu_ticks: u.saturating_add(s),
        zombie,
    })
}

fn read_stat(pid: Pid) -> Option<ProcStat> {
    stat(pid, &fs::read(format!("/proc/{pid}/stat")).ok()?)
}

fn discover(uid: u32, info: &mut Sampler) -> BTreeMap<Pid, Vec<ProcessId>> {
    let mut children = BTreeMap::<Pid, Vec<ProcessId>>::new();
    let Ok(all) = fs::read_dir("/proc") else {
        info.discovery_read_failures += 1;
        return children;
    };
    let mut count = 0;
    for entry in all {
        let Ok(entry) = entry else {
            info.discovery_read_failures += 1;
            continue;
        };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<Pid>().ok())
        else {
            continue;
        };
        if count >= PIDS_PER_SCAN {
            info.scan_budget_hits += 1;
            break;
        }
        count += 1;
        if !entry.metadata().is_ok_and(|m| m.uid() == uid) {
            continue;
        }
        let Some((parent, id)) = fs::read(entry.path().join("stat"))
            .ok()
            .and_then(|b| relation(pid, &b))
        else {
            info.discovery_read_failures += 1;
            continue;
        };
        children.entry(parent).or_default().push(id);
    }
    children
}

struct Observation {
    first_name: String,
    last_name: String,
    first_ns: Ns,
    last_ns: Ns,
    cpu_ticks: u64,
}

#[derive(Default)]
struct Samples {
    info: Sampler,
    processes: BTreeMap<ProcessId, Observation>,
    root_id: Option<ProcessId>,
}

fn as_ns(d: Duration) -> Ns {
    d.as_nanos().min(Ns::MAX as u128) as Ns
}

impl Samples {
    fn scan(&mut self, root: Pid, uid: u32, start: Instant) {
        let t = Instant::now();
        let stamp = as_ns(t.duration_since(start));
        self.info.scans += 1;
        self.scan_tree(root, uid, stamp);
        self.info.scan_wall_ns = self.info.scan_wall_ns.saturating_add(as_ns(t.elapsed()));
    }

    fn scan_tree(&mut self, root: Pid, uid: u32, stamp: Ns) {
        let Some(proc) = read_stat(root) else {
            self.info.discovery_read_failures += 1;
            return;
        };
        if proc.ppid != std::process::id() || self.root_id.is_some_and(|id| id != proc.id) {
            self.info.discovery_read_failures += 1;
            return;
        }
        self.root_id = Some(proc.id);
        let children = discover(uid, &mut self.info);
        let mut pending = vec![proc];
        let mut seen = BTreeSet::from([root]);
        let mut live = 0;
        let mut capped = false;
        while let Some(p) = pending.pop() {
            live += usize::from(!p.zombie);
            let can_add = self.processes.len() < PROCESSES_PER_RUN;
            let slot = if can_add {
                Some(self.processes.entry(p.id).or_insert_with(|| Observation {
                    first_name: p.name.clone(),
                    last_name: p.name.clone(),
                    first_ns: stamp,
                    last_ns: stamp,
                    cpu_ticks: 0,
                }))
            } else {
                self.processes.get_mut(&p.id)
            };
            if let Some(s) = slot {
                s.last_name = p.name;
                s.last_ns = stamp;
                s.cpu_ticks = s.cpu_ticks.max(p.cpu_ticks);
            } else {
                capped = true;
            }
            if p.zombie {
                continue;
            }
            // Re-open only descendants and verify both parent and birth again:
            // the table may include an exited/re-parented or reused PID.
            for &id in children.get(&p.id.pid).into_iter().flatten() {
                if id.start_ticks < p.id.start_ticks || !seen.insert(id.pid) {
                    continue;
                }
                match read_stat(id.pid) {
                    Some(c) if c.ppid == p.id.pid && c.id == id => pending.push(c),
                    _ => self.info.discovery_read_failures += 1,
                }
            }
        }
        self.info.scan_budget_hits += u64::from(capped);
        self.info.max_observed_live_processes = self.info.max_observed_live_processes.max(live);
    }

    fn finish(mut self, wall: Ns, tick_hz: Option<u64>) -> (Sampler, Vec<Hot>, Vec<Span>, usize) {
        let mut groups = BTreeMap::<String, (Ns, usize)>::new();
        let mut spans = Vec::with_capacity(self.processes.len());
        let mut known: Ns = 0;
        self.info.processes_seen = self.processes.len();
        self.info.clock_tick_ns = tick_hz.map(|n| 1_000_000_000 / n);
        for (id, p) in self.processes {
            let name = if p.first_name == p.last_name {
                p.last_name
            } else {
                format!("{} → {}", p.first_name, p.last_name)
            };
            spans.push(Span {
                span_id: None,
                name: name.clone(),
                lane: format!("pid {}", id.pid),
                start_ns: p.first_ns.min(wall),
                end_ns: p.last_ns.min(wall),
                evidence: "between_process_observations",
            });
            if let Some(hz) = tick_hz {
                let ns = (p.cpu_ticks as u128 * 1_000_000_000 / u128::from(hz)).min(Ns::MAX as u128)
                    as Ns;
                known = known.saturating_add(ns);
                if ns != 0 {
                    let group = groups.entry(name).or_default();
                    group.0 = group.0.saturating_add(ns);
                    group.1 += 1;
                }
            }
        }
        self.info.cpu_observed_ns =
            (tick_hz.is_some() && self.info.processes_seen > 0).then_some(known);
        let mut hot: Vec<_> = groups
            .into_iter()
            .map(|(name, (cpu_ns, count))| Hot {
                name,
                cpu_ns,
                count,
                category: None,
            })
            .collect();
        hot.sort_by(|a, b| b.cpu_ns.cmp(&a.cpu_ns).then(a.name.cmp(&b.name)));
        hot.truncate(HOT_LIMIT);
        spans.sort_by(|a, b| {
            (b.end_ns - b.start_ns)
                .cmp(&(a.end_ns - a.start_ns))
                .then(a.start_ns.cmp(&b.start_ns))
                .then(a.lane.cmp(&b.lane))
        });
        let omitted = spans.len().saturating_sub(TIMELINE_LIMIT);
        spans.truncate(TIMELINE_LIMIT);
        (self.info, hot, spans, omitted)
    }
}

fn watch(root: Pid, start: Instant, every: Duration, stop: Receiver<()>) -> Samples {
    let mut samples = Samples::default();
    samples.info.evidence = "sampled_process_lower_bound";
    samples.info.discovery = Some("same_uid_proc_parent_snapshot");
    // SAFETY: geteuid has no pointers or side effects.
    let uid = unsafe { libc::geteuid() };
    while matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
        let tick = Instant::now();
        samples.scan(root, uid, start);
        let spent = tick.elapsed();
        let interval = every.max(spent.saturating_mul(4));
        samples.info.backed_off_scans += u64::from(interval > every);
        match stop.recv_timeout(interval.saturating_sub(spent)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => break,
        }
    }
    samples
}

fn ticks() -> Option<u64> {
    // SAFETY: sysconf takes a constant and neither dereferences nor retains pointers.
    let n = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(n)
        .ok()
        .filter(|&hz| (1..=1_000_000_000).contains(&hz))
}

fn time_value(v: libc::timeval) -> Ns {
    (v.tv_sec as Ns)
        .saturating_mul(1_000_000_000)
        .saturating_add((v.tv_usec as Ns).saturating_mul(1_000))
}

fn wait(pid: libc::pid_t) -> io::Result<(Outcome, Cpu)> {
    loop {
        let mut r = std::mem::MaybeUninit::<libc::rusage>::uninit();
        let mut status = 0;
        // SAFETY: This is our un-reaped direct child. Both outputs are valid
        // mutable stack locations, read only after wait4 succeeds.
        let rc = unsafe { libc::wait4(pid, &mut status, 0, r.as_mut_ptr()) };
        if rc == pid {
            // SAFETY: wait4 returned this child's initialized usage record.
            let r = unsafe { r.assume_init() };
            let outcome = if libc::WIFEXITED(status) {
                Outcome::Exit {
                    code: libc::WEXITSTATUS(status) as u8,
                }
            } else if libc::WIFSIGNALED(status) {
                Outcome::Signal {
                    number: libc::WTERMSIG(status),
                }
            } else {
                // A traced child can report a stop. It has not been reaped.
                continue;
            };
            return Ok((
                outcome,
                Cpu {
                    user_ns: time_value(r.ru_utime),
                    system_ns: time_value(r.ru_stime),
                },
            ));
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

pub fn collect(program: &OsStr, args: &[std::ffi::OsString], sample_interval_ms: u32) -> Run {
    let no_samples = |reason| Sampler {
        evidence: reason,
        ..Sampler::default()
    };
    let empty = |outcome, wall_ns| Run {
        outcome,
        wall_ns,
        kernel_accounted_cpu: None,
        sampler: no_samples("unavailable"),
        hot_processes: vec![],
        timeline: vec![],
        timeline_omitted: 0,
    };
    // Reports go to stdout; the measured program cannot contaminate JSON. Keep
    // its stdin/stderr attached and give its output a duplicate of our stderr.
    let fd = match io::stderr().as_fd().try_clone_to_owned() {
        Ok(fd) => fd,
        Err(e) => {
            return empty(
                Outcome::LaunchError {
                    message: e.to_string(),
                },
                0,
            )
        }
    };
    let mut cmd = Command::new(program);
    cmd.args(args).stdout(Stdio::from(fd));
    let start = Instant::now();
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return empty(
                Outcome::LaunchError {
                    message: e.to_string(),
                },
                as_ns(start.elapsed()),
            )
        }
    };
    let pid = child.id();
    let (stop, receive) = mpsc::channel();
    let worker = (sample_interval_ms != 0).then(|| {
        std::thread::Builder::new()
            .name("otter-proc".into())
            .spawn(move || {
                watch(
                    pid,
                    start,
                    Duration::from_millis(u64::from(sample_interval_ms)),
                    receive,
                )
            })
    });
    // No sleep interval in the measured exit path, even for short commands.
    let result = wait(pid as libc::pid_t);
    let wall_ns = as_ns(start.elapsed());
    let _ = stop.send(());
    let samples = match worker {
        Some(Ok(t)) => t.join().ok(),
        _ => None,
    };
    let (outcome, cpu) = match result {
        Ok(found) => found,
        Err(e) => {
            let _ = child.wait(); // cleanup only, never the timing path
            return empty(
                Outcome::MeasurementError {
                    message: e.to_string(),
                },
                wall_ns,
            );
        }
    };
    let (sampler, hot_processes, timeline, timeline_omitted) = samples
        .map(|s| s.finish(wall_ns, ticks()))
        .unwrap_or_else(|| {
            (
                no_samples(if sample_interval_ms == 0 {
                    "disabled"
                } else {
                    "unavailable"
                }),
                vec![],
                vec![],
                0,
            )
        });
    Run {
        outcome,
        wall_ns,
        kernel_accounted_cpu: Some(cpu),
        sampler,
        hot_processes,
        timeline,
        timeline_omitted,
    }
}

pub fn advice(last: Option<&Run>) -> Advice {
    if let Some(run) = last {
        if run.outcome.code() != 0 {
            return Advice { basis: "observed_outcome", action: "Compare only successful runs; this one did not establish a successful end-to-end latency.".into() };
        }
        let tracked = run.sampler.cpu_observed_ns.unwrap_or(0);
        let cpu = run
            .kernel_accounted_cpu
            .as_ref()
            .map(Cpu::total)
            .unwrap_or(0);
        if let Some(top) = run.hot_processes.first() {
            if cpu <= run.wall_ns / 2 {
                return Advice { basis: "kernel_cpu_and_wall", action: format!(
                    "CPU accounts for at most half of wall time. A trace of I/O, waits or off-process work would distinguish causes; sampled CPU in {} alone cannot.",top.name) };
            }
            if tracked >= cpu / 2 {
                return Advice { basis: "sampled_process_cpu_lower_bound", action: format!(
                    "{} has the most observed exclusive process CPU ({} observed processes). For a wall-time comparison, vary only its cost, count or overlap and use the same inputs and outputs.", top.name, top.count) };
            }
        }
        if cpu > run.wall_ns / 2 {
            return Advice { basis: "kernel_cpu_with_incomplete_attribution", action:
                "CPU is substantial but not attributable here. Use a shorter --sample-ms, a longer representative command, or a trace with thread CPU timestamps; verify overhead with --sample-ms 0.".into() };
        }
        return Advice { basis: "kernel_cpu_and_wall", action:
            "Look for waits or work outside the sampled child tree. Use an anchored dependency trace before attributing unobserved time to a command.".into() };
    }
    Advice {
        basis: "unobserved",
        action: "Run a representative command before ranking bottlenecks.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comm_and_does_not_count_child_cpu() {
        let s = stat(
            7,
            b"7 (odd ) name) S 6 7 7 0 0 0 0 0 0 0 12 8 99999 99999 20 0 1 0 231",
        )
        .unwrap();
        assert_eq!(s.name, "odd ) name");
        assert_eq!((s.ppid, s.id.start_ticks, s.cpu_ticks), (6, 231, 20));
        let raw = b"7 (odd ) name) S 6 7 7 0 0 0 0 0 0 0 12 8 99999 99999 20 0 1 0 231";
        assert_eq!(
            relation(7, raw).map(|(p, id)| (p, id.start_ticks)),
            Some((6, 231))
        );
    }
}
