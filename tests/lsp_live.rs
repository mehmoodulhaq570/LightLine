//! Run explicitly with `cargo test --offline --test lsp_live -- --ignored`.

use lightline::lsp::{Client, Command, Event, Language, Position, Range, file_uri, same_file_uri};
use std::fs;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Deletes a test's folder under target/ when the test ends, pass or fail.
/// A language server still running in it can keep files open; then the
/// folder stays, as before.
struct Cleanup(std::path::PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "requires a local rust-analyzer binary"]
fn rust_analyzer_publishes_diagnostics_and_hover() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("lsp-live-{}", std::process::id()));
    let _cleanup = Cleanup(root.clone());
    let source = root.join("src").join("main.rs");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"lsp-live\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let source_text =
        "fn main() {\n    let answer: i32 = \"wrong\";\n    println!(\"{answer}\");\n}\n";
    fs::write(&source, source_text).unwrap();
    let root = fs::canonicalize(root).unwrap();
    let uri = file_uri(&fs::canonicalize(source).unwrap());
    let (sender, receiver) = mpsc::channel();
    let client = Client::start(Language::Rust, root.clone(), None, sender, Arc::new(|| {}));
    assert!(client.send(Command::Open {
        uri: uri.clone(),
        text: source_text.into(),
        version: 1
    }));
    let deadline = Instant::now() + Duration::from_secs(50);
    let mut ready = false;
    let mut diagnosed = false;
    let mut hovered = false;
    let mut hover_requested = false;
    let mut changed = false;
    let mut cleared = false;
    while Instant::now() < deadline && !(ready && diagnosed && hovered && cleared) {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(Event::Ready {
                language: Language::Rust,
                ..
            }) => {
                println!("rust-analyzer ready");
                ready = true;
            }
            Ok(Event::Diagnostics {
                language: Language::Rust,
                uri: actual,
                version,
                items,
            }) => {
                println!(
                    "diagnostics for {actual} version {version:?}: {:?}",
                    items.iter().map(|item| &item.message).collect::<Vec<_>>()
                );
                if !same_file_uri(&actual, &uri) {
                    continue;
                }
                if changed
                    && version == Some(2)
                    && items
                        .iter()
                        .all(|item| !item.message.contains("mismatched types"))
                {
                    cleared = true;
                }
                if items
                    .iter()
                    .any(|item| item.message.contains("mismatched types"))
                {
                    diagnosed = true;
                    if !hover_requested {
                        client.send(Command::Hover {
                            id: 1000,
                            uri: uri.clone(),
                            version: 1,
                            position: Position {
                                line: 1,
                                character: 8,
                            },
                        });
                        hover_requested = true;
                    }
                }
            }
            Ok(Event::Hover {
                id: 1000,
                text: Some(text),
                ..
            }) => {
                println!("hover: {text}");
                hovered = text.contains("answer") || text.contains("i32");
                if hovered && !changed {
                    let source_line = "    let answer: i32 = \"wrong\";";
                    let start = source_line.find("\"wrong\"").unwrap() as u32;
                    assert!(client.send(Command::Change {
                        uri: uri.clone(),
                        version: 2,
                        range: Range {
                            start: Position {
                                line: 1,
                                character: start,
                            },
                            end: Position {
                                line: 1,
                                character: start + 7,
                            },
                        },
                        text: "7".into(),
                    }));
                    println!("sent incremental edit");
                    client.send(Command::Hover {
                        id: 1001,
                        uri: uri.clone(),
                        version: 2,
                        position: Position {
                            line: 1,
                            character: 8,
                        },
                    });
                    fs::write(
                        root.join("src").join("main.rs"),
                        source_text.replace("\"wrong\"", "7"),
                    )
                    .unwrap();
                    client.send(Command::Save { uri: uri.clone() });
                    changed = true;
                }
            }
            Ok(Event::Hover { id: 1001, text, .. }) => println!("hover after edit: {text:?}"),
            Ok(Event::Hover {
                id: 1000,
                text: None,
                ..
            }) => println!("hover was empty"),
            Ok(Event::Stopped { message, .. }) => panic!("rust-analyzer stopped: {message}"),
            _ => {}
        }
    }
    assert!(ready, "rust-analyzer did not initialize");
    assert!(diagnosed, "expected a type diagnostic");
    assert!(hovered, "expected hover information for answer");
    assert!(cleared, "expected diagnostics for the incremental edit");
}

#[test]
#[ignore = "requires pyright-langserver on PATH"]
fn pyright_publishes_diagnostics_and_hover() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("lsp-python-live-{}", std::process::id()));
    let _cleanup = Cleanup(root.clone());
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("pyproject.toml"),
        "[tool.pyright]\ntypeCheckingMode = \"basic\"\n",
    )
    .unwrap();
    let source = root.join("main.py");
    let source_text = "value: int = \"wrong\"\nprint(value)\n";
    fs::write(&source, source_text).unwrap();
    let root = fs::canonicalize(root).unwrap();
    let uri = file_uri(&fs::canonicalize(source).unwrap());
    let (sender, receiver) = mpsc::channel();
    let client = Client::start(
        Language::Python,
        root.clone(),
        None,
        sender,
        Arc::new(|| {}),
    );
    assert!(client.send(Command::Open {
        uri: uri.clone(),
        text: source_text.into(),
        version: 1,
    }));
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut ready = false;
    let mut diagnosed = false;
    let mut hovered = false;
    let mut requested = false;
    let mut changed = false;
    let mut cleared = false;
    while Instant::now() < deadline && !(ready && diagnosed && hovered && cleared) {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(Event::Ready {
                language: Language::Python,
                ..
            }) => ready = true,
            Ok(Event::Diagnostics {
                language: Language::Python,
                uri: actual,
                items,
                ..
            }) if same_file_uri(&actual, &uri) => {
                println!(
                    "Pyright diagnostics: {:?}",
                    items.iter().map(|item| &item.message).collect::<Vec<_>>()
                );
                if changed && items.is_empty() {
                    cleared = true;
                }
                if items.iter().any(|item| item.message.contains("int")) {
                    diagnosed = true;
                    if !requested {
                        assert!(client.send(Command::Hover {
                            id: 2000,
                            uri: uri.clone(),
                            version: 1,
                            position: Position {
                                line: 0,
                                character: 1,
                            },
                        }));
                        requested = true;
                    }
                }
            }
            Ok(Event::Hover {
                id: 2000,
                text: Some(text),
                ..
            }) => {
                println!("Pyright hover: {text}");
                hovered = text.contains("int") || text.contains("value");
                if hovered && !changed {
                    assert!(client.send(Command::Change {
                        uri: uri.clone(),
                        version: 2,
                        range: Range {
                            start: Position {
                                line: 0,
                                character: 13,
                            },
                            end: Position {
                                line: 0,
                                character: 20,
                            },
                        },
                        text: "7".into(),
                    }));
                    fs::write(root.join("main.py"), source_text.replace("\"wrong\"", "7")).unwrap();
                    assert!(client.send(Command::Save { uri: uri.clone() }));
                    changed = true;
                }
            }
            Ok(Event::Stopped {
                language: Language::Python,
                message,
                ..
            }) => panic!("Pyright stopped: {message}"),
            _ => {}
        }
    }
    assert!(ready, "Pyright did not initialize");
    assert!(diagnosed, "expected a Python type diagnostic");
    assert!(hovered, "expected Python hover information");
    assert!(
        cleared,
        "expected the Python diagnostic to clear after the edit"
    );
}
