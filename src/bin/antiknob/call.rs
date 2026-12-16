//! One parsed command line, as a value.
//!
//! `parse` turns clap's matches into a `Call`; `run` hands its fields to the
//! command. Split so the passing of arguments -- which flag lands in which
//! field -- is checked without running anything: half of these commands write
//! to the knob, so a test that ran them could not be allowed to fail.

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::ArgMatches;

use crate::{binding, cmds, diag, probe};

/// A command with its arguments, ready to run.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    Status {
        json: bool,
    },
    Validate {
        file: Option<PathBuf>,
    },
    Upload {
        file: Option<PathBuf>,
        layer: Option<u8>,
        knob_only: bool,
    },
    SetLed {
        layer: u8,
        mode: Vec<String>,
    },
    GetLed {
        layer: u8,
        raw: bool,
    },
    ShowKeys,
    BindSlots {
        config: Option<PathBuf>,
        buttons: Option<usize>,
        layer: Option<u8>,
        dry_run: bool,
    },
    BindSequence {
        key: u8,
        layer: u8,
        dry_run: bool,
        delay_ms: u16,
        actions: Vec<String>,
    },
    Listen {
        timeout_secs: u64,
        devices: Vec<String>,
    },
    ImportPresets {
        out: Option<PathBuf>,
        force: bool,
    },
    ListApps,
    HoldGaps,
    ReadFull,
    ReadSlots {
        config: Option<PathBuf>,
        wide: bool,
    },
    MapGestures {
        layer: u8,
        capture_secs: u64,
        devices: Vec<String>,
    },
    ProbeGestures {
        control: Option<u8>,
        config: Option<PathBuf>,
        candidates: Vec<u8>,
        layer: u8,
        capture_secs: u64,
        devices: Vec<String>,
    },
    LedProbe {
        layer: u8,
        dwell_secs: u64,
        color: String,
    },
    Raw {
        bytes: Vec<String>,
        read: bool,
        reads: usize,
    },
    KnobMode {
        buttons: Option<usize>,
    },
    Mcp {
        config: Option<PathBuf>,
        allow_destructive: bool,
    },
}

/// The call `name` (a registry name) and its matches describe.
pub fn parse(name: &str, m: &ArgMatches) -> Result<Call> {
    Ok(match name {
        "get_status" => Call::Status {
            json: flag(m, "json"),
        },
        "validate" => Call::Validate {
            file: opt_path(m, "file"),
        },
        "upload_keymap" => Call::Upload {
            file: opt_path(m, "file"),
            layer: opt_num(m, "layer")?,
            knob_only: flag(m, "knob_only"),
        },
        "set_led" => Call::SetLed {
            layer: num(m, "layer")?,
            mode: strings(m, "mode"),
        },
        "get_led" => Call::GetLed {
            layer: num(m, "layer")?,
            raw: flag(m, "raw"),
        },
        "show_keys" => Call::ShowKeys,
        "bind_slots" => Call::BindSlots {
            config: opt_path(m, "config"),
            buttons: opt_num(m, "buttons")?,
            layer: opt_num(m, "layer")?,
            dry_run: flag(m, "dry_run"),
        },
        "bind_sequence" => Call::BindSequence {
            key: num(m, "key")?,
            layer: num(m, "layer")?,
            dry_run: flag(m, "dry_run"),
            delay_ms: num(m, "delay_ms")?,
            actions: strings(m, "actions"),
        },
        "listen" => Call::Listen {
            timeout_secs: num(m, "timeout_secs")?,
            devices: strings(m, "device"),
        },
        "import_presets" => Call::ImportPresets {
            out: opt_path(m, "out"),
            force: flag(m, "force"),
        },
        "list_apps" => Call::ListApps,
        "hold_gaps" => Call::HoldGaps,
        "read_slots" if flag(m, "full") => Call::ReadFull,
        "read_slots" => Call::ReadSlots {
            config: opt_path(m, "config"),
            wide: flag(m, "wide"),
        },
        "probe_gestures" if flag(m, "map") => Call::MapGestures {
            layer: num(m, "layer")?,
            capture_secs: num(m, "capture_secs")?,
            devices: strings(m, "device"),
        },
        "probe_gestures" => Call::ProbeGestures {
            control: opt_num(m, "control")?,
            config: opt_path(m, "config"),
            candidates: nums(m, "candidates")?,
            layer: num(m, "layer")?,
            capture_secs: num(m, "capture_secs")?,
            devices: strings(m, "device"),
        },
        "led_probe" => Call::LedProbe {
            layer: num(m, "layer")?,
            dwell_secs: num(m, "dwell_secs")?,
            color: opt_str(m, "color").unwrap_or_default(),
        },
        "send_raw" => Call::Raw {
            bytes: strings(m, "bytes"),
            read: flag(m, "read"),
            reads: num(m, "reads")?,
        },
        "get_knob_mode" => Call::KnobMode {
            buttons: opt_num(m, "buttons")?,
        },
        "mcp" => Call::Mcp {
            config: opt_path(m, "config"),
            allow_destructive: flag(m, "allow_destructive"),
        },
        other => anyhow::bail!(
            "the registry offers '{other}' but nothing here handles it; add an arm in call.rs"
        ),
    })
}

