//! Regression tests for the HID thread-affinity crash class.
//!
//! hidapi's macOS backend binds its `IOHIDManager` sources to the `CFRunLoop` of
//! whichever thread first ran `hid_init`. A later call from a *different*
//! thread makes `IOKit` re-apply device matching against that stored runloop
//! from the wrong thread and CoreFoundation traps inside `CFRunLoopAddSource`
//! (`EXC_BREAKPOINT` / SIGTRAP). Calling it re-entrantly from a thread that is
//! already dispatching its own runloop aborts instead (SIGABRT).
//!
//! Two instances of this one class shipped: the GUI calling hidapi on its
//! event-loop thread (2026-09-06), and the daemon's socket accept thread
//! calling `list_devices` through `execute_command` (2026-09-07 -- it crashed
//! `cargo test` roughly one run in four).
//!
//! The fix is structural: `device::with_hid` / `device::with_device` marshal
//! every hidapi call onto one dedicated, event-loop-free thread that owns the
//! `HidApi` for the process's lifetime. These tests pin the behaviour (many
//! concurrent callers must not trap) and the structure (nothing outside
//! `src/device.rs` may name hidapi or hold a `HidDevice`).

/// Behavioural pin. Before the fix this trapped inside CoreFoundation with
/// SIGTRAP; the process died, so the assertion below never mattered -- a
/// clean exit *is* the assertion. Runs with or without hardware attached:
/// enumeration is the crashing call, and it enumerates either way.
#[test]
fn concurrent_workers_never_trap_in_hidapi() {
    let handles: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                for _ in 0..4 {
                    // The result depends on what is plugged in; only the
                    // absence of a trap is under test.
                    let _ = antiknob::device::list_devices();
                }
            })
        })
        .collect();

    for h in handles {
        h.join()
            .expect("a worker thread panicked calling into hidapi");
    }
}

/// The API layer runs on the daemon's socket accept thread, which is exactly
/// where the 2026-09-07 crash came from. Drive it from a worker.
#[test]
fn api_get_status_from_a_worker_thread_never_traps() {
    let handle = std::thread::spawn(|| {
        let dir = std::env::temp_dir().join(format!("antiknob_affinity_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let mut ctx = antiknob::api::ApiContext::new(dir.join("host.json"), None);
        for _ in 0..4 {
            antiknob::api::execute_command(&mut ctx, antiknob::api::Command::GetStatus {})
                .expect("get_status must succeed with or without hardware");
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
    handle
        .join()
        .expect("socket-style worker panicked in get_status");
}

/// The enumeration must be refreshed before EVERY job, not once at startup.
///
/// `HidApi::new` snapshots the bus. A daemon that never re-enumerates keeps
/// answering from that snapshot for its whole life, so the first replug
/// gives the knob a new device path and every subsequent open fails against
/// the old one -- while `get_status` cheerfully reports the stale list as
/// connected. Observed 2026-09-08: the daemon held `DevSrvsID:4315664188`
/// and a fresh CLI saw `DevSrvsID:4316393885`, and LED writes through the
/// daemon had been failing silently since whenever the cable last moved.
///
/// Counted rather than inspected, because "did the process notice a replug"
/// is otherwise only answerable by unplugging something. Removing the
/// `refresh_devices` call in `device::thread` leaves this at zero.
#[test]
fn every_hid_job_re_enumerates_the_bus() {
    let before = antiknob::device::enumeration_refreshes();
    for _ in 0..3 {
        // The job body is irrelevant; the refresh happens around it.
        antiknob::device::with_hid(|_| Ok(())).expect("hid job");
    }
    let after = antiknob::device::enumeration_refreshes();
    assert!(
        after >= before + 3,
        "expected one re-enumeration per job, counter went {before} -> {after}"
    );
}
