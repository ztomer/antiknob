//! The login item: the per-user `LaunchAgent`, written and then loaded or
//! unloaded through `launchctl`.

use crate::programs::Run;
use antiknob::host::login_item;
use antiknob::policy::{BOOTOUT_POLLS, BOOTOUT_POLL_MS};
use anyhow::Result;
use goh_tui::{OK, START};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

/// This user's launchd domain (the effective uid, as `id -u` prints it).
fn user_domain() -> String {
    format!("gui/{}", rustix::process::geteuid().as_raw())
}

/// True while launchd still knows about the label.
fn is_loaded(run: Run, target: &str) -> bool {
    run("launchctl", &["print", target].map(OsStr::new)).is_ok_and(|o| o.status.success())
}

/// Unload the agent and wait for launchd to actually let go.
///
/// `bootout` returns before the job is gone, and a `bootstrap` issued into
/// that gap fails with a bare "5: Input/output error" -- which reads like a
/// broken plist and is really just impatience. Poll instead of sleeping a
/// guessed interval, and give up loudly rather than bootstrapping into a
/// domain that still holds the label.
fn bootout_and_wait(run: Run, target: &str, pause: impl Fn(Duration)) {
    let _ = run("launchctl", &["bootout", target].map(OsStr::new));
    for _ in 0..BOOTOUT_POLLS {
        if !is_loaded(run, target) {
            return;
        }
        pause(Duration::from_millis(BOOTOUT_POLL_MS));
    }
}

/// Write the agent under `home` and load it now.
pub fn install(run: Run, home: &Path, config_path: &Path) -> Result<()> {
    let exe = login_item::preferred_executable(&std::env::current_exe()?);
    let plist_path = login_item::install(home, &exe, config_path)?;
    goh_tui::outln!("{START} Login item will start {}.", exe.display());
    goh_tui::outln!("{START} Wrote {}.", plist_path.display());
    let domain = user_domain();
    let target = format!("{}/{}", domain, login_item::AGENT_LABEL);
    // Loading an already-loaded agent fails; unload first for idempotence.
    bootout_and_wait(run, &target, std::thread::sleep);
    let bootstrap = [
        OsStr::new("bootstrap"),
        domain.as_ref(),
        plist_path.as_ref(),
    ];
    let load = run("launchctl", &bootstrap)?;
    if !load.status.success() {
        anyhow::bail!(
            "launchctl bootstrap failed: {}\n\
             The agent is written at {}; `launchctl bootstrap {} {}` retries it.",
            String::from_utf8_lossy(&load.stderr).trim(),
            plist_path.display(),
            domain,
            plist_path.display()
        );
    }
    goh_tui::outln!(
        "{OK} Login item installed and loaded ({}).",
        login_item::AGENT_LABEL
    );
    Ok(())
}

/// Unload the agent and remove it from under `home`.
pub fn uninstall(run: Run, home: &Path) -> Result<()> {
    let target = format!("{}/{}", user_domain(), login_item::AGENT_LABEL);
    let _ = run("launchctl", &["bootout", &target].map(OsStr::new));
    if login_item::uninstall(home)? {
        goh_tui::outln!("{OK} Login item removed.");
    } else {
        goh_tui::outln!("{OK} No login item was installed.");
    }
    Ok(())
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
