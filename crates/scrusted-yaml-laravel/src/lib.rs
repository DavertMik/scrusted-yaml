//! Rule files for [Laravel Rust](https://laravel.com/rust): `config/*.yml`, read with
//! [scrusted-yaml](https://docs.rs/scrusted-yaml).
//!
//! One switch, `RULES_MODE`, decides where the rules come from:
//!
//! | `RULES_MODE` | Rules come from |
//! |---|---|
//! | `auto` (default) | `live` when `APP_ENV=local`, `compiled` otherwise |
//! | `live` | `config/` on disk, reloaded when a file is saved; a broken file is refused and the previous version keeps serving |
//! | `compiled` | the files [`compiled!`] checked and built into the binary; a broken file fails `cargo build` |
//!
//! ```ignore
//! use scrusted_yaml_laravel::{RulesProvider, compiled};
//!
//! Application::configure()
//!     .with_providers(|providers| {
//!         providers.add(RulesProvider::new(compiled!("config")).shape::<Limits>("rate-limits.yml"));
//!     })
//!     .run()
//! ```
//!
//! A handler takes the rules as `Inject<Rules>`:
//!
//! ```ignore
//! async fn api(rules: Inject<Rules>, team: Team) -> laravel::Result<String> {
//!     let limits: Limits = rules.resolve_as("rate-limits.yml", &vars! { plan: team.plan }, &ResolveOptions::default())?;
//!     Ok(format!("{} per minute", limits.per_minute))
//! }
//! ```

mod commands;

pub use commands::{RulesStatus, RulesTest};
pub use scrusted_yaml;
pub use scrusted_yaml::{ResolveOptions, vars};
pub use scrusted_yaml_laravel_macros::compiled;

use laravel::config::app::Environment;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use scrusted_yaml::live::{Live, ReloadEvent};
use scrusted_yaml::{Builder, DiskFiles, HostError, Map, MarkerOutput, MemoryFiles, Problem, ScrustedYaml, Value};
use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

/// The rule files [`compiled!`] checked and built into the binary.
#[derive(Clone, Copy, Debug)]
pub struct Compiled {
    folder: &'static str,
    directory: &'static str,
    files: &'static [(&'static str, &'static str)],
    markers: &'static [&'static str],
    computed: &'static [&'static str],
    strict: bool,
}

impl Compiled {
    #[doc(hidden)]
    #[must_use]
    pub const fn __new(
        folder: &'static str,
        directory: &'static str,
        files: &'static [(&'static str, &'static str)],
        markers: &'static [&'static str],
        computed: &'static [&'static str],
        strict: bool,
    ) -> Self {
        Compiled { folder, directory, files, markers, computed, strict }
    }

    /// The folder as `compiled!` names it, relative to the crate: live mode reads it too.
    #[must_use]
    pub fn folder(&self) -> &'static str {
        self.folder
    }

    /// The folder the files were compiled from, on the machine that built the binary.
    #[must_use]
    pub fn directory(&self) -> &Path {
        Path::new(self.directory)
    }

    /// Every file, as name and text. Names are relative to the folder, as in live mode.
    #[must_use]
    pub fn files(&self) -> &'static [(&'static str, &'static str)] {
        self.files
    }
}

/// Where the rules come from: the `RULES_MODE` variable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RulesMode {
    /// `live` when `APP_ENV=local`, `compiled` otherwise.
    #[default]
    Auto,
    /// The folder on disk, watched: a saved file goes live once it passes its checks.
    Live,
    /// The files built into the binary by [`compiled!`].
    Compiled,
}

impl RulesMode {
    /// The mode `Auto` stands for in an environment; `Live` and `Compiled` stay as they are.
    #[must_use]
    pub fn for_environment(self, environment: &Environment) -> RulesMode {
        match self {
            RulesMode::Auto if *environment == Environment::Local => RulesMode::Live,
            RulesMode::Auto => RulesMode::Compiled,
            other => other,
        }
    }
}

impl FromStr for RulesMode {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text.to_ascii_lowercase().as_str() {
            "auto" => Ok(RulesMode::Auto),
            "live" => Ok(RulesMode::Live),
            "compiled" => Ok(RulesMode::Compiled),
            _ => Err("use auto, live or compiled".to_string()),
        }
    }
}

impl fmt::Display for RulesMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RulesMode::Auto => "auto",
            RulesMode::Live => "live",
            RulesMode::Compiled => "compiled",
        })
    }
}

/// The `rules` config section, read from the environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesConfig {
    /// `RULES_MODE`: `auto` (default), `live` or `compiled`. A value that is none of them stops
    /// the application from starting.
    pub mode: RulesMode,
    /// `RULES_PATH`: the folder live mode reads, relative to `APP_BASE_PATH`. When unset, the
    /// folder `compiled!` names.
    pub path: Option<PathBuf>,
}

impl RulesConfig {
    /// Reads `RULES_MODE` and `RULES_PATH`.
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        RulesConfig { mode: env.get("RULES_MODE").unwrap_or_default(), path: env.get("RULES_PATH") }
    }
}

/// The live rule files: what a handler takes as `Inject<Rules>`. It dereferences to
/// [`Live`], so `rules.resolve_as(..)`, `rules.snapshot()` and `rules.status()` work on it.
#[derive(Clone)]
pub struct Rules {
    live: Live,
    mode: RulesMode,
    folder: Option<PathBuf>,
}

