//! `scrusted-yaml`: validate, test, resolve, merge and type scripted-yaml files (SPEC 9). Output
//! and exit codes follow scripted-yaml's command line, so editors and CI read both.

mod skills;

use clap::{Args, Parser, Subcommand};
use scrusted_yaml::files::{Files, Source, join_relative};
use scrusted_yaml::{Problem, ResolveOptions, ScrustedYaml, Severity, Value, placeholder};
use std::io;
use std::path::Path;
use std::process::ExitCode;

/// Validates, tests and resolves scripted-yaml files.
#[derive(Parser)]
#[command(name = "scrusted-yaml", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args, Clone, Default)]
struct Markers {
    /// The marker names the files use (`run!sh:` is the marker "sh"), comma separated.
    #[arg(long, value_delimiter = ',')]
    markers: Vec<String>,
    /// Markers whose value is checked and computed like any value: `{{ }}` in `run!task:`.
    #[arg(long, value_delimiter = ',')]
    computed: Vec<String>,
    /// Every warning is an error.
    #[arg(long)]
    strict: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Prints the problems of each file; the exit code is 1 when there is an error.
    Validate {
        /// The files.
        #[arg(required = true)]
        files: Vec<String>,
        #[command(flatten)]
        markers: Markers,
    },
    /// Runs the $tests of each file and checks its $invariants in every reachable state; the exit
    /// code is 1 when a test fails or a file has an error.
    Test {
        /// The files.
        #[arg(required = true)]
        files: Vec<String>,
        #[command(flatten)]
        markers: Markers,
    },
    /// Prints the file with every formula computed from the variables given.
    Resolve {
        /// The file.
        file: String,
        /// Variables from a YAML or JSON file.
        #[arg(long)]
        vars: Option<String>,
        /// One variable, as text: NAME=value.
        #[arg(long = "var")]
        var: Vec<String>,
        /// Prints JSON instead of YAML.
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        markers: Markers,
    },
    /// Writes $state, $actions and $invariants as TLA+, to stdout, or with --out to a .tla file and
    /// the .cfg file its model checker TLC reads beside it.
    #[command(
        override_usage = "scrusted-yaml export tla <FILE> [--out name.tla] [--var NAME=value]... [--vars file] [--markers sh,mdq] [--computed task]"
    )]
    Export {
        /// The format, `tla`, and the file.
        args: Vec<String>,
        /// The .tla file to write, with its .cfg beside it; stdout when left out.
        #[arg(long)]
        out: Option<String>,
        /// Variables from a YAML or JSON file; their values are written into the module.
        #[arg(long)]
        vars: Option<String>,
        /// One variable, as text: NAME=value.
        #[arg(long = "var")]
        var: Vec<String>,
        #[command(flatten)]
        markers: Markers,
    },
    /// Prints the merged form: a patch with its base applied, as one file.
    Merged {
        /// The file.
        file: String,
        #[command(flatten)]
        markers: Markers,
    },
    /// Prints Rust structs for the file's $schema.
    Types {
        /// The file.
        file: String,
        #[command(flatten)]
        markers: Markers,
    },
    /// Lists the bundled templates; a file builds on one with `$extends: scripted-yaml/<name>`.
    Templates,
    /// Prints the skills for coding agents; `--install` copies them into this project or your home.
    Skill {
        /// Install instead of printing: `local` (this project) or `global` (your home).
        #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "local")]
        install: Option<skills::Scope>,
    },
}

/// Files on the disk, by path, beside the file that names them.
struct PathFiles;

impl Files for PathFiles {
    fn read(&self, path: &str, from: Option<&str>) -> io::Result<Option<Source>> {
        let name = if from.is_some() { join_relative(path, from) } else { path.to_string() };
        match std::fs::read_to_string(&name) {
            Ok(text) => Ok(Some(Source { name, text })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io::Error::new(e.kind(), format!("cannot read \"{path}\": {e}"))),
        }
    }

    fn version(&self, name: &str) -> io::Result<Option<String>> {
        Ok(std::fs::metadata(name).ok().and_then(|m| m.modified().ok()).map(|t| format!("{t:?}")))
    }

