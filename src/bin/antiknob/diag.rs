//! Reverse-engineering and diagnostic commands.
//!
//! Split out of `cmds` for the file-length gate, along a real seam: these
//! three read or poke the device without changing a binding. `listen` snoops
//! input reports, `read-slots` dumps the slot table, `raw` sends a payload
//! for protocol work. Nothing here interprets a config.

use antiknob::device;
use antiknob::firmware::{DEVICE_LAYERS, SLOT_BURST_QUERIES, SLOT_BURST_WIDTH};
use goh_tui::{OK, START, WARN};

use anyhow::{Context, Result};
use std::thread::sleep;
use std::time::Duration;

/// Parse hex byte strings ("FC", "0xfc") into a payload. Pure for testing.
fn parse_hex_bytes(parts: &[String]) -> Result<Vec<u8>> {
    parts
        .iter()
        .map(|s| {
            let s = s
                .strip_prefix("0x")
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            u8::from_str_radix(s, 16).map_err(|_| anyhow::anyhow!("Bad hex byte '{s}'"))
        })
        .collect()
}

/// The `VID:PID` filters, all read before a device is opened.
pub fn listen_filters(devices: &[String]) -> Result<Vec<device::snoop::DeviceFilter>> {
    let filters = devices
        .iter()
        .map(|d| device::snoop::parse_device_filter(d).map_err(|e| anyhow::anyhow!(e)))
        .collect::<Result<Vec<_>>>()?;
    if filters.is_empty() {
        goh_tui::outln!(
            "{START} Opening every supported device for snooping (non-exclusive, no sudo)..."
        );
    } else {
        goh_tui::outln!(
            "{START} Opening {} for snooping...",
            goh_tui::counted(filters.len(), "filtered device")
        );
    }
    Ok(filters)
}

pub fn run_listen(timeout_secs: u64, devices: &[String]) -> Result<()> {
    use std::time::Instant;
    let filters = listen_filters(devices)?;
    // The whole snoop loop runs on the HID thread: `SnoopIface` holds live
    // `HidDevice` handles, which must never cross a thread boundary.
    device::with_hid(move |api| {
        let ifaces = device::open_all_interfaces_on(api, &filters)?;
        if ifaces.is_empty() {
            if filters.is_empty() {
                goh_tui::outln!("{WARN} No supported devices detected on USB.");
            } else {
                goh_tui::outln!(
                    "{WARN} No supported device matched the given VID:PID {}.",
                    goh_tui::noun(filters.len(), "filter")
                );
            }
            return Ok(());
        }
        for iface in &ifaces {
            println!("        watching {} ({})", iface.label, iface.detail);
        }
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        goh_tui::outln!(
            "{START} Snooping for {}s: twist / press / hold the knob (mouse stays usable)...",
            timeout_secs
        );
        let mut buf = [0u8; antiknob::firmware::REPORT_LEN];
        while Instant::now() < deadline {
            for iface in &ifaces {
                match iface.device.read_timeout(&mut buf, 20) {
                    Ok(0) => {}
                    Ok(n) => {
                        if buf[..n].iter().any(|&b| b != 0) {
                            let hex: Vec<String> =
                                buf[..n].iter().map(|b| format!("{b:02x}")).collect();
                            let note = device::snoop::decode_input(&iface.usages, &buf[..n]);
                            println!(
                                "        [{}] +{}B: {}   {}",
                                iface.label,
                                n,
                                hex.join(" "),
                                note
                            );
                        }
                    }
                    Err(e) => {
                        goh_tui::outln!("{WARN} Read error on {}: {}", iface.label, e);
                    }
                }
            }
        }
        Ok(())
    })?;
    goh_tui::outln!("{OK} Listen window closed.");
    Ok(())
}
/// Dump the WHOLE slot table using the vendor's burst read.
///
/// Three queries instead of eighteen, and it covers keys the per-slot walk
/// never reaches: that walk uses the declared layout's width, so on a
/// six-slot layout it stops at key 6 and cannot see the bindings an older
/// version of this tool wrote to keys 16-18.
pub fn run_read_full() -> Result<()> {
    goh_tui::outln!("{START} Opening Anticater device via native IOHIDManager (no sudo)...");
    goh_tui::outln!(
        "{START} Reading the whole table ({} burst queries at width {})...",
        SLOT_BURST_QUERIES,
        SLOT_BURST_WIDTH
    );
    let table = device::with_device(|dev| Ok(device::read_full_table(dev)))?;
    let mut bound = 0usize;
    for record in &table {
        let hex: Vec<String> = record.iter().map(|b| format!("{b:02x}")).collect();
        let note = if device::verify::is_synthetic_default(record) {
            "  (firmware default, not a binding)"
        } else {
            bound += 1;
            ""
        };
        println!("        {}{}", hex.join(" "), note);
    }
    goh_tui::outln!(
        "{OK} {} read, {} configured (device state unchanged).",
        goh_tui::counted(table.len(), "slot"),
        bound
    );
    Ok(())
}

