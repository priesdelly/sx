//! The example plugins. The tests run them, so the guide and the tests use the same code that a user copies.
//!
//! Each example is a small project in `examples/plugins/<language>/<transport>/`. The files are part of the
//! program, so the guide and the tests use the same code that a user gets.

use std::path::{Path, PathBuf};

/// A language that has an example.
#[derive(Debug, Clone, Copy)]
pub struct Example {
    pub language: &'static str,
    /// `stdio` for a command, `websocket` for a server at a URL.
    pub transport: &'static str,
    /// The files of the project: a path inside the folder, and the text.
    pub files: &'static [(&'static str, &'static str)],
    /// The command that starts the plugin, given the folder of the project. For a plugin that is a
    /// server, it starts the server.
    pub command: fn(&Path) -> Vec<String>,
    /// The address of the server, when the plugin is a WebSocket server. The user starts the server
    /// and adds the plugin with this address.
    pub url: Option<&'static str>,
}

fn node_command(folder: &Path) -> Vec<String> {
    vec!["node".into(), folder.join("src").join("index.ts").display().to_string()]
}

fn node_server(folder: &Path) -> Vec<String> {
    vec!["node".into(), folder.join("src").join("index.ts").display().to_string()]
}

fn python_server(folder: &Path) -> Vec<String> {
    ["uv", "run", "--directory"].iter().map(|s| s.to_string()).chain([folder.display().to_string(), "main.py".to_string()]).collect()
}

fn python_command(folder: &Path) -> Vec<String> {
    ["uv", "run", "--directory"].iter().map(|s| s.to_string()).chain([folder.display().to_string(), "main.py".to_string()]).collect()
}

pub const EXAMPLES: [Example; 4] = [
    Example {
        language: "python",
        transport: "stdio",
        files: &[
            ("pyproject.toml", include_str!("../../../examples/plugins/python/stdio/pyproject.toml")),
            ("uv.lock", include_str!("../../../examples/plugins/python/stdio/uv.lock")),
            ("main.py", include_str!("../../../examples/plugins/python/stdio/main.py")),
            ("sx_plugin.py", include_str!("../../../examples/plugins/python/stdio/sx_plugin.py")),
            (".gitignore", include_str!("../../../examples/plugins/python/stdio/.gitignore")),
            ("README.md", include_str!("../../../examples/plugins/python/stdio/README.md")),
        ],
        command: python_command,
        url: None,
    },
    Example {
        language: "node",
        transport: "stdio",
        files: &[
            ("package.json", include_str!("../../../examples/plugins/node/stdio/package.json")),
            ("tsconfig.json", include_str!("../../../examples/plugins/node/stdio/tsconfig.json")),
            ("src/index.ts", include_str!("../../../examples/plugins/node/stdio/src/index.ts")),
            (".gitignore", include_str!("../../../examples/plugins/node/stdio/.gitignore")),
            ("README.md", include_str!("../../../examples/plugins/node/stdio/README.md")),
        ],
        command: node_command,
        url: None,
    },
    Example {
        language: "python",
        transport: "websocket",
        files: &[
            ("pyproject.toml", include_str!("../../../examples/plugins/python/websocket/pyproject.toml")),
            ("uv.lock", include_str!("../../../examples/plugins/python/websocket/uv.lock")),
            ("main.py", include_str!("../../../examples/plugins/python/websocket/main.py")),
            ("sx_plugin.py", include_str!("../../../examples/plugins/python/websocket/sx_plugin.py")),
            (".gitignore", include_str!("../../../examples/plugins/python/websocket/.gitignore")),
            ("README.md", include_str!("../../../examples/plugins/python/websocket/README.md")),
        ],
        command: python_server,
        url: Some("ws://127.0.0.1:8765"),
    },
    Example {
        language: "node",
        transport: "websocket",
        files: &[
            ("package.json", include_str!("../../../examples/plugins/node/websocket/package.json")),
            ("tsconfig.json", include_str!("../../../examples/plugins/node/websocket/tsconfig.json")),
            ("src/index.ts", include_str!("../../../examples/plugins/node/websocket/src/index.ts")),
            (".gitignore", include_str!("../../../examples/plugins/node/websocket/.gitignore")),
            ("README.md", include_str!("../../../examples/plugins/node/websocket/README.md")),
        ],
        command: node_server,
        url: Some("ws://127.0.0.1:8765"),
    },
];

/// The languages that have an example, each once.
pub fn languages() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = Vec::new();
    for e in &EXAMPLES {
        if !all.contains(&e.language) {
            all.push(e.language);
        }
    }
    all
}

/// The transports of the examples, each once.
pub fn transports() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = EXAMPLES.iter().map(|e| e.transport).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The example for a language and a transport. Without a transport it is `stdio`.
pub fn find(language: &str, transport: Option<&str>) -> Result<&'static Example, String> {
    let transport = transport.unwrap_or("stdio");
    EXAMPLES.iter().find(|e| e.language == language && e.transport == transport).ok_or_else(|| {
        if languages().contains(&language) {
            format!("no {transport} example for {language}: choose {}", transports().join(", "))
        } else {
            format!("no example for {language}: choose {}", languages().join(", "))
        }
    })
}

impl Example {
    /// The folder of the example in the repository.
    pub fn dir(&self) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("plugins").join(self.language).join(self.transport)
    }
}

mod tests;
