//! The example plugins. `sx plugin init <language>` writes one of them to the current directory.
//!
//! The files are in `examples/plugins/` and are part of the program, so the guide and the tests use
//! the same code that a user gets.

use std::path::{Path, PathBuf};

/// A language that has an example.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Example {
    pub language: &'static str,
    pub file: &'static str,
    /// The program that runs the file, as it is on the usual machine.
    pub runner: &'static str,
    pub text: &'static str,
}

pub const EXAMPLES: [Example; 3] = [
    Example { language: "bash", file: "example-plugin.sh", runner: "bash", text: include_str!("../../../examples/plugins/example-plugin.sh") },
    Example {
        language: "python",
        file: "example-plugin.py",
        runner: if cfg!(windows) { "python" } else { "python3" },
        text: include_str!("../../../examples/plugins/example-plugin.py"),
    },
    Example { language: "node", file: "example-plugin.js", runner: "node", text: include_str!("../../../examples/plugins/example-plugin.js") },
];

pub fn languages() -> Vec<&'static str> {
    EXAMPLES.iter().map(|e| e.language).collect()
}

pub fn find(language: &str) -> Result<&'static Example, String> {
    EXAMPLES.iter().find(|e| e.language == language).ok_or_else(|| format!("no example for {language}: choose {}", languages().join(", ")))
}

/// Writes the example into `dir`. An existing file is never replaced.
pub fn init(language: &str, dir: &Path) -> Result<PathBuf, String> {
    let example = find(language)?;
    let path = dir.join(example.file);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists { format!("{} exists, remove it or go to another directory", path.display()) } else { format!("cannot write {}: {e}", path.display()) }
    })?;
    std::io::Write::write_all(&mut file, example.text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(path)
}

#[cfg(test)]
mod tests;
