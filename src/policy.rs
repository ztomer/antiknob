//! Runtime policy: every process budget in one place.
//!
//! The companion to `firmware.rs`. That module holds what the HARDWARE is;
//! this one holds what the PROCESSES allow themselves: socket capacities
//! and timeouts, request-validation caps, retry budgets, backup rotation,
//! and the login-item label. Same rule, other direction: a budget that
//! describes process behaviour goes here, with a doc line naming the loop
//! it paces. User configuration (`host.json`, CLI flags) and test
//! scaffolding stay where they are -- those are inputs and fixtures, not
//! policy.
//!
//! Durations are plain numbers in the unit the call site needs (`_MS`,
//! `_SECS`), because `Duration` constants cannot feed the `i32`
//! milliseconds `hidapi` timeouts take without a cast at every site, and
//! a cast at every site is how a millisecond becomes a second.

// ---------------------------------------------------------------------------
// Socket server: capacities, timeouts, and paths.
// ---------------------------------------------------------------------------

/// Largest JSON-RPC request line accepted, bounding memory per connection
/// against an unbounded-read `DoS`.
pub const MAX_REQUEST_SIZE: usize = 65_536;

/// Concurrent client connections before the server refuses with
/// "Server busy" instead of stalling its accept loop.
pub const MAX_CONCURRENT_CLIENTS: usize = 16;

/// File mode of the bound socket (user-only read/write).
pub const SOCKET_FILE_MODE: u32 = 0o600;

/// Directory mode of the daemon state dir under Application Support.
pub const STATE_DIR_MODE: u32 = 0o700;

/// Read/write timeout on an accepted client connection, in seconds.
pub const SOCKET_IO_TIMEOUT_SECS: u64 = 5;

/// Read/write timeout for one-shot client calls (`call_daemon_socket`),
/// in seconds. Longer than the server side: a full slot-table read walks
/// the device while the client waits.
pub const SOCKET_CALL_TIMEOUT_SECS: u64 = 30;

/// Poll interval of the socket accept loop and the daemon event loops, in
/// milliseconds. One value for all three: they all drain a queue, none of
/// them waits anything out.
pub const LOOP_TICK_MS: u64 = 50;

/// How long the grab tap holds back a slot-chord modifier press, in
/// milliseconds, waiting to see whether the rest of a slot chord follows.
/// The knob sends a chord as a zero-delay chain (one entry per modifier,
/// then the key), so the whole chord lands well inside this; a person's
/// lone modifier press is replayed when it runs out, or at once when any
/// other key arrives. Paced by the hold-expiry loop, `MOD_HOLD_TICK_MS`.
///
/// Set from `HOLD_READING`: twice the 99th percentile gap, rounded up to the
/// next tick, which also leaves a quarter above the longest gap seen. Shorter
/// leaks a late chord's modifier; longer only delays a person's keystroke.
/// Take a new reading (`antiknob hold-gaps`) before moving either.
pub const MOD_HOLD_MS: u64 = 60;