    fn key(&self, name: &str) -> String {
        std::fs::canonicalize(name).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| name.to_string())
    }
}

fn library(markers: &Markers) -> ScrustedYaml {
    let mut builder = ScrustedYaml::builder().files(PathFiles).strict(markers.strict);
    for name in &markers.markers {
        let f = placeholder(name);
        builder = builder.marker(name, move |v| f(v));
    }
    for name in &markers.computed {
        let f = placeholder(name);
        builder = builder.computed_marker(name, move |v| f(v));
    }
    builder.build().expect("a library")
}

fn line(problem: &Problem) -> String {
    format!("{:<7}  {problem}", problem.severity.to_string())
}

fn fail(problems: &[Problem]) -> String {
    problems.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn read_vars(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read --vars {path}: {e}"))?;
    if Path::new(path).extension().is_some_and(|e| e == "json") {
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("cannot read --vars {path}: {e}"))?;
        return Ok(scrusted_yaml::feel::json::from_json(&json));
    }
    scrusted_yaml::reader::parse_data(&text, path).map_err(|p| format!("cannot read --vars {path}:\n{}", fail(&p)))
}

/// Why a command did not run to its end.
enum Failure {
    /// The exit code is 1: a file or a value is wrong.
    Failed(String),
    /// The exit code is 2: the command was called wrongly.
    Usage(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure::Failed(message)
    }
}

/// The variables of `--vars`, then each `--var NAME=value` over them. Values of `--var` are text.
fn variables(vars: Option<String>, var: Vec<String>) -> Result<scrusted_yaml::Map, String> {
    let mut values = scrusted_yaml::Map::new();
    if let Some(path) = vars {
        match read_vars(&path)? {
            Value::Map(m) => values.extend(m.iter().map(|(k, v)| (k.clone(), v.clone()))),
            Value::Null => {}
            _ => return Err(format!("--vars {path} must hold a map of variables")),
        }
    }
    for pair in var {
        let Some((name, value)) = pair.split_once('=').filter(|(n, _)| !n.is_empty()) else {
            return Err(format!("--var takes NAME=value, not \"{pair}\""));
        };
        values.insert(name.into(), Value::from(value));
    }
    Ok(values)
}

/// `export tla`: the model as a TLA+ module and the configuration of TLC.
fn export(args: Vec<String>, out: Option<String>, vars: Option<String>, var: Vec<String>, markers: Markers) -> Result<bool, Failure> {
    let file = match args.as_slice() {
        [] => return Err(Failure::Usage("export needs a format: tla".into())),
        [format, ..] if format != "tla" => {
            return Err(Failure::Usage(format!("export does not know the format \"{format}\"; it writes tla")));
        }
        [_, file] => file.clone(),
        _ => return Err(Failure::Usage("export tla takes one file".into())),
    };
    let name = match &out {
        None => None,
        Some(out) => {
            let base = Path::new(out).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match base.strip_suffix(".tla") {
                Some(name) if scrusted_yaml::TlaSpec::is_name(name) => Some(name.to_string()),
                _ => {
                    return Err(Failure::Usage(format!(
                        "--out names a .tla file with letters, digits and _, starting with a letter: TLA+ names the module by its file; not \"{out}\""
                    )));
                }
            }
        }
    };
    let values = variables(vars, var).map_err(Failure::Usage)?;
    let doc = library(&markers).load(&file).map_err(|e| fail(e.problems()))?;
    let model = doc.model(&values, &ResolveOptions::default()).map_err(|e| fail(&e.problems))?;
    let spec = model.tla(name.as_deref()).map_err(|e| fail(&e.problems))?;
    let Some(out) = out else {
        // TLA+ reads nothing after the end of a module, so one output can hold both files.
        println!(
            "{}\nSave the module as {name}.tla, and this as {name}.cfg beside it, for TLC:\n\n{}",
            spec.module,
            spec.config.trim_end(),
            name = spec.name
        );
        return Ok(true);
    };
    let config = format!("{}.cfg", out.strip_suffix(".tla").unwrap_or(&out));
    let write = |path: &str, text: &str| -> Result<(), String> {
        if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("error    {path}  cannot write the file: {e}"))?;
        }
        std::fs::write(path, text).map_err(|e| format!("error    {path}  cannot write the file: {e}"))
    };
    write(&out, &spec.module)?;
    write(&config, &spec.config)?;
    println!("wrote    {out}\nwrote    {config}");
    Ok(true)
}

