//! The default interactive shell's argv, independent of who launches it or where it is run.

use serde::Deserialize;

/// The root's shell: what is run when nothing else is asked for.
#[derive(Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct Shell {
    /// The root has bash.
    pub bash: bool,
    /// The root is another distribution's (Ubuntu, Debian): its bash is as that distribution sets it up.
    pub other: bool,
    /// It is at a terminal it edits its line on; else what is typed is edited by what shows it, and sent a line at a time.
    pub edits: bool,
}

/// The implicit interactive argv. Ricebox Bash reads its own rc file and only edits at a terminal.
/// Another root uses its usual Bash with a terminal; without one (or without Bash) it uses sh.
pub fn argv(s: Shell) -> Vec<String> {
    let words: &[&str] = match (s.bash, s.other, s.edits) {
        (true, false, true) => &["/bin/bash", "--rcfile", "/etc/length3/shrc", "-i"],
        (true, false, false) => &["/bin/bash", "--noediting", "--rcfile", "/etc/length3/shrc", "-i"],
        (true, true, true) => &["/bin/bash", "-i"],
        _ => &["/bin/sh", "-i"],
    };
    words.iter().map(|w| w.to_string()).collect()
}

#[cfg(test)]
#[path = "launch.test.rs"]
mod tests;
