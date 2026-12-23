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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_map_paths_and_ignore_switches() {
        let cwd = std::env::temp_dir();
        let cli = Cli::try_parse_from([
            "oxstyle",
            "--config",
            "configs/style.json",
            "--config-basedir",
            "base",
            "--ignore-path",
            ".customignore",
            "--ignore-pattern",
            "vendor/**",
            "--custom-syntax",
            "scss",
            "--quiet",
            "--no-validate",
            "--disable-default-ignores",
            "--no-ignore=config",
            "--report-needless-disables",
        ])
        .unwrap();
        let mapped = options(&cli, &cwd);
        assert_eq!(mapped.cwd, cwd);
        assert_eq!(mapped.config, Some(cwd.join("configs/style.json")));
        assert_eq!(mapped.config_basedir, Some(cwd.join("base")));
        assert!(mapped.patch.report_needless_disables.is_some());
        assert!(mapped.custom_syntax.is_some());
        assert!(mapped.quiet);
        assert!(!mapped.validate);
        assert_eq!(mapped.ignore_path, [cwd.join(".customignore")]);
        assert_eq!(mapped.ignore_pattern, ["vendor/**"]);
        assert!(!mapped.default_ignores);
        assert!(mapped.ignore_files);
        assert!(!mapped.config_ignores);

        let cli = Cli::try_parse_from([
            "oxstyle",
            "--ignore-path",
            ".customignore",
            "--ignore-pattern",
            "vendor/**",
            "--no-ignore=cli",
        ])
        .unwrap();
        let mapped = options(&cli, &cwd);
        assert!(mapped.ignore_path.is_empty());
        assert!(mapped.ignore_pattern.is_empty());
        assert!(!mapped.ignore_files);
        assert!(mapped.config_ignores);
        assert!(mapped.default_ignores);
        assert!(mapped.validate);
    }
}
