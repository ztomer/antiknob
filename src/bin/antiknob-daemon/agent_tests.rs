//! What the login item asks of `launchctl`, answered here: no test loads or
//! unloads a real agent.

use super::*;
use std::cell::RefCell;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Output};

/// A home of one test's own, gone with it.
struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("antiknob-agent-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// launchd files this user's agents under `gui/<uid>`; the kernel names
    /// the same uid as the owner of what this process makes.
    fn domain(&self) -> String {
        format!("gui/{}", std::fs::metadata(&self.0).unwrap().uid())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `act` against a launchd that knows no agent and answers `bootstrap`
/// with `code`: what it returned, and every command it gave.
fn asked(code: i32, act: impl Fn(Run) -> Result<()>) -> (Result<()>, Vec<String>) {
    let asked = RefCell::new(Vec::new());
    let done = act(&|program, args| {
        let args = args.join(OsStr::new(" "));
        let line = format!("{program} {}", args.to_str().unwrap());
        let code = if line.contains(" print ") { 113 } else { code };
        asked.borrow_mut().push(line);
        Ok(Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: Vec::new(),
            stderr: b"Bootstrap failed: 5\n".to_vec(),
        })
    });
    (done, asked.into_inner())
}

#[test]
fn installing_unloads_then_loads_in_this_users_own_domain() {
    let home = Home::new("install");
    let (domain, config) = (home.domain(), home.0.join("host.json"));
    let plist = login_item::agent_plist_path(&home.0);
    let label = login_item::AGENT_LABEL;
    let commands = [
        format!("launchctl bootout {domain}/{label}"),
        format!("launchctl print {domain}/{label}"),
        format!("launchctl bootstrap {domain} {}", plist.display()),
    ];

    let (done, asked_for) = asked(0, |run| install(run, &home.0, &config));
    done.unwrap();
    assert_eq!(asked_for, commands);
    assert!(plist.is_file());

    let (refused, asked_for) = asked(5, |run| install(run, &home.0, &config));
    let why = refused.unwrap_err().to_string();
    assert!(
        why.contains("launchctl bootstrap failed: Bootstrap failed: 5\n"),
        "{why}"
    );
    assert!(
        why.contains(&format!("`{}` retries it", commands[2])),
        "{why}"
    );
    assert_eq!(asked_for, commands);
}

#[test]
fn uninstalling_unloads_and_removes_the_agent() {
    let home = Home::new("uninstall");
    let plist = login_item::agent_plist_path(&home.0);
    asked(0, |run| install(run, &home.0, &home.0.join("host.json")))
        .0
        .unwrap();
    assert!(plist.is_file());
    // Twice: an agent that is not there is not an error.
    for _ in 0..2 {
        let (done, asked_for) = asked(0, |run| uninstall(run, &home.0));
        done.unwrap();
        let target = format!("{}/{}", home.domain(), login_item::AGENT_LABEL);
        assert_eq!(asked_for, [format!("launchctl bootout {target}")]);
        assert!(!plist.exists());
    }
}

/// launchd still names the agent for `held` looks: how often it was waited on.
fn pauses_while_held(held: usize) -> usize {
    let (looks, pauses) = (RefCell::new(0), RefCell::new(0));
    let run = |_: &str, args: &[&OsStr]| {
        let print = args[0] == "print";
        *looks.borrow_mut() += usize::from(print);
        let gone = print && *looks.borrow() > held;
        Ok(Output {
            status: ExitStatus::from_raw(if gone { 113 << 8 } else { 0 }),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    };
    bootout_and_wait(&run, "gui/1/x", |_| *pauses.borrow_mut() += 1);
    pauses.into_inner()
}

#[test]
fn an_unload_is_waited_for_and_given_up_on() {
    assert_eq!(pauses_while_held(0), 0);
    assert_eq!(pauses_while_held(2), 2);
    assert_eq!(pauses_while_held(usize::MAX), BOOTOUT_POLLS);
}
