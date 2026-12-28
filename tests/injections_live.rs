//! Live: the HTML extension's `injections.scm` marks a `<script>` as
//! JavaScript, which LightLine colors with its own JavaScript grammar.
//! Needs the network, `git` and a C compiler, so it is ignored by default:
//!
//! ```text
//! set LIGHTLINE_LIVE_APPDATA=C:\some\scratch\folder
//! cargo test --test injections_live -- --ignored
//! ```

use lightline::document::{Document, Pos};
use lightline::extensions::{installer, language, zed_registry};
use lightline::syntax::{Color, Syntax};
use std::path::Path;

const PAGE: &str = "\
<button id=\"go\">Run</button>
<script>
  const go = document.getElementById(\"go\");
  go.onclick = () => run(42);
</script>
<p>const not = code;</p>
";

// The colors drawn over the first `needle` on `line`.
fn colors_at(syntax: &Syntax, document: &Document, line: usize, needle: &str) -> Vec<Color> {
    let at = PAGE.lines().nth(line).unwrap().find(needle).unwrap();
    syntax
        .spans(document, line)
        .into_iter()
        .filter(|span| span.start <= at && at < span.end)
        .map(|span| span.color)
        .collect()
}

#[test]
#[ignore = "downloads the HTML extension and builds its grammar; set LIGHTLINE_LIVE_APPDATA"]
fn the_html_extension_colors_its_script_as_javascript() {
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
    let resolved = zed_registry::resolve("html").expect("html is in the registry");
    installer::install(
        "html",
        &resolved.git_url,
        &resolved.commit,
        resolved.path.as_deref(),
    )
    .expect("installs");
    language::reload();
    let html = language::for_path(Path::new("index.html")).expect("HTML is installed");

    let mut document = Document::new();
    document.replace(Pos::default(), Pos::default(), PAGE);
    let mut syntax = Syntax::new_extension(html);
    let last = document.line_count() - 1;
    let mut parsed = false;
    for _ in 0..400 {
        if syntax.advance_to(&document, last, 4096) {
            parsed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(parsed, "the file is parsed");

    // Inside <script>: JavaScript's keyword, string and number.
    assert_eq!(colors_at(&syntax, &document, 2, "const"), [Color::Keyword]);
    assert_eq!(colors_at(&syntax, &document, 2, "\"go\""), [Color::String]);
    assert_eq!(colors_at(&syntax, &document, 3, "42"), [Color::Number]);
    // The same words in a paragraph are text, not code.
    assert!(colors_at(&syntax, &document, 5, "const").is_empty());
}