fn run(cli: Cli) -> Result<bool, Failure> {
    match cli.command {
        Command::Validate { files, markers } => {
            let lib = library(&markers);
            let mut ok = true;
            for file in files {
                let problems = lib.validate(&file);
                ok &= !problems.iter().any(|p| p.severity == Severity::Error);
                if problems.is_empty() {
                    println!("ok       {file}");
                } else {
                    println!("{}", fail(&problems));
                }
            }
            Ok(ok)
        }
        Command::Test { files, markers } => {
            let lib = library(&markers);
            let mut ok = true;
            for file in files {
                match lib.load(&file) {
                    Err(e) => {
                        ok = false;
                        println!("{}", fail(e.problems()));
                    }
                    Ok(doc) => {
                        let results = doc.test(&ResolveOptions::default());
                        if results.is_empty() {
                            println!("no tests {file}");
                        }
                        for result in results {
                            ok &= result.passed();
                            let cases = if result.cases > 1 { format!(" ({} {})", result.cases, result.unit) } else { String::new() };
                            println!("{}     {file}  {}{cases}", if result.passed() { "pass" } else { "FAIL" }, result.about);
                            for failure in &result.failures {
                                println!("           {failure}");
                            }
                        }
                    }
                }
            }
            Ok(ok)
        }
        Command::Export { args, out, vars, var, markers } => export(args, out, vars, var, markers),
        Command::Resolve { file, vars, var, json, markers } => {
            let values = variables(vars, var)?;
            let doc = library(&markers).load(&file).map_err(|e| fail(e.problems()))?;
            let value = doc.resolve(&values, &ResolveOptions::default()).map_err(|e| fail(&e.problems))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
            } else {
                print!("{}", scrusted_yaml::yaml_out::to_yaml(&value));
            }
            Ok(true)
        }
        Command::Merged { file, markers } => {
            let doc = library(&markers).load(&file).map_err(|e| fail(e.problems()))?;
            print!("{}", doc.merged_text());
            Ok(true)
        }
        Command::Types { file, markers } => {
            let doc = library(&markers).load(&file).map_err(|e| fail(e.problems()))?;
            match scrusted_yaml::types::rust_types(&doc) {
                Some(code) => {
                    print!("{code}");
                    Ok(true)
                }
                None => Err(Failure::Failed(format!("{file} has no $schema and no $dsl with one"))),
            }
        }
        Command::Skill { install } => {
            let skills = skills::Skills::default();
            match install {
                None => print!("{}", skills.render()),
                Some(scope) => {
                    let root = skills::Skills::root(scope).map_err(|e| format!("cannot install the skills: {e}"))?;
                    for folder in skills.install(&root).map_err(|e| format!("cannot install the skills: {e}"))? {
                        println!("installed {}", folder.display());
                    }
                }
            }
            Ok(true)
        }
        Command::Templates => {
            for (name, _) in scrusted_yaml::Templates::ALL {
                println!("{:<30}  {}", format!("{}{name}", scrusted_yaml::Templates::PREFIX), scrusted_yaml::Templates::about(name));
            }
            Ok(true)
        }
    }
}

fn main() -> ExitCode {
    // Every run says what is running, on stderr, so the output stays clean for a pipe.
    eprintln!("scrusted-yaml {}", env!("CARGO_PKG_VERSION"));
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let code = if e.use_stderr() { 2 } else { 0 };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };
    match run(cli) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Failure::Failed(message)) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
        Err(Failure::Usage(message)) => {
            eprintln!(
                "error: {message}\n\nUsage: scrusted-yaml export tla <FILE> [--out name.tla] [--var NAME=value]... [--vars file] [--markers sh,mdq] [--computed task]\n\nFor more information, try '--help'."
            );
            ExitCode::from(2)
        }
    }
}
