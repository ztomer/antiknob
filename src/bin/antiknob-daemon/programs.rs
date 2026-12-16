//! The programs the daemon starts, each found by stat and started by its path.

use house_lib::spawn::{command, Terminal};
use std::ffi::OsStr;
use std::io::Result;
use std::process::{Command, Output};

/// Runs a program with its arguments and waits for what it said.
pub type Run<'a> = &'a dyn Fn(&str, &[&OsStr]) -> Result<Output>;

/// The [`Run`] that starts the program.
pub fn run(program: &str, args: &[&OsStr]) -> Result<Output> {
    command(program, Terminal::Handover)?.args(args).output()
}

/// macOS's `open` with `args`, not started yet.
pub fn open(args: &[&str]) -> Result<Command> {
    let mut open = command("open", Terminal::Handover)?;
    open.args(args);
    Ok(open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_runs_with_its_arguments_and_keeps_its_status() {
        let out = run(
            "sh",
            &["-c", "echo $1; echo why >&2; exit 5", "sh", "a b"].map(OsStr::new),
        )
        .unwrap();
        assert_eq!(out.status.code(), Some(5));
        assert_eq!(
            (&out.stdout[..], &out.stderr[..]),
            (&b"a b\n"[..], &b"why\n"[..])
        );
    }

    /// Looked at, never started: it would open a window.
    #[test]
    fn open_is_started_by_its_path() {
        let open = open(&["-b", "com.antiknob.app"]).unwrap();
        assert_eq!(open.get_program(), "/usr/bin/open");
        assert!(open.get_args().eq(["-b", "com.antiknob.app"]));
    }
}
