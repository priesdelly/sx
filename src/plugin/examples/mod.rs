//! The example plugins. `sx plugin init <language>` writes one of them to the current directory.
//!
//! Each example is a small project in `examples/plugins/<language>/`. The files are part of the
//! program, so the guide and the tests use the same code that a user gets.

use std::path::{Path, PathBuf};

/// A language that has an example.
#[derive(Debug, Clone, Copy)]
pub struct Example {
    pub language: &'static str,
    /// The folder that `init` creates.
    pub folder: &'static str,
    /// The files of the project: a path inside the folder, and the text.
    pub files: &'static [(&'static str, &'static str)],
    /// The command that starts the plugin, given the folder of the project.
    pub command: fn(&Path) -> Vec<String>,
}

fn node_command(folder: &Path) -> Vec<String> {
    vec!["node".into(), folder.join("src").join("index.ts").display().to_string()]
}

fn python_command(folder: &Path) -> Vec<String> {
    ["uv", "run", "--directory"].iter().map(|s| s.to_string()).chain([folder.display().to_string(), "main.py".to_string()]).collect()
}

pub const EXAMPLES: [Example; 2] = [
    Example {
        language: "python",
        folder: "example-plugin-python",
        files: &[
            ("pyproject.toml", include_str!("../../../examples/plugins/python/pyproject.toml")),
            ("uv.lock", include_str!("../../../examples/plugins/python/uv.lock")),
            ("main.py", include_str!("../../../examples/plugins/python/main.py")),
            (".gitignore", include_str!("../../../examples/plugins/python/.gitignore")),
        ],
        command: python_command,
    },
    Example {
        language: "node",
        folder: "example-plugin-node",
        files: &[
            ("package.json", include_str!("../../../examples/plugins/node/package.json")),
            ("tsconfig.json", include_str!("../../../examples/plugins/node/tsconfig.json")),
            ("src/index.ts", include_str!("../../../examples/plugins/node/src/index.ts")),
            (".gitignore", include_str!("../../../examples/plugins/node/.gitignore")),
        ],
        command: node_command,
    },
];

pub fn languages() -> Vec<&'static str> {
    EXAMPLES.iter().map(|e| e.language).collect()
}

pub fn find(language: &str) -> Result<&'static Example, String> {
    EXAMPLES.iter().find(|e| e.language == language).ok_or_else(|| format!("no example for {language}: choose {}", languages().join(", ")))
}

/// Writes the project of the example into a new folder in `dir`. A file that exists is never replaced.
/// It returns the folder.
pub fn init(language: &str, dir: &Path) -> Result<PathBuf, String> {
    let example = find(language)?;
    let folder = dir.join(example.folder);
    if let Some((name, _)) = example.files.iter().find(|(name, _)| folder.join(name).exists()) {
        return Err(format!("{} exists, remove it or go to another directory", folder.join(name).display()));
    }
    for (name, text) in example.files {
        let path = folder.join(name);
        let write = || -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
            std::io::Write::write_all(&mut file, text.as_bytes())
        };
        write().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(folder)
}

#[cfg(test)]
mod tests;
