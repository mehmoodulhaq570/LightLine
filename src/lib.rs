pub mod ai;
pub mod ai_tools;
pub mod canvas;
pub mod chat_store;
pub mod claude_code;
#[cfg(windows)]
pub mod clipboard;
pub mod color_theme;
pub mod credentials;
pub mod debug;
pub mod document;
pub mod editorconfig;
pub mod extensions;
pub mod formatter;
pub mod geometry;
pub mod gitignore;
pub mod icon_theme;
pub mod image_cache;
pub mod jobs;
pub mod keybindings;
pub mod local_history;
// Pyright's own copy is set up on Windows only, until Step 4.3 of
// docs/port/PLAN.md.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod lsp;
pub mod markdown;
pub mod markdown_syntax;
pub mod run_config;
pub mod runner;
pub mod settings;
pub mod sha256;
#[cfg(not(windows))]
pub mod skia_canvas;
pub mod syntax;
// Sessions run on Windows only, until Step 4.1 of docs/port/PLAN.md.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod terminal;
pub mod text_search;
pub mod tree_queries;
pub mod updates;
pub mod watcher;
pub mod workflow;
