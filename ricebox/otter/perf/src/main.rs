mod critical;
#[cfg(target_os = "linux")]
mod linux;
mod report;
mod trace;

use report::{Critical, Measurement, Report, RunReport};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
Usage: otter-perf run [--json] [--sample-ms N] [--warmup N] [--repeat N] [--label TEXT] -- COMMAND [ARG ...]
       otter-perf trace [--json] [--require-critical] [--label TEXT] TRACE.json

Run measures a local Linux workload without attaching to unrelated processes.
Trace reads Chrome Trace Event JSON; only an anchored, validated dependency graph gives critical work.
--sample-ms 20 is the default; 0 disables sampling but keeps wall time and kernel-accounted CPU.
--warmup and --repeat explicitly run the same command more than once; no caches are cleared.
The report is stdout, the measured command's output is stderr. Nonzero child status is propagated.
";

struct Options {
    json: bool,
    label: String,
    command: Command,
}

enum Command {
    Run {
        program: OsString,
        args: Vec<OsString>,
        sample_ms: u32,
        warmup: u32,
        repeat: u32,
    },
    Trace {
        path: PathBuf,
        require_critical: bool,
    },
}

fn parsed(args: Vec<OsString>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let mode = args.next().ok_or("expected run or trace")?;
    if mode != "run" && mode != "trace" {
        return Err("expected run or trace".into());
    }
    let running = mode == "run";
    let mut json = false;
    let mut label = "unspecified".to_string();
    let mut sample_ms = 20;
    let mut warmup = 0;
    let mut repeat = 1;
    let mut require_critical = false;
    let mut command = None;
    while let Some(flag) = args.next() {
        let text = flag.to_str().unwrap_or_default();
        match text {
            "--json" => json = true,
            "--label" => {
                let t = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .ok_or("--label expects UTF-8 text")?;
                if t.is_empty() || t.len() > 100 {
                    return Err("--label expects 1 to 100 bytes".into());
                }
                label = t;
            }
            "--sample-ms" | "--warmup" | "--repeat" if running => {
                let n = args
                    .next()
                    .and_then(|v| v.to_str()?.parse::<u32>().ok())
                    .ok_or_else(|| format!("{text} expects a nonnegative integer"))?;
                match text {
                    "--sample-ms" if n <= 1000 && (n == 0 || n >= 5) => sample_ms = n,
                    "--warmup" if n <= 50 => warmup = n,
                    "--repeat" if (1..=50).contains(&n) => repeat = n,
                    "--sample-ms" => return Err("--sample-ms must be 0 (off) or 5 to 1000".into()),
                    "--warmup" => return Err("--warmup must be 0 to 50".into()),
                    "--repeat" => return Err("--repeat must be 1 to 50".into()),
                    _ => unreachable!(),
                }
            }
            "--require-critical" if !running => require_critical = true,
            "--" if running => {
                let program = args.next().ok_or("expected COMMAND after --")?;
                if program.is_empty() {
                    return Err("expected a nonempty COMMAND".into());
                }
                command = Some(Command::Run {
                    program,
                    args: args.collect(),
                    sample_ms,
                    warmup,
                    repeat,
                });
                break;
            }
            _ if !running && !flag.to_string_lossy().starts_with('-') => {
                if args.len() != 0 {
                    return Err("place trace options before a single TRACE.json path".into());
                }
                command = Some(Command::Trace {
                    path: flag.into(),
                    require_critical,
                });
                break;
            }
            _ => return Err(format!("unexpected argument {:?}", flag)),
        }
    }
    let command = command.ok_or(if running {
        "expected -- COMMAND [ARG ...]"
    } else {
        "expected TRACE.json"
    })?;
    Ok(Options {
        json,
        label,
        command,
    })
}

#[cfg(target_os = "linux")]
fn workload(
    program: OsString,
    args: Vec<OsString>,
    sample_ms: u32,
    warmup: u32,
    repeat: u32,
) -> (Measurement, u8) {
    let program_name = Path::new(&program)
        .file_name()
        .unwrap_or(&program)
        .to_string_lossy()
        .into_owned();
    let mut warmups = Vec::new();
    let mut runs = Vec::new();
    let mut code = 0;
    for i in 0..warmup + repeat {
        let measured = linux::collect(&program, &args, sample_ms);
        code = measured.outcome.code();
        if i < warmup {
            warmups.push(measured);
        } else {
            runs.push(measured);
        }
        if code != 0 {
            break;
        }
    }
    let mut durations: Vec<_> = runs
        .iter()
        .filter(|r| r.outcome.code() == 0)
        .map(|r| r.wall_ns)
        .collect();
    durations.sort_unstable();
    let median_successful_wall_ns = if durations.is_empty() {
        None
    } else {
        let n = durations.len();
        let high = durations[n / 2];
        let low = durations[(n - 1) / 2];
        Some(low + (high - low) / 2)
    };
    let next = linux::advice(runs.last().or_else(|| warmups.last()));
    let critical = Critical::Unobserved { reason: "The process tree is an observation boundary, not a dependency graph. Import a trace with explicit endpoint and wait dependencies.".into() };
    (
        Measurement::Run(RunReport {
            program: program_name,
            sample_interval_ms: (sample_ms != 0).then_some(sample_ms),
            requested_runs: repeat,
            warmups,
            runs,
            median_successful_wall_ns,
            critical,
            next,
        }),
        code,
    )
}

fn execute(options: Options) -> Result<u8, String> {
    let (measurement, code) = match options.command {
        Command::Run {
            program,
            args,
            sample_ms,
            warmup,
            repeat,
        } => {
            #[cfg(target_os = "linux")]
            {
                workload(program, args, sample_ms, warmup, repeat)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (program, args, sample_ms, warmup, repeat);
                return Err(
                    "run capture currently requires Linux; trace import is portable".into(),
                );
            }
        }
        Command::Trace {
            path,
            require_critical,
        } => {
            let analysis = trace::read(&path)?;
            let code = if matches!(analysis.critical, Critical::Inconsistent { .. })
                || (require_critical
                    && !matches!(analysis.critical, Critical::RecordedGraph { .. }))
            {
                2
            } else {
                0
            };
            (Measurement::Trace(analysis), code)
        }
    };
    let report = Report {
        schema: "otter.perf/v1",
        label: options.label,
        measurement,
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    let write_error = |e: io::Error| format!("write report: {e}");
    if options.json {
        serde_json::to_writer(&mut out, &report).map_err(|e| format!("write report: {e}"))?;
        out.write_all(b"\n").map_err(write_error)?;
    } else {
        out.write_all(report::human(&report).as_bytes())
            .map_err(write_error)?;
    }
    out.flush().map_err(write_error)?;
    Ok(code)
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty()
        || (args.len() == 1 && (args[0] == "--help" || args[0] == "-h"))
        || (args.len() == 2 && (args[0] == "run" || args[0] == "trace") && args[1] == "--help")
    {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && args[0] == "--version" {
        println!("otter-perf {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match parsed(args).and_then(execute) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!(
                "otter-perf: {}\nUse --help for usage.",
                report::clean(&e, 300)
            );
            ExitCode::from(2)
        }
    }
}
