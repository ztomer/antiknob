//! The generated CLI, and every argument's way from the line to the command.

use super::*;

/// The call a line parses to. Nothing here runs one: half of them write to
/// the knob.
fn parsed(line: &[&str]) -> Call {
    let matches = cli()
        .try_get_matches_from(std::iter::once(&"antiknob").chain(line))
        .unwrap_or_else(|e| panic!("{line:?}: {e}"));
    call_for(&matches).unwrap_or_else(|e| panic!("{line:?}: {e}"))
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

/// Every argument set, each to a value of its own, so an argument dropped or
/// handed to its neighbour shows.
fn layout_lines() -> Vec<(Vec<&'static str>, Call)> {
    vec![
        (vec!["status", "--json"], Call::Status { json: true }),
        (
            vec!["validate", "a.yaml"],
            Call::Validate {
                file: Some("a.yaml".into()),
            },
        ),
        (
            vec!["upload", "a.yaml", "--layer", "2", "--knob-only"],
            Call::Upload {
                file: Some("a.yaml".into()),
                layer: Some(2),
                knob_only: true,
            },
        ),
        (
            vec!["led", "1", "backlight", "red"],
            Call::SetLed {
                layer: 1,
                mode: words(&["backlight", "red"]),
            },
        ),
        (
            vec!["led-read", "2", "--raw"],
            Call::GetLed {
                layer: 2,
                raw: true,
            },
        ),
        (vec!["show-keys"], Call::ShowKeys),
        (
            vec![
                "bind-slots",
                "--config",
                "a.yaml",
                "--buttons",
                "3",
                "--layer",
                "2",
                "--dry-run",
            ],
            Call::BindSlots {
                config: Some("a.yaml".into()),
                buttons: Some(3),
                layer: Some(2),
                dry_run: true,
            },
        ),
        (
            vec![
                "bind-seq",
                "--key",
                "5",
                "--layer",
                "2",
                "--delay-ms",
                "70",
                "--dry-run",
                "cmd-c",
                "mute",
            ],
            Call::BindSequence {
                key: 5,
                layer: 2,
                dry_run: true,
                delay_ms: 70,
                actions: words(&["cmd-c", "mute"]),
            },
        ),
        (
            vec!["listen", "--timeout-secs", "7", "--device", "1:2"],
            Call::Listen {
                timeout_secs: 7,
                devices: words(&["1:2"]),
            },
        ),
    ]
}

/// The rest of them: the instruments and the server.
fn instrument_lines() -> Vec<(Vec<&'static str>, Call)> {
    vec![
        (
            vec!["import-presets", "--out", "h.json", "--force"],
            Call::ImportPresets {
                out: Some("h.json".into()),
                force: true,
            },
        ),
        (vec!["list-apps"], Call::ListApps),
        (vec!["hold-gaps"], Call::HoldGaps),
        (
            vec!["read-slots", "--config", "a.yaml", "--wide"],
            Call::ReadSlots {
                config: Some("a.yaml".into()),
                wide: true,
            },
        ),
        (vec!["read-slots", "--full"], Call::ReadFull),
        (
            vec![
                "probe-gestures",
                "--candidates",
                "7,9",
                "--control",
                "4",
                "--layer",
                "2",
                "--capture-secs",
                "11",
                "--config",
                "a.yaml",
                "--device",
                "1:2",
            ],
            Call::ProbeGestures {
                control: Some(4),
                config: Some("a.yaml".into()),
                candidates: vec![7, 9],
                layer: 2,
                capture_secs: 11,
                devices: words(&["1:2"]),
            },
        ),
        (
            vec![
                "probe-gestures",
                "--map",
                "--layer",
                "2",
                "--capture-secs",
                "11",
                "--device",
                "1:2",
            ],
            Call::MapGestures {
                layer: 2,
                capture_secs: 11,
                devices: words(&["1:2"]),
            },
        ),
        (
            vec!["led-probe", "2", "--dwell-secs", "9", "--color", "blue"],
            Call::LedProbe {
                layer: 2,
                dwell_secs: 9,
                color: "blue".into(),
            },
        ),
        (
            vec!["raw", "--read", "--reads", "4", "FD", "FE"],
            Call::Raw {
                bytes: words(&["FD", "FE"]),
                read: true,
                reads: 4,
            },
        ),
        (
            vec!["knob-mode", "--buttons", "3"],
            Call::KnobMode { buttons: Some(3) },
        ),
        (
            vec!["mcp", "--config", "h.json", "--allow-destructive"],
            Call::Mcp {
                config: Some("h.json".into()),
                allow_destructive: true,
            },
        ),
    ]
}

/// Every command the CLI offers parses into its own call with every argument
/// in its own field, and no offered command is without a line here: a
/// registry entry nobody gave an arm fails rather than waiting to be run.
#[test]
fn every_argument_reaches_its_own_field_of_the_call() {
    let lines: Vec<_> = layout_lines()
        .into_iter()
        .chain(instrument_lines())
        .collect();
    for (line, want) in &lines {
        assert_eq!(&parsed(line), want, "{line:?}");
    }
    let tested: std::collections::BTreeSet<String> =
        lines.iter().map(|(line, _)| line[0].to_string()).collect();
    let offered: std::collections::BTreeSet<String> = cli()
        .get_subcommands()
        .map(|s| s.get_name().to_string())
        .collect();
    assert_eq!(tested, offered);
}

/// What a line that names nothing means. `dry_run` and `allow_destructive`
/// default to off, and a slot command asks for no layer it was not given.
#[test]
fn an_argument_left_out_takes_its_default() {
    for (line, want) in [
        (vec!["status"], Call::Status { json: false }),
        (
            vec!["bind-slots"],
            Call::BindSlots {
                config: None,
                buttons: None,
                layer: None,
                dry_run: false,
            },
        ),
        (
            vec!["bind-seq", "--key", "5", "a"],
            Call::BindSequence {
                key: 5,
                layer: 0,
                dry_run: false,
                delay_ms: 0,
                actions: words(&["a"]),
            },
        ),
        (
            vec!["upload"],
            Call::Upload {
                file: None,
                layer: None,
                knob_only: false,
            },
        ),
        (
            vec!["probe-gestures"],
            Call::ProbeGestures {
                control: None,
                config: None,
                candidates: vec![7, 8, 9, 10, 11],
                layer: 0,
                capture_secs: 45,
                devices: vec![],
            },
        ),
        (
            vec!["led-probe"],
            Call::LedProbe {
                layer: 0,
                dwell_secs: 3,
                color: "red".into(),
            },
        ),
        (
            vec!["mcp"],
            Call::Mcp {
                config: None,
                allow_destructive: false,
            },
        ),
    ] {
        assert_eq!(parsed(&line), want, "{line:?}");
    }
}

/// A number the field cannot hold is refused by name, never truncated onto
/// another slot.
#[test]
fn a_number_out_of_range_is_refused_by_name() {
    for (line, names) in [
        (&["bind-seq", "--key", "261", "a"][..], ["key", "261"]),
        (
            &["probe-gestures", "--candidates", "7,300"],
            ["candidates", "'300'"],
        ),
    ] {
        let matches = cli()
            .try_get_matches_from(std::iter::once(&"antiknob").chain(line))
            .unwrap();
        let err = call_for(&matches).unwrap_err().to_string();
        assert!(names.iter().all(|n| err.contains(n)), "{err}");
    }
}

/// clap validates its own definition; a malformed argument becomes a test
/// failure rather than a surprise for whoever runs the command.
#[test]
fn the_generated_cli_is_well_formed() {
    cli().debug_assert();
}

/// Every registry command the CLI claims to expose must actually render as a
/// subcommand. Generation is the whole point, so one that silently failed to
/// appear would defeat it.
#[test]
fn every_cli_command_in_the_registry_is_offered() {
    let app = cli();
    let offered: Vec<String> = app
        .get_subcommands()
        .map(|s| s.get_name().to_string())
        .collect();
    for spec in registry::COMMANDS.iter().filter(|s| s.cli.is_yes()) {
        assert!(
            offered.contains(&spec.cli_name()),
            "{} is missing from the CLI: {offered:?}",
            spec.cli_name()
        );
    }
    assert_eq!(offered.len(), registry::for_surface(false).count());
}