impl Rules {
    /// `Live` or `Compiled`: the mode `RULES_MODE` resolved to.
    #[must_use]
    pub fn mode(&self) -> RulesMode {
        self.mode
    }

    /// The folder the rules are read from in live mode; `None` when they are compiled in.
    #[must_use]
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
}

impl Deref for Rules {
    type Target = Live;

    fn deref(&self) -> &Live {
        &self.live
    }
}

impl fmt::Debug for Rules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rules").field("mode", &self.mode).field("folder", &self.folder).finish_non_exhaustive()
    }
}

/// Adds [`Rules`] to a Laravel Rust application, with the `rules:status` and `rules:test`
/// commands. When the files do not load, the application does not start, and the error lists
/// every problem.
pub struct RulesProvider {
    compiled: Compiled,
    builder: Mutex<Option<Builder>>,
    failure: Mutex<Option<String>>,
}

impl RulesProvider {
    /// The rules, with the files [`compiled!`] built in for compiled mode.
    #[must_use]
    pub fn new(compiled: Compiled) -> Self {
        let builder = ScrustedYaml::builder()
            .marker_names(compiled.markers)
            .computed_names(compiled.computed)
            .strict(compiled.strict)
            .run_tests(true);
        RulesProvider { compiled, builder: Mutex::new(Some(builder)), failure: Mutex::new(None) }
    }

    fn with(self, change: impl FnOnce(Builder) -> Builder) -> Self {
        {
            let mut builder = self.builder.lock().unwrap_or_else(|e| e.into_inner());
            *builder = builder.take().map(change);
        }
        self
    }

    /// The file must still give a `T`: checked at boot and before every reload.
    #[must_use]
    pub fn shape<T: serde::de::DeserializeOwned + 'static>(self, file: &str) -> Self {
        let file = file.to_string();
        self.with(move |b| b.shape::<T>(&file))
    }

    /// Variables to resolve the file with when checking its shape.
    #[must_use]
    pub fn sample(self, file: &str, vars: impl Into<Map>) -> Self {
        let (file, vars) = (file.to_string(), vars.into());
        self.with(move |b| b.sample(&file, vars))
    }

    /// A marker function, such as `job` for `after!job:`. Name it in `compiled!(.., markers = [..])` too.
    #[must_use]
    pub fn marker(self, name: &str, f: impl Fn(&Value) -> Result<MarkerOutput, HostError> + Send + Sync + 'static) -> Self {
        let name = name.to_string();
        self.with(move |b| b.marker(&name, f))
    }

    /// A computed marker. Name it in `compiled!(.., computed = [..])` too.
    #[must_use]
    pub fn computed_marker(self, name: &str, f: impl Fn(&Value) -> Result<MarkerOutput, HostError> + Send + Sync + 'static) -> Self {
        let name = name.to_string();
        self.with(move |b| b.computed_marker(&name, f))
    }

    /// Builds the rules for the mode. Live mode needs the folder on this machine.
    fn load(&self, builder: Builder, mode: RulesMode, base: &Path, path: Option<&Path>) -> Result<Rules, String> {
        let (builder, folder) = match mode {
            RulesMode::Live => {
                let folder = base.join(path.unwrap_or(Path::new(self.compiled.folder)));
                if !folder.is_dir() {
                    return Err(format!("RULES_MODE is live, but there is no folder {} to read the rules from", folder.display()));
                }
                (builder.files(DiskFiles::new(&folder)), Some(folder))
            }
            _ => (builder.files(MemoryFiles::from_pairs(self.compiled.files.iter().copied())), None),
        };
        let where_from = folder.as_ref().map_or_else(|| "compiled into the binary".to_string(), |f| f.display().to_string());
        let live = builder.build().and_then(|library| library.live()).map_err(|e| report(&where_from, e.problems()))?;
        live.on_reload(log_reload);
        Ok(Rules { live, mode, folder })
    }
}

impl ServiceProvider for RulesProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.set(RulesConfig::from_env(env));
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config();
        let settings = config.get::<RulesConfig>().cloned().unwrap_or_else(|| RulesConfig::from_env(&Env::default()));
        let mode = settings.mode.for_environment(&config.app.env);
        let base = config.app.base_path.clone();
        let builder = self.builder.lock().unwrap_or_else(|e| e.into_inner()).take();
        let loaded = match builder {
            Some(builder) => self.load(builder, mode, &base, settings.path.as_deref()),
            None => Err("the rules provider was registered twice".to_string()),
        };
        match loaded {
            Ok(rules) => {
                app.instance(rules);
            }
            Err(message) => *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(message),
        }
        app.commands().add::<RulesStatus>().add::<RulesTest>();
    }

    async fn boot(&self, _app: &Container) -> laravel::Result<()> {
        match self.failure.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(message) => Err(laravel::Error::msg(message.clone())),
            None => Ok(()),
        }
    }
}

/// The problems that kept the files out, one per line.
fn report(where_from: &str, problems: &[Problem]) -> String {
    let mut text = format!("the rule files ({where_from}) do not load:");
    for problem in problems {
        text.push_str(&format!("\n  {problem}"));
    }
    text
}

fn log_reload(event: &ReloadEvent) {
    match event {
        ReloadEvent::Reloaded { generation, files } => {
            tracing::info!(generation, files = files.join(", "), "rules reloaded");
        }
        ReloadEvent::Refused { files, problems } => {
            let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
            tracing::warn!(files = files.join(", "), problems = problems.join("; "), "rules refused, the previous version still serves");
        }
    }
}
