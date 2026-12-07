//! Typed command forms, execution policy, and menu metadata.
//! The catalog supplies values; parsing and presentation consume the types.

use crate::cmd::Ctx;
use crate::say::out::{Reply, Result};
use super::args::Call;

/// Words in English and in Japanese.
pub type Words = [&'static str; 2];

/// The words for the language spoken.
pub fn say(w: Words) -> &'static str {
    if why_core::text::i18n::ja() { w[1] } else { w[0] }
}

/// Each command's purpose: the rail's places, then why's own words. New is
/// the rail's round + (a new repo): it starts something rather than opening
/// a place, so no command is its own, only a deed offered there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group { Home, Forge, File, Git, Runtime, Remote, Server, Inbox, Other, New }

impl Group {
    pub const ALL: [Group; 9] = [Group::Home, Group::Forge, Group::File, Group::Git, Group::Runtime, Group::Remote, Group::Server, Group::Inbox, Group::Other];
    /// The rail, top to bottom, as the menu shows it (purposes.ts RAIL).
    pub const RAIL: [Group; 9] = [Group::Home, Group::Forge, Group::File, Group::Git, Group::Runtime, Group::Remote, Group::Server, Group::Inbox, Group::New];

    pub fn name(self) -> &'static str {
        match self {
            Group::Home => "Home", Group::Forge => "Forge", Group::File => "File", Group::Git => "Git", Group::Runtime => "Runtime",
            Group::Remote => "Remote", Group::Server => "Server", Group::Inbox => "Inbox", Group::Other => "why", Group::New => "+",
        }
    }

    /// What the place is for, in one phrase: the rail's role line (purposes.ts, its Japanese the app's).
    pub fn role(self) -> Words {
        match self {
            Group::Home => ["Profile", "プロフィール"],
            Group::Forge => ["Your workshop", "自分の作業場"],
            // The app's File opens all of /; why reads the repos only (/root/REPO/PATH), so its line says that.
            Group::File => ["Files in your repos", "repo のファイル"],
            Group::Git => ["Issues and commits", "Issue とコミット"],
            Group::Runtime => ["This device and its environments", "この端末と環境"],
            Group::Remote => ["Where your repos are kept", "repo を置く場所"],
            Group::Server => ["People you know", "知り合い"],
            Group::Inbox => ["Messages to you", "自分に届くメッセージ"],
            Group::New => ["New repo", "新しい repo"],
            Group::Other => ["", ""],
        }
    }
}

// ---- What the menu offers (menu.rs) ----
//
// Bare `why` on a terminal shows the rail; a purpose shows its page (the
// forms marked `page`), and under it the deeds of each thing on the page and
// of the page itself. A deed is a form of this table, given the words the
// thing it is pressed on supplies, asking for the rest in place; so every
// choice in the menu is a command why parses and runs, and says as it runs.

/// What holds of this device or of a thing on a page. Each is read where the
/// page is made (cmd/*), by the same reading that writes the page itself
/// (an issue's from the facts its card's "next:" line is written from).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fact {
    // This device.
    SignedIn, SignedOut, NoRoot,
    // A TODO item.
    Done, NotDone,
    // A repo here: on Forge's band or not; a Prompt of it running.
    OnBand, OffBand, Running,
    // A repo on the Remote: turned off; only there.
    TurnedOff, OnlyThere,
    // An issue (git.rs `facts`).
    CanStart, CanCommit, CanSubmit, Undecided, Approved, WorkedHere, OnWork, Closed, Merged,
    // A conversation: someone who wrote first, not accepted yet.
    Request,
    // Something on this device by size that can go; anything on the page that can.
    Freeable, AnyFreeable,
    // A folder, not a file (File).
    Folder,
}

/// What a deed is pressed on: a thing on the page (its word fills the slot
/// that takes it), or the page itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum On { Page, Todo, Repo, Issue, RemoteRepo, Path, Thing, Board, Thread }

/// Where a deed sits among a thing's deeds (DESIGN.md §3, "Where a deed
/// sits"): what the thing is for first, then the rest, then what goes
/// against it or leaves it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Weight { Own, Also, Away }

