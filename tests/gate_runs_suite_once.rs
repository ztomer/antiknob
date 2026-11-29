//! CIP.ANTIKNOB: the push gate runs the test suite ONCE.
//!
//! goh's `rust_gate.sh` (layer 1 of `tools/gate.sh --full`) runs every lib, bin and test target of
//! this crate in its coverage step, because `.gatesrc` sets `GOH_COV_FLOOR_RUST`: instrumented
//! when the Rust inputs changed, plain (`cargo test (plain)`) when the measurement is reused, and
//! plain in a land (`GOH_RUST_COVERAGE=plain`). A second `cargo test` in `tools/repo_gates.sh`
//! rebuilt the whole suite uninstrumented and ran it again: 39.8 s of a 151 s gate at load 17-23
//! on 16 cores (2026-11-29), for no verdict the coverage step had not already given. This crate
//! declares no examples or benches, so `--lib --bins --tests` is every target `--all-targets` ran.

const REPO_GATES: &str = include_str!("../tools/repo_gates.sh");
const GATESRC: &str = include_str!("../.gatesrc");
const MANIFEST: &str = include_str!("../Cargo.toml");

fn live_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

#[test]
fn repo_gates_does_not_rerun_the_suite_the_coverage_step_runs() {
    let reruns: Vec<&str> = live_lines(REPO_GATES)
        .filter(|l| l.contains("cargo test") || l.contains("cargo nextest"))
        .collect();
    assert!(
        reruns.is_empty(),
        "tools/repo_gates.sh runs the suite a second time: {reruns:?}"
    );
}

#[test]
fn the_coverage_step_that_runs_the_suite_is_configured() {
    assert!(
        live_lines(GATESRC).any(|l| l.starts_with("GOH_COV_FLOOR_RUST=")),
        "no GOH_COV_FLOOR_RUST in .gatesrc: rust_gate.sh would run no test, so the suite needs its own step"
    );
}

#[test]
fn every_test_target_is_one_the_coverage_step_selects() {
    // The coverage step selects lib, bins and tests; an example or bench would be built and run
    // only by `cargo test --all-targets`.
    for section in ["[[example]]", "[[bench]]"] {
        assert!(
            !live_lines(MANIFEST).any(|l| l == section),
            "Cargo.toml declares {section}: the coverage step does not run it"
        );
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for dir in ["examples", "benches"] {
        assert!(
            !root.join(dir).exists(),
            "{dir}/ exists: the coverage step does not run it"
        );
    }
}
