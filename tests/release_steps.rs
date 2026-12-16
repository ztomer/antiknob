//! A release step that fails says why.
//!
//! `release.sh` sent its gate's and `brew fetch`'s output to /dev/null, so a
//! red release named the step and nothing else. Its quiet steps run through
//! `tools/quietly.sh` now: silent when they pass, shown whole when they fail.

use house_lib::spawn::{command, Terminal};

/// Run one planted step through `quietly`: its status, stdout and stderr.
fn quietly(step: &str) -> (Option<i32>, String, String) {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/quietly.sh");
    let out = command("bash", Terminal::Handover)
        .expect("resolve bash")
        .args(["-euc", ". \"$0\"; quietly bash -c \"$1\"", script, step])
        .output()
        .expect("run bash");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_failed_step_shows_what_it_said_and_keeps_its_status() {
    let (status, _, shown) = quietly("echo the reason; echo and the error >&2; exit 7");
    assert_eq!(status, Some(7), "{shown}");
    assert_eq!(shown, "the reason\nand the error\n");
}

#[test]
fn a_passing_step_says_nothing() {
    let said = quietly("echo chatter; echo more >&2");
    assert_eq!(said, (Some(0), String::new(), String::new()));
}
