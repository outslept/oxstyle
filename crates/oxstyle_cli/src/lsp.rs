//! Language server entry point for `--lsp`.

use std::path::Path;

use oxstyle::{absolute, file_kind::syntax_from_name};

use super::{
    Cli, Exit, IgnoreKind,
    error::{CliError, CliResult},
};

/// Runs the language server over stdio, mapping I/O setup failures to CLI errors.
pub(super) fn run_lsp(cli: &Cli) -> CliResult<Exit> {
    let cwd = std::env::current_dir().map_err(CliError::io)?;
    oxstyle_language_server::run_stdio(options(cli, &cwd)).map_err(CliError::io)?;
    Ok(Exit::Ok)
}

// Resolve CLI paths against the current directory once, so the server receives
// absolute paths independent of later cwd use.
fn options(cli: &Cli, cwd: &Path) -> oxstyle_language_server::Options {
    let config = cli.config.as_deref().map(|path| absolute(cwd, path));
    let config_basedir = cli
        .config_basedir
        .as_deref()
        .map(|path| absolute(cwd, path));
    let ignore_cli = cli.no_ignore(IgnoreKind::Cli);
    let ignore_path = if ignore_cli {
        Vec::new()
    } else {
        cli.ignore_path
            .iter()
            .map(|path| absolute(cwd, path))
            .collect()
    };
    let ignore_pattern = if ignore_cli {
        Vec::new()
    } else {
        cli.ignore_pattern.clone()
    };
    oxstyle_language_server::Options {
        cwd: cwd.to_path_buf(),
        config,
        config_basedir,
        patch: super::cli_patch(cli),
        custom_syntax: cli.custom_syntax.as_deref().and_then(syntax_from_name),
        quiet: cli.quiet,
        validate: cli.validate(),
        ignore_path,
        ignore_pattern,
        default_ignores: !cli.disable_default_ignores,
        ignore_files: !ignore_cli,
        config_ignores: !cli.no_ignore(IgnoreKind::Config),
    }
}
