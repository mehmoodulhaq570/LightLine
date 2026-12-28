//! Linux and macOS: debuggers LightLine can download when the PC has none,
//! each a file whose SHA-256 is pinned here.

use crate::extensions::tool_download::Pinned;

/// CodeLLDB, for Rust: its own LLDB, with views of Rust's types.
pub fn codelldb() -> Option<Pinned> {
    let (url, sha256) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => (
            "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-linux-x64.vsix",
            "1cd7f386598022b51a5b93b9ffa23e812b23f519cfe1833384ec4bef4bfd1be1",
        ),
        ("linux", "aarch64") => (
            "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-linux-arm64.vsix",
            "0887f67d440554617894266f80706b700907c36b95e6e49d23b95a0e05318101",
        ),
        ("macos", "x86_64") => (
            "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-darwin-x64.vsix",
            "e25cc716b94c62c07fec268ff2785d2b797245b160502baef8b9c970a0c4d8e8",
        ),
        ("macos", "aarch64") => (
            "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-darwin-arm64.vsix",
            "2f114a990e1b368dd1dbd33c80c0e719767af2d228391ec0df0571c957f9ac91",
        ),
        _ => return None,
    };
    Some(Pinned {
        url,
        sha256,
        folder: "codelldb-1.12.3",
        program: "extension/adapter/codelldb",
    })
}

/// debugpy, without its parts built for one Python version: this one runs on
/// Python 3.8 and later (macOS' own is 3.9). `pip` isn't used, because most
/// systems' Python refuses it (PEP 668) or doesn't have it.
pub fn debugpy() -> Pinned {
    Pinned {
        url: "https://files.pythonhosted.org/packages/95/51/67e7cf11a53e40694f720457d5b3a1cdaaa3d5a9a633e482f225456b93ff/debugpy-1.8.21-py2.py3-none-any.whl",
        sha256: "b1e37d333663c8851516a47364ef473da127f9caebe4417e6df6f5825a7e9a92",
        folder: "debugpy-1.8.21",
        program: "debugpy/adapter/__main__.py",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debuggers_are_pinned_for_this_pc() {
        for pinned in codelldb().into_iter().chain([debugpy()]) {
            assert!(pinned.url.starts_with("https://"));
            assert_eq!(pinned.sha256.len(), 64);
        }
        assert!(codelldb().is_some());
    }

    #[test]
    #[ignore = "downloads both; run explicitly with --ignored"]
    fn the_downloaded_debuggers_start() {
        for pinned in codelldb().into_iter().chain([debugpy()]) {
            let program = pinned.download().unwrap();
            assert_eq!(pinned.installed().as_deref(), Some(program.as_path()));
            // Both say how they are used and end.
            let mut command = if program.extension().is_some() {
                let python = crate::workflow::resolve_command("python3").unwrap();
                let mut command = std::process::Command::new(python);
                command.arg(program.parent().unwrap());
                command
            } else {
                std::process::Command::new(&program)
            };
            let said = crate::jobs::output(command.arg("--help")).unwrap();
            assert!(said.status.success(), "{said:?}");
        }
    }
}
