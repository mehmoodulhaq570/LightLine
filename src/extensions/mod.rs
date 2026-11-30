//! Consumes extensions from the Zed extension ecosystem
//! (<https://github.com/zed-industries/extensions>) through adapters into
//! LightLine's own internal types, instead of LightLine maintaining its own
//! marketplace/catalog. See `docs/extension_implementation_plan.md`.

pub mod editing;
pub mod installer;
pub mod language;
pub mod language_servers;
pub mod lightline_list;
pub mod server_recipes;
pub mod snippets;
pub mod tool_download;
pub mod tools;
pub mod zed_manifest;
pub mod zed_registry;
