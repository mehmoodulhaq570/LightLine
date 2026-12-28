//! What the live tests share.

use lightline::extensions::zed_registry::{self, ResolvedExtension};
use std::time::Duration;

/// Extension `id` as the registry has it now. Asks a few times: GitHub is
/// unavailable for a moment now and then.
pub fn resolve(id: &str) -> ResolvedExtension {
    (0..4)
        .find_map(|attempt| {
            std::thread::sleep(Duration::from_secs(attempt * 5));
            zed_registry::resolve(id)
                .inspect_err(|error| eprintln!("the registry: {error}"))
                .ok()
        })
        .unwrap_or_else(|| panic!("{id} is in the registry"))
}
