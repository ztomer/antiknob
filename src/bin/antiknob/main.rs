//! `antiknob` -- the command line surface.
//!
//! The subcommands and their arguments are GENERATED from
//! `antiknob::api::registry::COMMANDS`, the same table the MCP tool list is
//! generated from. There is no enum of commands here to keep in step with
//! the tool definitions, because keeping two definitions in step is a thing
//! nobody does reliably: `bind-seq` existed here for a day with no MCP tool
//! at all, and `show-keys` never had one.
//!
//! What remains is the dispatch: turning parsed arguments into a call
//! (`call.rs`). That is genuinely per-command work and cannot be generated,
//! but a command cannot reach it without being in the registry, and
//! `main_tests.rs` gives every offered command a line it must parse.

use antiknob::api::registry::{self, Kind};
use anyhow::Result;
use call::Call;
use clap::{Arg, ArgAction, ArgMatches, Command};

mod binding;
mod call;
mod cmds;
mod diag;
mod probe;

/// Build the whole CLI from the registry.
fn cli() -> Command {
    let mut app = Command::new("antiknob")
        .version(env!("CARGO_PKG_VERSION"))
        .about(
            "Native macOS Apple Silicon configurator for Anticater VK01 Knob (MIT OR Apache-2.0)",
        )
        .subcommand_required(true)
        .arg_required_else_help(true);

    for spec in registry::for_surface(false) {
        let name: &'static str = Box::leak(spec.cli_name().into_boxed_str());
        let mut sub = Command::new(name).about(spec.about);
        for param in spec.params.iter().filter(|p| p.on_surface(false)) {
            sub = sub.arg(build_arg(param));
        }
        app = app.subcommand(sub);
    }
    app
}

/// One registry parameter as a clap argument.
fn build_arg(param: &registry::Param) -> Arg {
    let mut arg = Arg::new(param.name).help(param.about);

    if !param.positional {
        // `knob_only` is spelled `--knob-only`; the registry keeps the
        // Rust-side name so the extraction below can use it verbatim.
        let long: &'static str = Box::leak(param.name.replace('_', "-").into_boxed_str());
        arg = arg.long(long);
    }

    arg = match param.kind {
        Kind::Flag => arg.action(ArgAction::SetTrue),
        Kind::Str | Kind::Int | Kind::Object => arg.action(ArgAction::Set),
        // Comma-separated so `--candidates 7,8,9` works, and repeatable.
        Kind::IntList => arg.action(ArgAction::Append).value_delimiter(','),
        // Everything left on the line: an action sequence, a raw payload, an
        // LED mode with a colour. Hyphens are values here, not flags, or
        // `led 0 static white` could not name a chord like `cmd-c`.
        Kind::StrList => arg
            .action(ArgAction::Append)
            .num_args(1..)
            .allow_hyphen_values(true),
    };

    if param.required {
        arg = arg.required(true);
    }
    if let Some(default) = param.default {
        arg = arg.default_value(default);
    }
    arg
}

/// The call a matched command line describes.
///
/// Parsed under the registry's CANONICAL name, so an arm and a table entry
/// cannot disagree about which command this is.
fn call_for(matches: &ArgMatches) -> Result<Call> {
    let (name, m) = matches.subcommand().expect("a subcommand is required");
    let spec = registry::for_surface(false)
        .find(|s| s.cli_name() == name)
        .expect("clap only offers subcommands the registry defines");
    call::parse(spec.name, m)
}

fn main() -> Result<()> {
    call::run(call_for(&cli().get_matches())?)
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "plan_tests.rs"]
mod plan_tests;
