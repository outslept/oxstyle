// mod.rs
//! Configuration: locating and parsing config files, and resolving the effective
//! settings for each linted file.
mod extend;
mod load;
mod model;
mod overrides;
mod presets;
mod raw;
mod resolver;
mod store;

pub use model::{Config, ConfigError};
pub(crate) use model::{ReferenceFileEntry, ReferenceLoader};
pub use resolver::{ConfigPool, LoadedConfig, ResolveError};
pub use store::{ConfigStore, ResolvedConfig};

/// Config file names searched in each directory, in priority order.
pub const CONFIG_FILE_NAMES: &[&str] = &[
    ".oxstylerc.json",
    ".oxstylerc.jsonc",
    "oxstyle.config.ts",
    "oxstyle.config.mts",
];
