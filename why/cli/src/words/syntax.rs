//! Present the same command form to help, errors, menus, and JSON readers.
//! No parsing, dispatch, or duplicate command definitions live here.

use super::spec::{Arg, Command, Flag, Form, Sync, Words};

/// The words over a field the menu asks to be written, and under it what goes in it.
pub fn field_words(a: Arg) -> (Words, Words) {
    match a {
        Arg::Text("\"Fix：title\"") => (["First line", "1行目"], ["Kind：title, as Fix：The title wraps on a phone", "種別：件名。例：Fix：スマホでタイトルが折り返す"]),
        Arg::Text("NAME") => (["Name", "名前"], ["Letters, digits and . _ -, up to 64 characters", "英数字と . _ - 、64文字まで"]),
        Arg::Text("\"text\"") => (["Text", "本文"], ["", ""]),
        Arg::Address => (["To", "宛先"], ["A name on your Remote (ren), or name@domain", "Remote の名前（ren）か name@domain"]),
        Arg::Path { .. } => (["Path", "パス"], ["REPO/PATH, as File shows it", "REPO/PATH（File の見せ方で）"]),
        Arg::Repo { .. } => (["Repo", "repo"], ["", ""]),
        Arg::Issue => (["Issue", "Issue"], ["", ""]),
        Arg::Number(_) => (["Number", "番号"], ["", ""]),
        Arg::Dotfile => (["Dotfile", "dotfile"], ["", ""]),
        _ => (["", ""], ["", ""]),
    }
}

/// The words over a flag the menu asks for.
pub fn flag_words(f: Flag) -> Words {
    match f {
        Flag::Note("detail") => ["Detail (may be left empty)", "詳細（なくてもよい）"],
        Flag::Note("why") => ["Why (may be left empty)", "理由（なくてもよい）"],
        Flag::Note(_) => ["Note (may be left empty)", "メモ（なくてもよい）"],
        Flag::Template => ["Template", "テンプレート"],
        _ => ["", ""],
    }
}

/// What a word of a form stands for, in the language spoken: the words a
/// person writes are named in their language; REPO, N and the like are names
/// of slots, the same in both (as the help's own text writes them).
pub fn placeholder(w: &str) -> &str {
    if !why_core::text::i18n::ja() { return w; }
    match w {
        "\"Fix：title\"" => "\"Fix：件名\"",
        "\"text\"" => "\"本文\"",
        "note" => "メモ",
        "detail" => "詳細",
        "why" => "理由",
        _ => w,
    }
}

/// A form as a program reads it (`why help --json`): its verb, its words in order, each with its kind (the choices
/// of one that is one of a few words), its flags (with the value each takes), what it needs to run (the Remote; this
/// device; or nothing more, so it runs in a Prompt too) and how it keeps in step with the Remote. An agent reads the
/// table once and writes any command from it, as `usage` writes it for a person.
pub fn schema(f: &Form) -> serde_json::Value {
    use serde_json::json;
    let words: Vec<serde_json::Value> = f.args.iter().map(|a| match a {
        Arg::Repo { optional } => json!({"kind": "repo", "optional": optional}),
        Arg::Path { optional } => json!({"kind": "path", "optional": optional}),
        Arg::Issue => json!({"kind": "issue"}),
        Arg::Text(n) => json!({"kind": "text", "name": n.trim_matches('"')}),
        Arg::Number(n) => json!({"kind": "number", "name": n}),
        Arg::Choice(w) => json!({"kind": "choice", "choices": w}),
        Arg::Address => json!({"kind": "address"}),
        Arg::Dotfile => json!({"kind": "dotfile"}),
        Arg::Many(n) => json!({"kind": "many", "name": n}),
        Arg::Argv => json!({"kind": "argv", "optional": true}),
    }).collect();
    let flags: Vec<serde_json::Value> = f.flags.iter().map(|fl| match fl {
        Flag::Note(w) => json!({"flag": "-m", "value": w}),
        Flag::Template => json!({"flag": "-t", "value": "template", "choices": why_core::repo::templates::all().iter().map(|t| t.id.clone()).collect::<Vec<_>>()}),
        Flag::Network => json!({"flag": "--network"}),
        Flag::Todo => json!({"flag": "--todo"}),
        Flag::Empty => json!({"flag": "--empty"}),
        Flag::Out => json!({"flag": "-o", "value": "file"}),
        Flag::Force => json!({"flag": "--force"}),
    }).collect();
    let needs = if f.needs.remote { "remote" } else if f.needs.in_prompt { "anywhere" } else { "device" };
    let sync = match f.sync { Sync::None => "none", Sync::TakeIn => "take-in", Sync::Send => "send" };
    json!({"verb": f.verb, "words": words, "flags": flags, "needs": needs, "sync": sync})
}

/// A form as it is written: `why issue new [REPO] "Fix：title" [-m detail]`.
pub fn usage(c: &Command, f: &Form) -> String {
    // `why` alone has no name to follow it.
    let mut s = if c.name.is_empty() { "why".to_string() } else { format!("why {}", c.name) };
    if let Some(v) = f.verb { s += &format!(" {v}"); }
    for a in f.args {
        s += " ";
        s += &match a {
            Arg::Repo { optional: true } => "[REPO]".to_string(),
            Arg::Repo { optional: false } => "REPO".to_string(),
            Arg::Path { optional: true } => "[REPO[/PATH]]".to_string(),
            Arg::Path { optional: false } => "REPO/PATH".to_string(),
            Arg::Issue => "ISSUE".to_string(),
            Arg::Text(n) | Arg::Number(n) => placeholder(n).to_string(),
            Arg::Choice(w) => w.join("|"),
            Arg::Address => "NAME".to_string(),
            Arg::Dotfile => "NAME".to_string(),
            Arg::Many(n) => format!("{n}…"),
            Arg::Argv => "[-- CMD…]".to_string(),
        };
    }
    for fl in f.flags {
        s += " ";
        s += &match fl {
            Flag::Note(w) => format!("[-m {}]", placeholder(w)),
            Flag::Template => format!("[-t {}]", why_core::repo::templates::all().iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join("|")),
            Flag::Network => "[--network]".to_string(),
            Flag::Todo => "[--todo]".to_string(),
            Flag::Empty => "[--empty]".to_string(),
            Flag::Out => "[-o FILE]".to_string(),
            Flag::Force => "[--force]".to_string(),
        };
    }
    s
}
