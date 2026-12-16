//! antiknob-daemon: host-side translation daemon (Phase 3, slice 2).
//!
//! Listens for the knob's bound slot chords (ctrl+alt+shift+F16..F20) on a global
//! event tap and dispatches them through the pure `host` engine.
//!
//! Modes:
//! - Observe (default): nothing swallowed, nothing synthesized; resolved
//!   actions log as `WOULD ...` lines.
//! - Active (`--active`): slot chords and recorded layer hotkeys are
//!   swallowed and their actions synthesized (keys, scroll, brightness).
//!   Aux media, launch/open/quit plan correctly but synthesize in slice 2b:
//!   they are swallowed and SKIP-logged so no cryptic chord ever leaks.
//!
//! Needs Accessibility (and Input Monitoring) grants to install the tap;
//! without them it exits 2 with an honest message. GUI and CLI stay
//! completely TCC-free: all permission needs live in this binary alone.

use anyhow::{Context, Result};
use clap::Parser;
use goh_tui::{START, WARN};
use std::path::PathBuf;

mod active;
mod agent;
mod hold_recorder;
mod keytap;
mod permissions;
mod programs;
mod run;
mod synth;
mod tray;
use active::run_active;
use run::{default_config_path, load_or_default, run_observe};

#[derive(Parser)]
#[command(
    name = "antiknob-daemon",
    version,
    about = "Host-side translator for Anticater VK01 knob slot chords"
)]
struct Cli {
    /// Host config JSON path (created with defaults if missing)
    #[arg(long)]
    config: Option<PathBuf>,

    /// Stop after N seconds (0 = run forever)
    #[arg(long, default_value = "0")]
    timeout_secs: u64,

    /// Custom path for the Unix domain socket
    #[arg(long)]
    socket_path: Option<PathBuf>,

    #[command(flatten)]
    run: RunFlags,

    #[command(flatten)]
    serve: ServeFlags,

    #[command(flatten)]
    login_item: LoginItemFlags,
}

/// How the run loop behaves. Separate structs keep each flag group small
/// (pedantic `struct_excessive_bools`); clap flattens them back into one
/// command line.
#[derive(clap::Args)]
struct RunFlags {
    /// Swallow slot chords and synthesize their actions (default: observe only)
    #[arg(long)]
    active: bool,

    /// Log every key event (code + modifiers), not just slot chords.
    /// Diagnoses silent taps: type or twist anything and watch.
    #[arg(long)]
    verbose: bool,

    /// Run without the menu-bar icon (headless use)
    #[arg(long)]
    no_tray: bool,
}

/// What the daemon serves besides the tap.
#[derive(clap::Args)]
struct ServeFlags {
    /// Run as an MCP (Model Context Protocol) server over stdio
    #[arg(long)]
    mcp: bool,

    /// With --mcp: also offer the tools that overwrite the keymap, the
    /// config file or raw firmware state (off by default)
    #[arg(long, requires = "mcp")]
    allow_destructive: bool,

    /// Disable Unix domain socket listener
    #[arg(long)]
    no_socket: bool,
}

/// Managing the per-user `LaunchAgent`.
#[derive(clap::Args)]
struct LoginItemFlags {
    /// Install the per-user `LaunchAgent` (start at login) and load it now
    #[arg(long)]
    install_login_item: bool,

    /// Unload and remove the per-user `LaunchAgent`
    #[arg(long)]
    uninstall_login_item: bool,
}

fn home_dir() -> Result<PathBuf> {
    std::env::var("HOME")
        .context("HOME is not set")
        .map(PathBuf::from)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = match cli.config {
        Some(p) => p,
        None => default_config_path()?,
    };

    if cli.serve.mcp {
        let tap_health =
            std::sync::Arc::new(std::sync::Mutex::new(antiknob::api::TapHealth::default()));
        let ctx = antiknob::api::ApiContext::with_health(config_path, None, tap_health);
        return antiknob::api::run_mcp_server(
            ctx,
            antiknob::api::McpOptions {
                allow_destructive: cli.serve.allow_destructive,
            },
        );
    }

    if cli.login_item.uninstall_login_item {
        agent::uninstall(&programs::run, &home_dir()?)?;
        return Ok(());
    }
    let cfg = load_or_default(&config_path)?;
    if cli.login_item.install_login_item {
        agent::install(&programs::run, &home_dir()?, &config_path)?;
        return Ok(());
    }
    goh_tui::outln!(
        "{START} Loaded {} (double-tap switch: {})",
        goh_tui::counted(cfg.layers.len(), "host layer"),
        cfg.double_tap_switch
    );

    let tap = std::sync::Arc::new(std::sync::Mutex::new(antiknob::host::tap::TapEngine::new(
        cfg,
    )));
    let tap_health =
        std::sync::Arc::new(std::sync::Mutex::new(antiknob::api::TapHealth::default()));

    let _socket_server = if cli.serve.no_socket {
        None
    } else {
        let sock_path = match cli.socket_path {
            Some(p) => p,
            None => antiknob::api::default_socket_path()?,
        };
        let api_ctx = antiknob::api::ApiContext::with_health(
            config_path.clone(),
            Some(tap.clone()),
            tap_health.clone(),
        );
        match antiknob::api::SocketServer::start(sock_path.clone(), api_ctx) {
            Ok(server) => {
                goh_tui::outln!(
                    "{START} Unix domain socket listening at {}",
                    sock_path.display()
                );
                Some(server)
            }
            Err(e) => {
                goh_tui::outln!(
                    "{WARN} Could not start Unix socket at {}: {}",
                    sock_path.display(),
                    e
                );
                None
            }
        }
    };

    if cli.run.active {
        goh_tui::outln!("{START} ACTIVE mode: slot chords are swallowed and synthesized.");
        run_active(
            &tap,
            &tap_health,
            cli.timeout_secs,
            &config_path,
            !cli.run.no_tray,
            cli.run.verbose,
        );
    }
    goh_tui::outln!("{START} OBSERVE mode: chords pass through, actions are only logged.");
    run_observe(
        &tap,
        &tap_health,
        cli.timeout_secs,
        &config_path,
        !cli.run.no_tray,
        cli.run.verbose,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parsed, never run: were the flag accepted alone, running it would
    /// start a second daemon on the live one's socket.
    #[test]
    fn the_opt_in_means_nothing_without_the_server() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once(&"antiknob-daemon").chain(args)).map(|c| c.serve)
        };
        assert!(parse(&["--allow-destructive"]).is_err());
        assert!(!parse(&["--mcp"]).unwrap().allow_destructive);
        assert!(
            parse(&["--mcp", "--allow-destructive"])
                .unwrap()
                .allow_destructive
        );
    }
}
