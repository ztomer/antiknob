//! `antiknob` command handlers (split from main.rs for the file gate).

use antiknob::{api, apps, config, device, firmware, host, protocol};
use goh_tui::{ERR, OK, START, WARN};

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

pub fn run_status(json: bool) -> Result<()> {
    let devices = device::list_devices()?;
    let connected = !devices.is_empty();
    let primary = device::primary_transport(&devices);
    let power = api::types::PowerStatus::current(&devices);
    // The daemon is asked at the socket it serves, resolved here and not
    // spelled by any caller (`install.sh` reads this instead of guessing).
    let daemon = api::daemon_report(&api::default_socket_path()?);
    if json {
        let out = serde_json::json!({
            "connected": connected,
            "transport": primary.map_or("disconnected", |t| t.as_str()),
            "power": power,
            "devices": devices,
            "tap_active": daemon["tap_active"],
            "daemon": daemon,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    print_daemon(&daemon);
    goh_tui::outln!("{START} Scanning for Anticater / CH57x devices...");

    if devices.is_empty() {
        goh_tui::outln!("{WARN} No supported devices detected (USB / 2.4G / Bluetooth).");
        println!("        Please check your connection.");
        return Ok(());
    }

    for d in &devices {
        goh_tui::outln!(
            "{OK} Found: {} [{}] (VID: 0x{:04x}, PID: 0x{:04x}, UsagePage: 0x{:04x}, Usage: 0x{:04x}, Iface: {})",
            d.name, d.transport.display_name(), d.vendor_id, d.product_id, d.usage_page, d.usage, d.interface_number
        );
        println!("        Path: {}", d.path);
        if let Some(ref sn) = d.serial_number {
            println!("        Serial Number: {sn}");
        }
    }
    if let Some(t) = primary {
        goh_tui::outln!("{OK} Transport: {}", t.display_name());
    }
    goh_tui::outln!("{OK} Power: {}", power.description);

    // Test unprivileged access to the vendor configuration interface
    match device::with_device(|_| Ok(())) {
        Ok(()) => {
            goh_tui::outln!(
                "{OK} Unprivileged access verified: Device can be configured WITHOUT sudo!"
            );
        }
        Err(e) => {
            goh_tui::outln!("{WARN} Could not open device interface: {}", e);
        }
    }
    Ok(())
}
/// The daemon: answering or not, whether its tap is up, and whether it has
/// the settings.
pub fn daemon_text(daemon: &serde_json::Value) -> String {
    let socket = daemon["socket"].as_str().unwrap_or("?");
    let said = match (
        daemon["answering"].as_bool(),
        daemon["tap_active"].as_bool(),
    ) {
        (Some(true), Some(true)) => {
            format!("{OK} Daemon answering at {socket}; keyboard tap active.")
        }
        (Some(true), _) => {
            let off = format!("{WARN} Daemon answering at {socket}, but its keyboard tap is off.");
            match daemon["tap_error"].as_str() {
                Some(e) => format!("{off}\n        {e}"),
                None => off,
            }
        }
        _ => format!("{START} No daemon answering at {socket}."),
    };
    match daemon["settings_error"].as_str() {
        Some(e) => format!("{said}\n{WARN} The daemon does not have your settings: {e}"),
        None => said,
    }
}
pub fn print_daemon(daemon: &serde_json::Value) {
    goh_tui::outln!("{}", daemon_text(daemon));
}

/// The layout file to act on: the explicit argument, else the one in
/// Application Support, seeded from the packaged starter on first use.
pub fn layout_path(explicit: Option<PathBuf>) -> Result<PathBuf> {
    let home = PathBuf::from(std::env::var("HOME").context("HOME is not set")?);
    config::resolve_device_config_path(&home, explicit)
}

/// How wide one device layer is, from the installed layout.
pub fn layout_slots_per_layer(explicit: Option<PathBuf>) -> Result<u8> {
    let path = layout_path(explicit)?;
    let cfg = config::DeviceConfig::load_from_file(&path)?;
    u8::try_from(cfg.slots_per_layer())
        .context("layout declares more slots per layer than the protocol can address")
}

pub fn run_validate(file: Option<PathBuf>) -> Result<()> {
    let file = layout_path(file)?;
    goh_tui::outln!("{START} Validating configuration file '{:?}'...", file);
    let cfg = config::DeviceConfig::load_from_file(&file)?;
    cfg.validate()?;
    goh_tui::outln!(
        "{OK} Configuration is valid ({} layers defined).",
        cfg.layers.len()
    );
    Ok(())
}

/// The packets of one flash, the keymap's apart from the LEDs'.
pub struct Flash {
    pub slots: Vec<Vec<u8>>,
    pub leds: Vec<Vec<u8>>,
}

/// Read a layout and build everything a flash sends, all of it before a
/// device is opened.
pub fn plan_upload(file: Option<PathBuf>, layer: Option<u8>, knob_only: bool) -> Result<Flash> {
    let file = layout_path(file)?;
    goh_tui::outln!("{START} Loading and validating {}...", file.display());
    let cfg = config::DeviceConfig::load_from_file(&file)?;
    cfg.validate()?;
    if cfg.knob_slots_start_at_the_first_button() && !knob_only {
        anyhow::bail!(
            "{} declares no buttons (rows {} x columns {}), so its knob bindings \n\
             would be written to key IDs 1/2/3 -- which on a device WITH keys are \n\
             the keys, silently replacing them. Pass --knob-only if the target \n\
             device really has no keys, or set rows/columns to the real layout.",
            file.display(),
            cfg.rows,
            cfg.columns
        );
    }

    let selected: Vec<usize> = match layer {
        Some(l) => {
            let idx = l as usize;
            if idx >= cfg.layers.len() {
                anyhow::bail!(
                    "Layer {} out of range (config has {})",
                    idx,
                    goh_tui::counted(cfg.layers.len(), "layer")
                );
            }
            vec![idx]
        }
        None => (0..cfg.layers.len()).collect(),
    };
    goh_tui::outln!(
        "{START} Flashing keymaps across {}...",
        goh_tui::counted(selected.len(), "layer")
    );

    // Packets are built before the device is touched: parse errors abort
    // without leaving the firmware half-programmed, and the HID job owns
    // plain bytes rather than borrowing `cfg`.
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut led_packets: Vec<Vec<u8>> = Vec::new();
    for layer_idx in selected {
        let layer = &cfg.layers[layer_idx];
        let layer_u8 = u8::try_from(layer_idx).context("layer index out of range")?;

        // 1. Program button actions
        let mut button_count = 0;
        for row in &layer.buttons {
            for key_str in row {
                let action = protocol::Action::parse(key_str)?;
                let key_id = protocol::key_id_for_button(button_count)?;
                packets.push(action.to_packet(key_id, layer_u8));
                button_count += 1;
            }
        }

        // 2. Program knob actions
        for (knob_idx, knob) in layer.knobs.iter().enumerate() {
            for (event, binding) in knob.bindings() {
                let key_id = protocol::key_id_for_knob(button_count, knob_idx, event)?;
                // A sequence needs the 0xFD writer; a single action keeps the
                // 0xFE path. `Binding::to_packet` decides, so the CLI and the
                // daemon cannot drift on it.
                packets.push(binding.to_packet(key_id, layer_u8)?);
            }
        }

        // 3. Program layer LED if specified in config
        if let Some(ref led_mode) = layer.led {
            led_packets.push(protocol::build_led_packet(layer_u8, led_mode)?);
        }
    }
    Ok(Flash {
        slots: packets,
        leds: led_packets,
    })
}

pub fn run_upload(file: Option<PathBuf>, layer: Option<u8>, knob_only: bool) -> Result<()> {
    let Flash {
        slots: packets,
        leds: led_packets,
    } = plan_upload(file, layer, knob_only)?;
    goh_tui::outln!("{START} Opening Anticater device via native IOHIDManager (no sudo)...");
    // `write_slots` clears each slot before writing it: neither write
    // command clears every byte it does not set, so a slot that used to hold
    // a keyboard chord kept that chord's modifier byte under a mouse binding
    // written over it (found when a corrected layout flashed two mouse
    // gestures over old chords and came back with `01 08` at bytes 10-11).
    // It then reads the whole table back: `hid_write` succeeding says the
    // packet was well-formed, not that the firmware reads the slot it
    // addressed. There is no way to skip that read; `--no-verify` was one.
    let (written, leds) = device::with_device(move |dev| {
        let written = device::write_slots(dev, &packets)?;
        let mut leds = Vec::with_capacity(led_packets.len());
        for packet in &led_packets {
            leds.push(device::write_led(dev, packet)?);
            sleep(Duration::from_millis(firmware::LED_INTER_LAYER_SETTLE_MS));
        }
        Ok((written, leds))
    })?;
    goh_tui::outln!("{}", flash_report(&written.verdicts));
    for led in &leds {
        let icon = if matches!(led, device::LedVerdict::Confirmed { .. }) {
            OK
        } else {
            WARN
        };
        goh_tui::outln!("{icon} {}", led.describe());
    }
    // An unconfirmed flash is a failed command, not a warning followed by
    // exit 0: a script that flashes and moves on must be able to tell.
    written.ensure_confirmed()?;
    device::ensure_leds_confirmed(&leds)
}

/// What the device now holds, not what was sent to it.
///
/// The old message was "Configuration successfully written", printed on the
/// strength of `hid_write` not erroring -- which it does not do for a
/// well-formed packet addressed to a slot the firmware stores and never
/// reads. That is how knob bindings went to key IDs 16/17/18 on a device
/// that reads 4/5/6, for every flash, with a success line each time.
pub fn flash_report(
    verdicts: &[(device::verify::SlotAddr, device::verify::SlotVerdict)],
) -> String {
    use device::verify::{summarize, SlotVerdict};
    let count = |want| verdicts.iter().filter(|(_, v)| *v == want).count();
    let confirmed = count(SlotVerdict::Confirmed);
    let slots = goh_tui::counted(verdicts.len(), "slot");
    let Some(problem) = summarize(verdicts) else {
        return format!(
            "{OK} Configuration written and read back: {confirmed} of {slots} confirmed."
        );
    };
    let mut said =
        format!("{WARN} Wrote {slots}; only {confirmed} read back as expected.\n        {problem}");
    // Only a MISMATCH means the write went somewhere the firmware does not
    // read. A slot the dump simply never showed says nothing about the
    // write, and sending the user to check their layout over it would be
    // advice about the wrong problem.
    if count(SlotVerdict::Mismatched) > 0 {
        said.push_str(
            "\n        Check the device's button count: knob slots follow the\
             \n        buttons, and a wrong count writes to slots nothing reads.",
        );
    }
    said
}

pub fn run_led(layer: u8, mode: &[String]) -> Result<()> {
    let mode_str = mode.join(" ");
    goh_tui::outln!(
        "{START} Setting LED mode for layer {}: '{}'...",
        layer,
        mode_str
    );
    let packet = protocol::build_led_packet(layer, &mode_str)?;
    // Read before writing: re-setting the stored mode is a no-op change,
    // and mode changes are what wedge this firmware's renderer until a
    // replug. A skipped write is reported as what it is, not as a failure.
    let want = antiknob::led::skippable_mode_number(&mode_str);
    let written = device::with_device(move |dev| {
        if let (Some(w), Ok(current)) = (want, device::read_led_mode(dev, layer)) {
            if current == w {
                return Ok(None);
            }
        }
        device::write_led(dev, &packet).map(Some)
    })?;
    if let Some(verdict) = &written {
        // An unconfirmed write fails the command, as it fails `upload`
        // and the keymap flash: it used to print WARN and exit 0.
        verdict.confirmed()?;
        goh_tui::outln!("{OK} {}", verdict.describe());
    }
    if written.is_none() {
        goh_tui::outln!("{OK} Layer {layer} already holds that mode; no write sent.");
    } else {
        println!("        If the ring doesn't follow, unplug/replug the knob -- its renderer can wedge after a mode change.");
    }
    Ok(())
}
/// Report the knob mode per device layer, read from the device's table --
/// the same reply MCP's `get_knob_mode` returns, through the same dispatch.
pub fn run_knob_mode(buttons: Option<usize>) -> Result<()> {
    let mut ctx = api::ApiContext::new(host::default_config_path()?, None);
    let v = api::execute_command(&mut ctx, api::Command::GetKnobMode { buttons })?;
    let mode = v["mode"].as_str().unwrap_or("unknown");
    goh_tui::outln!("{OK} Knob mode: {mode}");
    if let Some(summary) = v["device_binding_summary"].as_str() {
        println!("        {summary}");
    }
    Ok(())
}

pub fn run_led_read(layer: u8, raw: bool) -> Result<()> {
    goh_tui::outln!("{START} Opening Anticater device via native IOHIDManager (no sudo)...");
    let (mode, dump) = device::with_device(move |dev| {
        let mode = device::read_led_mode(dev, layer);
        let dump = if raw {
            let mut payload = [0u8; firmware::REPORT_LEN];
            payload[0] = firmware::LED_QUERY_CMD;
            payload[1] = firmware::LED_QUERY_SUB;
            payload[2] = layer;
            let mut buf = [0u8; firmware::REPORT_LEN];
            match device::send_report(dev, &payload).and_then(|()| {
                dev.read_timeout(&mut buf, firmware::LED_READ_TIMEOUT_MS)
                    .map_err(anyhow::Error::from)
            }) {
                Ok(n) => Some(buf[..n].to_vec()),
                Err(_) => None,
            }
        } else {
            None
        };
        Ok((mode, dump))
    })?;

    match mode {
        Ok(mode) => {
            // One definition. This used to carry its own copy of the mode
            // table -- the 1189:884x names -- so `led-read` kept reporting
            // "press" for mode 4 after the shared table was corrected to
            // "rainbow" for this device.
            let label = api::led_mode_name(mode);
            goh_tui::outln!("{OK} Layer {} LED mode: {} ({})", layer, mode, label);
        }
        Err(e) => goh_tui::outln!("{WARN} LED read failed: {}", e),
    }
    if let Some(bytes) = dump {
        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
        println!("        raw ({}B): {}", bytes.len(), hex.join(" "));
    }
    Ok(())
}
pub fn run_show_keys() {
    // Rendered from `vocabulary`, the same tables the parser reads and the
    // MCP `show_keys` tool returns. This used to be a hand-written list and
    // it had already drifted: `fastforward`, `rewind` and `eject` parsed for
    // a whole session without ever appearing here.
    let render = |label: &str, names: Vec<&str>| {
        println!("{label}:");
        for chunk in names.chunks(9) {
            println!("  {}", chunk.join(", "));
        }
        println!();
    };
    let names = |t: &[(&'static str, u8)]| t.iter().map(|(n, _)| *n).collect::<Vec<_>>();
    render("Modifiers", names(antiknob::vocabulary::MODIFIER_NAMES));
    render("Keys", names(antiknob::vocabulary::KEY_NAMES));
    render(
        "Media Keys",
        antiknob::vocabulary::MEDIA_NAMES
            .iter()
            .map(|(n, _)| *n)
            .collect(),
    );
    render("Mouse Actions", antiknob::vocabulary::MOUSE_NAMES.to_vec());
    render(
        "Touch Gestures (one per slot, device-only)",
        antiknob::vocabulary::TOUCH_NAMES
            .iter()
            .map(|(n, _)| *n)
            .collect(),
    );
    println!("Chords join a modifier and a key with '-' or '+', e.g. cmd-c.");
}
/// How many buttons the target device has, from the layout rather than a
/// constant. `--buttons` wins when given; otherwise the config file is the
/// source of truth, and its absence is an error rather than a fallback --
/// a guessed count is how knob bindings landed in slots nothing reads.
pub fn run_import_presets(out: Option<PathBuf>, force: bool) -> Result<()> {
    let (cfg, leds, warnings) = host::migrate::migrate_all_presets();
    goh_tui::outln!(
        "{START} Migrated {} to host layers.",
        goh_tui::counted(cfg.layers.len(), "preset")
    );
    println!("        Note: {}", host::migrate::REINTERPRET_NOTE);
    for w in &warnings {
        goh_tui::outln!("{WARN} {}", w);
    }
    goh_tui::outln!("{START} Companion device LED specs (apply with: antiknob led <layer> ...):");
    for (i, (name, spec)) in leds.iter().enumerate() {
        println!("        layer {i} ({name}): {spec}");
    }
    let json = cfg.to_json_pretty();
    if let Some(path) = out {
        // Asked without following a link: one whose target is away is there.
        if path.symlink_metadata().is_ok() && !force {
            goh_tui::outln!(
                "{ERR} {} exists; refusing to overwrite without --force.",
                path.display()
            );
            return Ok(());
        }
        host::config_backup::write_with_backup(&path, &json)?;
        goh_tui::outln!("{OK} Wrote host config to {}.", path.display());
    } else {
        println!("--- host.json ---");
        println!("{json}");
    }
    Ok(())
}
pub fn run_list_apps() {
    let dirs = apps::default_app_dirs();
    goh_tui::outln!("{START} Scanning {:?} ...", dirs);
    let found = apps::scan_app_dirs(&dirs);
    if found.is_empty() {
        goh_tui::outln!("{WARN} No .app bundles found.");
        return;
    }
    for app in &found {
        match &app.bundle_id {
            Some(id) => println!("        {:<40} {}", app.name, id),
            None => println!("        {:<40} (no bundle id)", app.name),
        }
    }
    goh_tui::outln!(
        "{OK} {}. Use bundle IDs in launchApp/quitApp actions.",
        goh_tui::counted(found.len(), "app")
    );
}

/// Print the hold instrument's distribution (AK.HOLDMEASURE).
pub fn run_hold_gaps() -> Result<()> {
    let path = antiknob::host::hold_stats::default_path()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            goh_tui::outln!(
                "{WARN} No samples yet: {} does not exist. The daemon writes it as slot chords are used.",
                path.display()
            );
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    goh_tui::outln!("{START} Hold gaps from {}", path.display());
    print!(
        "{}",
        antiknob::host::hold_stats::render(&antiknob::host::hold_stats::summarize(&text))
    );
    Ok(())
}
