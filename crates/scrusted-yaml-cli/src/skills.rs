//! The agent skills that come with the command line, built into the binary from `skills/`.

use include_dir::{Dir, include_dir};
use std::io;
use std::path::{Path, PathBuf};

static SKILLS: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/skills");

/// Where coding agents look for skills: Claude Code, then Codex and OpenCode.
const AGENT_DIRS: [&str; 2] = [".claude/skills", ".agents/skills"];

/// Where `--install` writes: this project, or the home directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Scope {
    /// `.claude/skills` and `.agents/skills` of the current directory.
    Local,
    /// The same folders in the home directory.
    Global,
}

/// The skills built into the binary.
pub struct Skills {
    dir: &'static Dir<'static>,
}

impl Default for Skills {
    fn default() -> Self {
        Skills { dir: &SKILLS }
    }
}

impl Skills {
    /// The skill names, sorted.
    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<&str> = self.dir.dirs().filter_map(|d| d.path().file_name()?.to_str()).collect();
        names.sort_unstable();
        names
    }

    /// The text of every skill, one after another.
    pub fn render(&self) -> String {
        self.names()
            .iter()
            .filter_map(|name| self.dir.get_file(format!("{name}/SKILL.md"))?.contents_utf8())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The folder a scope installs under.
    pub fn root(scope: Scope) -> io::Result<PathBuf> {
        match scope {
            Scope::Local => std::env::current_dir(),
            Scope::Global => std::env::home_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory")),
        }
    }

    /// Copies each skill, with its examples, into every agent folder under `root`. Returns the
    /// folders written.
    pub fn install(&self, root: &Path) -> io::Result<Vec<PathBuf>> {
        let mut written = Vec::new();
        for agents in AGENT_DIRS {
            for name in self.names() {
                let skill = self.dir.get_dir(name).expect("a listed skill");
                let target = root.join(agents).join(name);
                write_dir(skill, &root.join(agents))?;
                written.push(target);
            }
        }
        Ok(written)
    }
}

/// Writes `dir` and everything in it under `base`, at the same relative paths.
fn write_dir(dir: &Dir<'_>, base: &Path) -> io::Result<()> {
    std::fs::create_dir_all(base.join(dir.path()))?;
    for file in dir.files() {
        std::fs::write(base.join(file.path()), file.contents())?;
    }
    for sub in dir.dirs() {
        write_dir(sub, base)?;
    }
    Ok(())
}