/// What the hold instrument recorded, in microseconds: first modifier press
/// to F-key, over every slot chord in the log.
#[derive(Debug, Clone, Copy)]
pub struct HoldReading {
    pub date: &'static str,
    pub chords: usize,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

/// `antiknob hold-gaps` on a knob in daily use, hold at 60 ms. A gap longer
/// than the hold in force cannot appear here: it is logged as an expiry,
/// beside every modifier a person pressed alone (15012 of them), so `max_us`
/// is the longest gap CAUGHT. The bound therefore rests on the percentile,
/// and may not be cut down to the maximum.
pub const HOLD_READING: HoldReading = HoldReading {
    date: "2026-12-16",
    chords: 167,
    p50_us: 419,
    p95_us: 6_868,
    p99_us: 28_663,
    max_us: 40_275,
};

/// Poll interval of the hold-expiry loop, in milliseconds. Finer than
/// `LOOP_TICK_MS` because a held modifier is a person's keystroke waiting.
pub const MOD_HOLD_TICK_MS: u64 = 5;

/// File the hold instrument appends to (AK.HOLDMEASURE), beside the socket
/// in the daemon state dir. See `host::hold_stats`.
pub const HOLD_LOG_FILE: &str = "hold-gaps.log";

/// Cap on `HOLD_LOG_FILE`, in bytes. Past it the oldest half is dropped. A
/// record is a dozen bytes, so this keeps several thousand chords.
pub const HOLD_LOG_CAP_BYTES: u64 = 65_536;

/// Connect retries for one-shot client calls: the daemon may be mid-start
/// when the first attempt lands. This many tries, this far apart, then the
/// "could not connect" error below.
pub const SOCKET_CONNECT_RETRIES: usize = 10;
pub const SOCKET_CONNECT_RETRY_MS: u64 = 25;

// ---------------------------------------------------------------------------
// Request validation caps.
// ---------------------------------------------------------------------------

/// Largest standalone keymap accepted for flashing, in bytes.
pub const KEYMAP_YAML_MAX_BYTES: usize = 65_536;

/// Longest `set_led` mode string, in characters.
pub const SET_LED_SPEC_MAX_LEN: usize = 64;

/// Highest device layer any LED write addresses: the firmware's last layer.
/// Layers above it store but can never render (PLAN H.4), so they refuse.
pub const SET_LED_LAYER_MAX: u8 = crate::firmware::DEVICE_LAYERS - 1;

/// Longest raw HID payload `send_raw` accepts, in bytes: one report.
pub const RAW_PAYLOAD_MAX_LEN: usize = 64;

/// Most slot counters one `read_slots` call walks.
pub const READ_SLOTS_COUNTERS_MAX: usize = 16;

// ---------------------------------------------------------------------------
// Daemon supervisor and login item.
// ---------------------------------------------------------------------------

/// Delay before rebuilding a dead event tap, in seconds. The supervisor
/// rebuilds forever; the reason is only re-logged when it changes.
pub const TAP_REBUILD_DELAY_SECS: u64 = 3;

/// `bootout` returns before the job is gone, so uninstall polls for the
/// label to clear: this many tries, this far apart, then gives up loudly
/// rather than bootstrapping into a domain that still holds it.
pub const BOOTOUT_POLLS: usize = 50;
pub const BOOTOUT_POLL_MS: u64 = 100;

/// The launchd agent label. One definition for the installer, the
/// uninstaller, and the target strings -- three spellings of this string
/// is how a label stops matching itself.
pub const LOGIN_AGENT_LABEL: &str = "com.antiknob.daemon";

// ---------------------------------------------------------------------------
// Config backups.
// ---------------------------------------------------------------------------

/// How many rotated `host.json.N` versions are kept. Older ones are
/// deleted, or the directory grows without bound.
pub const BACKUP_KEEP_COUNT: usize = 5;

// ---------------------------------------------------------------------------
// Diagnostics: patience budgets for human-driven probes.
// ---------------------------------------------------------------------------

/// Read timeout while sweeping raw payloads (`raw --read`), in
/// milliseconds. A query that answers nothing is a normal outcome when
/// sweeping, so the timeout ends the burst rather than failing.
pub const RAW_READ_TIMEOUT_MS: i32 = 250;

/// Poll interval while draining input reports during a gesture capture,
/// in milliseconds.
pub const CAPTURE_POLL_MS: i32 = 20;

/// Restore attempts for probe-armed slots before printing the put-it-back
/// commands. Failure after every attempt is reported with the exact
/// commands, never silently.
pub const PROBE_RESTORE_ATTEMPTS: u64 = 5;

/// Group range and counters for the exploratory `read-slots --wide` sweep.
/// The default bank the normal path reads lives in the firmware map; this
/// range is our own exploration choice, not a device property.
pub const WIDE_GROUP_FIRST: u8 = 0x00;
pub const WIDE_GROUP_LAST: u8 = 0x40;
pub const WIDE_COUNTERS: u8 = 8;

#[cfg(test)]
mod tests {
    use super::{HOLD_READING, MOD_HOLD_MS, MOD_HOLD_TICK_MS};

    /// The hold is what the recorded gaps say it is: twice the 99th
    /// percentile, up to the next tick, and clear of the longest gap.
    #[test]
    fn the_modifier_hold_follows_from_the_recorded_gaps() {
        let r = HOLD_READING;
        assert!(r.chords >= 100, "a 99th percentile needs 100 chords: {r:?}");
        assert!(
            r.p50_us <= r.p95_us && r.p95_us <= r.p99_us && r.p99_us <= r.max_us,
            "{r:?}"
        );
        let derived = (2 * r.p99_us).div_ceil(MOD_HOLD_TICK_MS * 1000) * MOD_HOLD_TICK_MS;
        assert_eq!(MOD_HOLD_MS, derived, "{r:?}");
        assert!(MOD_HOLD_MS * 1000 * 4 >= r.max_us * 5, "{r:?}");
    }
}
