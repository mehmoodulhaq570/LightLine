//! Live: the Elixir extension's `outline.scm` and `indents.scm`, answered by
//! the syntax worker from a real grammar. Needs the network, `git` and a C
//! compiler, so it is ignored by default:
//!
//! ```text
//! set LIGHTLINE_LIVE_APPDATA=C:\some\scratch\folder
//! cargo test --test outline_indents_live -- --ignored
//! ```

use lightline::document::{Document, Pos};
use lightline::extensions::{installer, language, zed_registry};
use lightline::syntax::Syntax;
use lightline::tree_queries::TreeIndent;
use std::path::Path;

const ORDERS: &str = "\
defmodule Shop.Orders do
  alias Shop.Repo

  def list(user) do
    Repo.all(user.orders)
  end

  def place(user, items) do
    Repo.insert(user,
                items)
  end

  defp total(items), do: Enum.sum(items)
end
";

// Asks until the worker has parsed the file (the first answer also compiles
// the query, which a debug build can take longer for than the app waits).
fn eventually<T>(mut ask: impl FnMut() -> Option<T>) -> Option<T> {
    for _ in 0..200 {
        if let Some(found) = ask() {
            return Some(found);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    None
}

// The caret just after the first `needle` on line `line`.
fn after(line: usize, needle: &str) -> Pos {
    let text = ORDERS.lines().nth(line).unwrap();
    Pos {
        line,
        byte: text.find(needle).unwrap() + needle.len(),
    }
}

#[test]
#[ignore = "downloads the Elixir extension and builds its grammar; set LIGHTLINE_LIVE_APPDATA"]
fn the_elixir_extension_lists_symbols_and_indents_from_its_tree() {
    let Some(appdata) = std::env::var_os("LIGHTLINE_LIVE_APPDATA") else {
        panic!("set LIGHTLINE_LIVE_APPDATA to a scratch folder to install into");
    };
    // SAFETY: this test binary runs this one test, before any other thread
    // reads the environment.
    unsafe {
        std::env::set_var("APPDATA", &appdata);
        // Where LightLine keeps its files on Linux.
        std::env::set_var("XDG_CONFIG_HOME", &appdata);
    }
    let resolved = zed_registry::resolve("elixir").expect("elixir is in the registry");
    installer::install("elixir", &resolved.git_url, &resolved.commit, None).expect("installs");
    language::reload();
    let elixir = language::for_path(Path::new("lib/orders.ex")).expect("Elixir is installed");
    assert!(elixir.has_outline());

    let mut document = Document::new();
    document.replace(Pos::default(), Pos::default(), ORDERS);
    let mut syntax = Syntax::new_extension(elixir);
    let mut ready = || {
        let last = document.line_count() - 1;
        syntax.advance_to(&document, last, 4096).then_some(())
    };
    eventually(&mut ready).expect("the file is parsed");

    let outline = eventually(|| syntax.outline()).expect("an outline");
    let shown: Vec<(&str, &str)> = outline
        .iter()
        .map(|item| (item.text.as_str(), item.container.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("defmodule Shop.Orders", ""),
            ("def list(user)", "Shop.Orders"),
            ("def place(user, items)", "Shop.Orders"),
            ("defp total(items)", "Shop.Orders"),
        ]
    );
    assert_eq!((outline[1].line, outline[1].byte), (3, 6));

    let indent = |caret: Pos| eventually(|| syntax.tree_indent(caret));
    // Enter after `Repo.insert(user,`: one level in, still inside the call.
    assert_eq!(indent(after(8, "user,")), Some(TreeIndent::Deeper(8)));
    // Enter after the lined-up `items)`: back to the call's line.
    assert_eq!(indent(after(9, "items)")), Some(TreeIndent::Like(8)));
    // Enter after `do`: the block opens on this line.
    assert_eq!(indent(after(3, "do")), Some(TreeIndent::Deeper(3)));
    // An ordinary statement: the tree has nothing to add.
    assert_eq!(
        syntax.tree_indent(after(1, "Repo")),
        None,
        "alias line: usual rules"
    );
}