/// Which groups a slot read asks for, and how many counters of each.
pub fn slot_read_plan(slots_per_layer: u8, wide: bool) -> (Vec<u8>, u8) {
    // `wide` keeps the old exploratory sweep for protocol work; the default
    // asks the device for its actual table using the addressing scheme in
    // `device::slot_table_addresses`.
    let groups: Vec<u8> = if wide {
        (antiknob::policy::WIDE_GROUP_FIRST..=antiknob::policy::WIDE_GROUP_LAST).collect()
    } else {
        vec![slots_per_layer]
    };
    let counters: u8 = if wide {
        antiknob::policy::WIDE_COUNTERS
    } else {
        slots_per_layer.saturating_mul(DEVICE_LAYERS)
    };
    goh_tui::outln!(
        "{START} Reading slot table ({}, counters 1-{})...",
        goh_tui::counted(groups.len(), "group"),
        counters
    );
    (groups, counters)
}

pub fn run_read_slots(slots_per_layer: u8, wide: bool) -> Result<()> {
    goh_tui::outln!("{START} Opening Anticater device via native IOHIDManager (no sudo)...");
    let (groups, counters) = slot_read_plan(slots_per_layer, wide);
    device::with_device(move |dev| {
        for group in groups {
            for counter in 1u8..=counters {
                match device::read_slot(dev, group, counter) {
                    Ok(bytes) => {
                        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
                        println!(
                            "        group=0x{:02x} counter={} ({}B): {}",
                            group,
                            counter,
                            bytes.len(),
                            hex.join(" ")
                        );
                    }
                    Err(e) => {
                        println!("        group=0x{group:02x} counter={counter}: READ FAILED: {e}");
                    }
                }
                sleep(Duration::from_millis(antiknob::firmware::SLOT_WALK_GAP_MS));
            }
        }
        Ok(())
    })?;
    goh_tui::outln!("{OK} Slot dump complete (device state unchanged).");
    Ok(())
}
pub fn run_raw(bytes: &[String], read: bool, reads: usize) -> Result<()> {
    let payload = parse_hex_bytes(bytes)?;
    let sent = payload.len();
    goh_tui::outln!("{START} Opening Anticater device via native IOHIDManager (no sudo)...");
    let reply = device::with_device(move |dev| {
        device::send_report(dev, &payload)?;
        if !read {
            return Ok(Vec::new());
        }
        // Read repeatedly, because a single query may answer with a BURST:
        // the vendor's `FA 19 00 01` looks like one read here but repopulates
        // its whole UI, which one 64-byte reply cannot do. A query that does
        // not answer at all is a normal outcome when sweeping, so a timeout
        // ends the burst rather than failing.
        let mut out = Vec::new();
        let mut buf = [0u8; antiknob::firmware::REPORT_LEN];
        for _ in 0..reads {
            match dev.read_timeout(&mut buf, antiknob::policy::RAW_READ_TIMEOUT_MS) {
                Ok(n) if n > 0 => out.push(buf[..n].to_vec()),
                _ => break,
            }
        }
        Ok(out)
    })?;
    goh_tui::outln!("{OK} Raw {sent}-byte payload sent.");
    if read && reply.is_empty() {
        println!("        no reply within 250ms");
    }
    for (i, r) in reply.iter().enumerate() {
        let hex: Vec<String> = r.iter().map(|b| format!("{b:02x}")).collect();
        println!("        reply {} ({}B): {}", i + 1, r.len(), hex.join(" "));
    }
    Ok(())
}

