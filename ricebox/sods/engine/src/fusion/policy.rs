//! Immutable selection order and independent exact occurrence counting.
//! Occurrences can overlap; a crossing can pay one forecast credit at most.
use super::{Fragment, LinearEnd};
use std::collections::{BTreeMap, VecDeque};

pub(crate) const MAX_CANDIDATES: usize = 256;
pub(crate) const MAX_EDGES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Edge {
    pub(super) from: Fragment,
    pub(super) arm: u8,
    pub(super) to: Fragment,
}

#[derive(Default)]
struct Prefix {
    edges: BTreeMap<Edge, usize>,
    suffix: usize,
    direct_hits: u64,
}

#[derive(Clone, Copy)]
enum Phase {
    Dispatcher,
    Inside { candidate: usize, next: usize },
    Finished,
}

pub(crate) struct Policy {
    candidates: Vec<Vec<Edge>>,
    roots: BTreeMap<Fragment, usize>,
    terminals: Vec<usize>,
    prefixes: Vec<Prefix>,
    breadth_first: Vec<usize>,
    matched: usize,
    cursor: Option<(Fragment, Phase)>,
    credits: Vec<u64>,
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    completed: Vec<u64>,
}

impl Policy {
    pub(crate) fn new(paths: Vec<Vec<(Fragment, LinearEnd)>>) -> Option<Self> {
        if paths.len() > MAX_CANDIDATES {
            return None;
        }
        let candidates = paths
            .into_iter()
            .map(|path| {
                if !(2..=MAX_EDGES + 1).contains(&path.len()) {
                    return None;
                }
                path.windows(2)
                    .map(|pair| {
                        let (from, layout) = pair[0];
                        let to = pair[1].0;
                        Some(Edge {
                            from,
                            arm: layout.exit_to(to.pc)?,
                            to,
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()?;
        let mut roots = BTreeMap::new();
        let mut prefixes = vec![Prefix::default()];
        let mut terminals = Vec::with_capacity(candidates.len());
        for (id, candidate) in candidates.iter().enumerate() {
            roots.entry(candidate[0].from).or_insert(id);
            let mut node = 0;
            for &edge in candidate {
                node = if let Some(&next) = prefixes[node].edges.get(&edge) {
                    next
                } else {
                    let next = prefixes.len();
                    prefixes.push(Prefix::default());
                    prefixes[node].edges.insert(edge, next);
                    next
                };
            }
            terminals.push(node);
        }

        let mut bfs = VecDeque::from_iter(prefixes[0].edges.values().copied());
        let mut breadth_first = Vec::with_capacity(prefixes.len() - 1);
        while let Some(node) = bfs.pop_front() {
            breadth_first.push(node);
            let edges: Vec<_> = prefixes[node].edges.iter().map(|(&e, &i)| (e, i)).collect();
            for (edge, to) in edges {
                let prefix = suffix_or_edge(&prefixes, prefixes[node].suffix, edge);
                prefixes[to].suffix = prefix;
                bfs.push_back(to);
            }
        }
        let credits = vec![0; candidates.len()];
        #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
        let completed = vec![0; candidates.len()];
        Some(Self {
            candidates,
            roots,
            terminals,
            prefixes,
            breadth_first,
            matched: 0,
            cursor: None,
            credits,
            #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
            completed,
        })
    }

    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(super) fn completed_path(&self, slot: usize) -> Option<Box<[Edge]>> {
        (*self.completed.get(slot)? != 0).then(|| self.candidates[slot].clone().into_boxed_slice())
    }

    pub(super) fn break_trace(&mut self) {
        self.matched = 0;
        self.cursor = None;
    }

    pub(super) fn record(&mut self, edge: Edge, began_grant: bool) -> bool {
        self.matched = suffix_or_edge(&self.prefixes, self.matched, edge);
        self.prefixes[self.matched].direct_hits += 1;
        let phase = match self.cursor.take() {
            Some((expected, phase)) if expected == edge.from => phase,
            _ if began_grant => Phase::Dispatcher,
            _ => return false,
        };
        let selection = match phase {
            Phase::Dispatcher => self.roots.get(&edge.from).map(|&candidate| (candidate, 0)),
            Phase::Inside { candidate, next } => Some((candidate, next)),
            Phase::Finished => None,
        };
        let (next, paid) = match selection {
            Some((candidate, index)) if self.candidates[candidate][index] == edge => {
                self.credits[candidate] += 1;
                let next = index + 1;
                let phase = if self.candidates[candidate].len() == next {
                    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
                    {
                        self.completed[candidate] += 1;
                    }
                    Phase::Finished
                } else {
                    Phase::Inside { candidate, next }
                };
                (phase, true)
            }
            _ => (Phase::Dispatcher, false),
        };
        // A side exit cannot retry a more favorable suffix on this boundary.
        self.cursor = Some((edge.to, next));
        paid
    }

    pub(super) fn snapshot(&self, out: &mut Vec<u64>) {
        let mut occurrences: Vec<_> = self.prefixes.iter().map(|n| n.direct_hits).collect();
        for &node in self.breadth_first.iter().rev() {
            occurrences[self.prefixes[node].suffix] += occurrences[node];
        }
        for (&node, &credit) in self.terminals.iter().zip(&self.credits) {
            out.extend([occurrences[node], credit]);
        }
    }
}

fn suffix_or_edge(prefixes: &[Prefix], mut state: usize, edge: Edge) -> usize {
    loop {
        if let Some(&next) = prefixes[state].edges.get(&edge) {
            return next;
        }
        if state == 0 {
            return 0;
        }
        state = prefixes[state].suffix;
    }
}
