//! Source, untrusted candidate and independently checked tables.
pub(crate) mod circuit;

pub const LEVELS: usize = 64;
pub const WASM_PAGE: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algebra {
    Affine,
    Or,
    BitLinear,
}
impl Algebra {
    pub fn identity(self) -> u64 {
        match self { Self::Affine => 1, Self::Or | Self::BitLinear => u64::MAX }
    }
}
pub type Row = Vec<u64>;
/// Dense row-major with one homogeneous coordinate at the end.
pub type Matrix = Vec<u64>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    Write { dst: usize, row: Row },
    Transfer { matrix: Matrix },
    Request { when: Row, arg: Row, service: String, reply: usize },
    /// Pure conditional transfer to another same-plan phase entry.
    /// The non-selected continuation always falls through.
    Redirect { when: Row, target: usize },
    /// Pay this last cell once, then close the checked scope instead of
    /// taking the ordinary continuation. The successor is not fetched.
    CloseWhen { when: Row },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phase {
    pub next: Option<usize>,
    pub cells: Vec<Cell>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub words: usize,
    pub algebra: Algebra,
    pub phases: Vec<Phase>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub phase: usize,
    pub at: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub size: usize,
    pub nodes: Vec<Matrix>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub to: Option<usize>,
    pub cost: u128,
    pub matrix: Matrix,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub trees: Vec<Tree>,
    pub jumps: Vec<Vec<Option<Jump>>>,
    pub kernel: Vec<u8>,
    pub lifetimes: Option<Vec<Option<usize>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    pub dimensions: usize,
    pub phases: usize,
    pub cells: usize,
    pub guards: usize,
    pub max_depth: usize,
    pub levels: usize,
    pub max_service_bytes: usize,
    /// Exact maximum number of redirects along the checked graph, not laps.
    pub max_redirects: usize,
}