/// A deed the menu offers: a button's word, what it is pressed on, when it is
/// offered, the words it gives the form itself and what it asks for.
#[derive(Clone, Copy, Debug)]
pub struct Deed {
    /// The button's word (the app's, where the app has the button).
    pub label: Words,
    pub on: On,
    /// Offered when each of these holds of the thing (or of the device)…
    pub when: &'static [Fact],
    /// …and none of these.
    pub unless: &'static [Fact],
    /// Words it gives slots itself (slot, word): `review ISSUE approve`.
    pub gives: &'static [(usize, &'static str)],
    /// Flags it asks for too: a note (-m, may be left empty), a template (-t, chosen).
    pub asks: &'static [Flag],
    /// The words over its one written field, where the slot's own do not say it ("Name").
    pub field: Option<Words>,
    pub weight: Weight,
    /// Asked in place first, as the app asks in the card: it cannot be undone at once.
    pub confirm: bool,
    /// Purposes it is offered on besides its command's own.
    pub also: &'static [Group],
    /// What its written field starts with, from the thing it is pressed on (its word): a TODO's line to fix in place.
    pub prefill: Option<Prefill>,
}

/// What a field starts with, given the word of the thing a deed is pressed on.
type Prefill = fn(Option<&str>) -> Option<String>;

impl Deed {
    pub const fn when(self, when: &'static [Fact]) -> Deed { Deed { when, ..self } }
    pub const fn unless(self, unless: &'static [Fact]) -> Deed { Deed { unless, ..self } }
    pub const fn gives(self, gives: &'static [(usize, &'static str)]) -> Deed { Deed { gives, ..self } }
    pub const fn asks(self, asks: &'static [Flag]) -> Deed { Deed { asks, ..self } }
    pub const fn field(self, w: Words) -> Deed { Deed { field: Some(w), ..self } }
    pub const fn also(self, also: &'static [Group]) -> Deed { Deed { also, ..self } }
    pub const fn second(self) -> Deed { Deed { weight: Weight::Also, ..self } }
    pub const fn away(self) -> Deed { Deed { weight: Weight::Away, ..self } }
    pub const fn confirm(self) -> Deed { Deed { confirm: true, ..self } }
    pub const fn prefill(self, f: Prefill) -> Deed { Deed { prefill: Some(f), ..self } }
}

/// What a word in a form stands for; how it is read, checked and completed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arg {
    /// A repo here (or `owner:repo`, one's own); optional: the repo you are in.
    Repo { optional: bool },
    /// REPO/PATH, or a path from where you are in a repo; optional: where you are.
    Path { optional: bool },
    /// An issue: #N in its repo, REPO#N, or words of its title.
    Issue,
    /// Words, taken as they are (never as a name).
    Text(&'static str),
    Number(&'static str),
    /// One of these words.
    Choice(&'static [&'static str]),
    /// name@domain, or a name on your own Remote.
    Address,
    /// A dotfile's name (.profile).
    Dotfile,
    /// One or more words.
    Many(&'static str),
    /// A command to run: the words after `--`.
    Argv,
}

/// A flag a form takes (--json every form takes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flag {
    /// -m TEXT, named for what the text is (a note, a detail, why).
    Note(&'static str),
    /// -t TEMPLATE
    Template,
    /// --network
    Network,
    /// --todo
    Todo,
    /// --empty: standard input may be empty
    Empty,
    /// -o FILE
    Out,
    /// --force: write over what is there
    Force,
}

/// What a form needs: a Remote to talk to, and whether it may run inside the app's Prompt.
#[derive(Clone, Copy)]
pub struct Needs { pub remote: bool, pub in_prompt: bool }

/// How a form keeps the repos and the Remote in step: TakeIn takes in the
/// Remote's changes to the repo it reads first (or, naming none, sends what
/// changed so what it shows is current); both it and Send send every repo
/// that changed afterwards. None: the form keeps in step itself, or leaves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sync { None, TakeIn, Send }

pub type Run = fn(&Ctx, &Call) -> Result<Reply>;

pub struct Form {
    /// The word after the command that names this form ("add"), if one does.
    pub verb: Option<&'static str>,
    pub args: &'static [Arg],
    pub flags: &'static [Flag],
    pub about: Words,
    pub needs: Needs,
    pub sync: Sync,
    pub run: Run,
    /// Kept for those used to it, not shown in help.
    pub hidden: bool,
    /// Part of its purpose's page: what picking the purpose in the menu prints.
    pub page: bool,
    /// What the menu offers that this form does.
    pub deeds: &'static [Deed],
}

pub struct Command {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub group: Group,
    pub about: Words,
    pub forms: &'static [Form],
    pub hidden: bool,
    /// Home's settings it reads or writes that are kept on the Remote
    /// (home::SYNCED): taken in before it runs (cmd/sync.rs), sent after.
    pub home: &'static [&'static str],
}
