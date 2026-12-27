use super::{argv, Shell};

#[test]
fn bash_and_sh_keep_the_roots_startup_settings_and_line_editor_contract() {
    let sh = ["/bin/sh", "-i"];
    let cases: [(bool, bool, bool, &[&str]); 8] = [
        (false, false, false, &sh),
        (false, false, true, &sh),
        (false, true, false, &sh),
        (false, true, true, &sh),
        (true, false, false, &["/bin/bash", "--noediting", "--rcfile", "/etc/length3/shrc", "-i"]),
        (true, false, true, &["/bin/bash", "--rcfile", "/etc/length3/shrc", "-i"]),
        (true, true, false, &sh),
        (true, true, true, &["/bin/bash", "-i"]),
    ];
    for (bash, other, edits, wanted) in cases {
        assert_eq!(argv(Shell { bash, other, edits }), wanted, "{bash}/{other}/{edits}");
    }
}