/// Walk every LED mode on one layer, holding each long enough to see it.
///
/// The request was a breathing colour per layer, and nothing in the mapped
/// mode table is known to breathe -- `led_mode_name` even reports a mode 5
/// ("custom") that no name here produces. Rather than pick a mode and hope,
/// this shows each one in turn and says what the device reads back, so the
/// answer comes from looking at the knob.
///
/// The layer's original mode is restored at the end, including when a mode
/// fails to apply: a diagnostic that leaves the hardware changed is a
/// diagnostic nobody runs twice.
pub fn run_led_probe(layer: u8, dwell_secs: u64, color: &str) -> Result<()> {
    use antiknob::firmware::LED_MODE_NAMES;

    let before = device::with_device(move |dev| device::read_led_mode(dev, layer))
        .context("cannot read the layer's current LED mode; refusing to change it")?;
    goh_tui::outln!(
        "{START} Layer {} is on mode {} now; it will be restored at the end.",
        layer,
        before
    );
    println!("        Watch the knob. Report which mode, if any, BREATHES.");
    println!("        If a mode stops rendering mid-walk, the firmware renderer");
    println!("        has wedged: unplug/replug the knob, then re-run -- the modes");
    println!("        already shown are still valid.");
    for (idx, name) in LED_MODE_NAMES.iter().enumerate() {
        let spec = if *name == "off" {
            (*name).to_string()
        } else {
            format!("{name} {color}")
        };
        let packet = match antiknob::protocol::build_led_packet(layer, &spec) {
            Ok(p) => p,
            Err(e) => {
                println!("        mode {idx} ({name}): cannot build packet: {e}");
                continue;
            }
        };
        let readback = device::with_device(move |dev| {
            // Through `send_led`, like every other LED write: a bare
            // report stores the mode without rendering it, which would
            // make every probed mode read back correctly while the knob
            // shows none of them -- a probe that cannot fail is no probe.
            device::write_led(dev, &packet)
        });
        match readback {
            Ok(got) => println!("        mode {idx} ({name}) -> {}", got.describe()),
            Err(e) => println!("        mode {idx} ({name}) -> FAILED: {e}"),
        }
        sleep(Duration::from_secs(dwell_secs));
    }

    let restore = format!("mode{before}");
    let restored = antiknob::protocol::build_led_packet(layer, &restore)
        .and_then(|p| device::with_device(move |dev| device::write_led(dev, &p)));
    match restored {
        Ok(device::LedVerdict::Confirmed { .. }) => {
            goh_tui::outln!("{OK} Restored layer {layer} to mode {before}.");
        }
        Ok(v) => goh_tui::outln!(
            "{WARN} Restore of layer {layer} not confirmed: {}\n\
                     Set it by hand with: antiknob led {layer} mode{before}",
            v.describe()
        ),
        Err(e) => goh_tui::outln!(
            "{WARN} Could not restore layer {layer} to mode {before}: {e}\n\
                     Set it by hand with: antiknob led {layer} mode{before}"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_bytes_parse_with_and_without_prefix() {
        assert_eq!(
            parse_hex_bytes(&["FC".to_string(), "0xfc".to_string(), "00".to_string()]).unwrap(),
            vec![0xFC, 0xFC, 0x00]
        );
        assert!(parse_hex_bytes(&["zz".to_string()]).is_err());
        assert!(parse_hex_bytes(&["123".to_string()]).is_err());
    }
}
