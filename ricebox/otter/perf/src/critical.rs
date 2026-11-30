use crate::report::{Candidate, Critical, Ns};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    schema: String,
    clock: String,
    start: String,
    finish: String,
    dependencies: Vec<[String; 2]>,
}

pub struct Task<'a> {
    pub id: &'a str,
    pub clock: Option<&'a str>,
    pub start: i64,
    pub end: i64,
}

impl Task<'_> {
    fn duration(&self) -> Ns {
        elapsed(self.start, self.end)
    }
}

pub fn elapsed(start: i64, end: i64) -> Ns {
    (i128::from(end) - i128::from(start)).max(0) as Ns
}

pub fn analyze(tasks: &[Task<'_>], metadata: Option<&serde_json::Value>) -> Critical {
    let Some(metadata) = metadata else {
        return Critical::Unobserved { reason: "No anchored dependency graph was declared; timestamp order and flow markers are not proof.".into() };
    };
    let model = match Contract::deserialize(metadata) {
        Ok(model) => model,
        Err(e) => {
            return Critical::Inconsistent {
                reason: format!("invalid otter.trace/v1 contract: {e}"),
            }
        }
    };
    if model.schema != "otter.trace/v1" {
        return Critical::Inconsistent {
            reason: "expected dependency annotation schema otter.trace/v1".into(),
        };
    }
    if model.clock.trim().is_empty() || model.dependencies.is_empty() || model.start == model.finish
    {
        return Critical::Unobserved { reason: "A common declared clock, distinct endpoint spans and explicit dependencies are required.".into() };
    }
    match graph(tasks, model) {
        Ok(result) => result,
        Err(reason) => Critical::Inconsistent { reason },
    }
}

fn graph(tasks: &[Task<'_>], c: Contract) -> Result<Critical, String> {
    const MAX_TASKS: usize = 20_000;
    const MAX_EDGES: usize = 100_000;
    if tasks.len() > MAX_TASKS || c.dependencies.len() > MAX_EDGES {
        return Err("declared graph exceeds 20,000 task IDs or 100,000 edges".into());
    }
    let mut ids = BTreeMap::new();
    for (i, task) in tasks.iter().enumerate() {
        if task.id.is_empty() || task.id.len() > 128 {
            return Err("invalid otter_id; expected 1 to 128 bytes".into());
        }
        if ids.insert(task.id, i).is_some() {
            return Err(format!(
                "duplicate span ID {:?} in the recorded graph",
                task.id
            ));
        }
    }
    let index = |id: &str| {
        ids.get(id)
            .copied()
            .ok_or_else(|| format!("missing complete span for ID {id:?}"))
    };
    let start = index(&c.start)?;
    let end = index(&c.finish)?;
    let n = tasks.len();
    let mut incoming = vec![0usize; n];
    let mut out = vec![Vec::new(); n];
    let mut edges = BTreeSet::new();
    for [before, after] in &c.dependencies {
        let a = index(before)?;
        let b = index(after)?;
        if !edges.insert((a, b)) {
            return Err(format!("duplicate dependency {before:?} → {after:?}"));
        }
        if tasks[a].clock.unwrap_or(&c.clock) != c.clock
            || tasks[b].clock.unwrap_or(&c.clock) != c.clock
        {
            return Err(format!("unaligned clock on dependency {before:?} → {after:?}; calibrate before combining clocks"));
        }
        if tasks[a].end > tasks[b].start {
            return Err(format!("dependency {before:?} → {after:?} overlaps or goes backward; use explicit boundary spans"));
        }
        incoming[b] += 1;
        out[a].push(b);
    }
    // Sort ties by span ID, not file/shuffle order.
    let mut ready: BTreeSet<(&str, usize)> = incoming
        .iter()
        .enumerate()
        .filter_map(|(i, degree)| (*degree == 0).then_some((tasks[i].id, i)))
        .collect();
    let mut order = Vec::with_capacity(n);
    while let Some((_, i)) = ready.pop_first() {
        order.push(i);
        for &f in &out[i] {
            incoming[f] -= 1;
            if incoming[f] == 0 {
                ready.insert((tasks[f].id, f));
            }
        }
    }
    if order.len() != n {
        return Err("cycle in declared finish-to-start dependencies".into());
    }
    let best = |omit: Option<usize>| -> (Vec<Option<Ns>>, Vec<Option<usize>>) {
        let work = |i| {
            if omit == Some(i) {
                0
            } else {
                tasks[i].duration()
            }
        };
        let mut value = vec![None; n];
        let mut parent: Vec<Option<usize>> = vec![None; n];
        value[start] = Some(work(start));
        for &i in &order {
            if let Some(base) = value[i] {
                for &j in &out[i] {
                    // Valid finish-to-start edges make this a sum of
                    // disjoint intervals within a representable envelope.
                    let next = base + work(j);
                    if value[j].is_none_or(|v| {
                        next > v
                            || (next == v && parent[j].is_some_and(|p| tasks[i].id < tasks[p].id))
                    }) {
                        value[j] = Some(next);
                        parent[j] = Some(i);
                    }
                }
            }
        }
        (value, parent)
    };
    let (value, parent) = best(None);
    let Some(work_ns) = value[end] else {
        return Ok(Critical::Unobserved {
            reason: "No declared dependency chain connects the endpoints.".into(),
        });
    };
    let mut path = vec![end];
    while let Some(p) = parent[*path.last().unwrap()] {
        path.push(p);
    }
    path.reverse();
    let envelope_ns = elapsed(tasks[start].start, tasks[end].end);
    let span_ids = path.iter().map(|&i| tasks[i].id.to_owned()).collect();
    // Check a small bounded shortlist and account for alternate chains.
    // This only models removal of active work with the recorded edges fixed.
    path.sort_by_key(|&i| (std::cmp::Reverse(tasks[i].duration()), tasks[i].id));
    let candidate = path
        .into_iter()
        .take(8)
        .filter_map(|i| {
            let alternate = best(Some(i)).0[end]?;
            (alternate < work_ns).then(|| Candidate {
                span_id: tasks[i].id.to_string(),
                work_reduction_if_removed_ns: work_ns - alternate,
            })
        })
        .max_by(|a, b| {
            a.work_reduction_if_removed_ns
                .cmp(&b.work_reduction_if_removed_ns)
                .then(b.span_id.cmp(&a.span_id))
        });
    Ok(Critical::RecordedGraph {
        clock: c.clock,
        span_ids,
        work_ns,
        envelope_ns,
        unattributed_ns: envelope_ns - work_ns,
        declared_dependencies: edges.len(),
        candidate,
    })
}