/// The key a probe watches: the one named, or the knob's CCW slot. That slot
/// follows the buttons, so it is the first past them.
pub fn control_key(named: Option<u8>, config: Option<PathBuf>) -> Result<u8> {
    match named {
        Some(key) => Ok(key),
        None => antiknob::protocol::key_id_for_knob(
            binding::button_count_for(config)?,
            0,
            antiknob::protocol::KnobEvent::RotateCCW,
        )
        .context("knob slot out of range"),
    }
}

pub fn run(call: Call) -> Result<()> {
    match call {
        Call::Status { json } => cmds::run_status(json),
        Call::Validate { file } => cmds::run_validate(file),
        Call::Upload {
            file,
            layer,
            knob_only,
        } => cmds::run_upload(file, layer, knob_only),
        Call::SetLed { layer, mode } => cmds::run_led(layer, &mode),
        Call::GetLed { layer, raw } => cmds::run_led_read(layer, raw),
        Call::ShowKeys => {
            cmds::run_show_keys();
            Ok(())
        }
        Call::BindSlots {
            config,
            buttons,
            layer,
            dry_run,
        } => binding::run_bind_slots(config, buttons, layer, dry_run),
        Call::BindSequence {
            key,
            layer,
            dry_run,
            delay_ms,
            actions,
        } => binding::run_bind_seq(key, layer, dry_run, delay_ms, &actions),
        Call::Listen {
            timeout_secs,
            devices,
        } => diag::run_listen(timeout_secs, &devices),
        Call::ImportPresets { out, force } => cmds::run_import_presets(out, force),
        Call::ListApps => {
            cmds::run_list_apps();
            Ok(())
        }
        Call::HoldGaps => cmds::run_hold_gaps(),
        Call::ReadFull => diag::run_read_full(),
        Call::ReadSlots { config, wide } => {
            diag::run_read_slots(cmds::layout_slots_per_layer(config)?, wide)
        }
        Call::MapGestures {
            layer,
            capture_secs,
            devices,
        } => probe::run_map(&(1..=6).collect::<Vec<u8>>(), layer, capture_secs, &devices),
        Call::ProbeGestures {
            control,
            config,
            candidates,
            layer,
            capture_secs,
            devices,
        } => {
            let control = control_key(control, config)?;
            probe::run(control, &candidates, layer, capture_secs, &devices)
        }
        Call::LedProbe {
            layer,
            dwell_secs,
            color,
        } => diag::run_led_probe(layer, dwell_secs, &color),
        Call::Raw { bytes, read, reads } => diag::run_raw(&bytes, read, reads),
        Call::KnobMode { buttons } => cmds::run_knob_mode(buttons),
        Call::Mcp {
            config,
            allow_destructive,
        } => {
            let config_path = match config {
                Some(p) => p,
                None => antiknob::host::default_config_path()?,
            };
            antiknob::api::run_mcp_server(
                antiknob::api::ApiContext::new(config_path, None),
                antiknob::api::McpOptions { allow_destructive },
            )
        }
    }
}

// ---- typed extraction -------------------------------------------------
//
// clap hands back strings; these turn them into what the handlers take. A
// parse failure names the argument rather than defaulting to zero.

fn flag(m: &ArgMatches, name: &str) -> bool {
    m.get_flag(name)
}

fn opt_str(m: &ArgMatches, name: &str) -> Option<String> {
    m.get_one::<String>(name).cloned()
}

fn opt_path(m: &ArgMatches, name: &str) -> Option<PathBuf> {
    opt_str(m, name).map(PathBuf::from)
}

fn opt_num<T: std::str::FromStr>(m: &ArgMatches, name: &str) -> Result<Option<T>>
where
    T::Err: std::fmt::Display,
{
    match m.get_one::<String>(name) {
        None => Ok(None),
        Some(raw) => raw.parse::<T>().map(Some).map_err(|e| {
            anyhow::anyhow!("{}: '{}' is not valid ({e})", name.replace('_', "-"), raw)
        }),
    }
}

fn num<T: std::str::FromStr + Default>(m: &ArgMatches, name: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    Ok(opt_num::<T>(m, name)?.unwrap_or_default())
}

fn strings(m: &ArgMatches, name: &str) -> Vec<String> {
    m.get_many::<String>(name)
        .map(|v| v.cloned().collect())
        .unwrap_or_default()
}

fn nums<T: std::str::FromStr>(m: &ArgMatches, name: &str) -> Result<Vec<T>>
where
    T::Err: std::fmt::Display,
{
    strings(m, name)
        .iter()
        .map(|raw| {
            raw.parse::<T>()
                .map_err(|e| anyhow::anyhow!("{name}: '{raw}' is not valid ({e})"))
        })
        .collect()
}
