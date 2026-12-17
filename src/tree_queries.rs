//! Answers from a language extension's `outline.scm` and `indents.scm`,
//! worked out on the syntax worker from the tree it already keeps.
//!
//! The query files use Zed's capture names:
//! - `outline.scm`: `@item` is a symbol's whole node; `@name` and
//!   `@context` are the words shown for it (`def`, `list`); `@context.extra`
//!   adds more, such as the parameters.
//! - `indents.scm`: lines inside an `@indent` node sit one level deeper than
//!   the line it starts on; `@end` is its closing token, which sits back at
//!   the start's level.

use tree_sitter::{Node, Point, Query, QueryCursor, StreamingIterator, Tree};

/// One symbol of a file's outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    /// What the outline shows: `def list(user)`, `defmodule Shop.Orders`.
    pub text: String,
    /// Only its `@name` parts: `list`, `Shop.Orders`.
    pub name: String,
    /// The `name` of the item it's inside; empty at the top.
    pub container: String,
    /// Where its name starts.
    pub line: usize,
    pub byte: usize,
}

/// Where a new line's indentation comes from, by the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeIndent {
    /// The caret's line opens a block: that line's indentation, one level deeper.
    Deeper(usize),
    /// The caret's line closes a block that started on this row: that row's
    /// indentation.
    Like(usize),
}

/// The file's outline, in file order. Nested items name the item they're in.
pub fn outline(query: &Query, tree: &Tree, source: &str) -> Vec<OutlineItem> {
    let names = query.capture_names();
    let index = |wanted: &str| names.iter().position(|name| *name == wanted);
    let Some(item_index) = index("item") else {
        return Vec::new();
    };
    // (start, end, node id, item), unsorted.
    let mut found: Vec<(usize, usize, usize, OutlineItem)> = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), source.as_bytes());
    while let Some(matched) = matches.next() {
        let Some(item) = matched
            .captures()
            .iter()
            .find(|capture| capture.index as usize == item_index)
            .map(|capture| capture.node)
        else {
            continue;
        };
        // Several patterns can match one node: the first one counts.
        if found.iter().any(|(.., id, _)| *id == item.id()) {
            continue;
        }
        let mut shown: Vec<Node> = Vec::new();
        let mut named: Vec<Node> = Vec::new();
        for capture in matched.captures() {
            match names[capture.index as usize] {
                "name" => {
                    shown.push(capture.node);
                    named.push(capture.node);
                }
                "context" | "context.extra" => shown.push(capture.node),
                _ => {}
            }
        }
        let Some(first_name) = named.iter().min_by_key(|node| node.start_byte()) else {
            continue;
        };
        let at = first_name.start_position();
        found.push((
            item.start_byte(),
            item.end_byte(),
            item.id(),
            OutlineItem {
                text: joined(&mut shown, source),
                name: joined(&mut named, source),
                container: String::new(),
                line: at.row,
                byte: at.column,
            },
        ));
    }
    // Outer items before the items inside them.
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut items = Vec::with_capacity(found.len());
    for (start, end, _, mut item) in found {
        while open.last().is_some_and(|(open_end, _)| *open_end <= start) {
            open.pop();
        }
        if let Some((_, container)) = open.last() {
            item.container = container.clone();
        }
        open.push((end, item.name.clone()));
        items.push(item);
    }
    items
}

// The nodes' text in file order, one space where the file has a gap between
// two of them: `def` `list` `(` `user` `)` is "def list(user)".
fn joined(nodes: &mut [Node], source: &str) -> String {
    nodes.sort_by_key(|node| node.start_byte());
    let mut text = String::new();
    let mut previous_end: Option<usize> = None;
    for node in nodes.iter() {
        let (start, end) = (node.start_byte(), node.end_byte());
        if previous_end.is_some_and(|previous| start < previous) {
            continue;
        }
        if previous_end.is_some_and(|previous| start > previous) {
            text.push(' ');
        }
        let part = source.get(start..end).unwrap_or_default();
        // A name over several lines shows as its first line.
        text.push_str(part.lines().next().unwrap_or_default().trim_end());
        previous_end = Some(end);
    }
    text
}

/// Where Enter at `caret` (byte `caret_byte` of the source) should take the
/// new line's indentation from, by the indent query. None when the tree has
/// nothing to say: the caret's line neither opens nor closes a block, so
/// the usual rules apply.
pub fn indent(
    query: &Query,
    tree: &Tree,
    source: &str,
    caret: Point,
    caret_byte: usize,
) -> Option<TreeIndent> {
    let names = query.capture_names();
    let index = |wanted: &str| names.iter().position(|name| *name == wanted);
    let indent_index = index("indent")?;
    let end_index = index("end");
    let row = caret.row;
    let line_start = caret_byte.checked_sub(caret.column)?;
    // The first character of the caret's line that isn't indentation.
    let first = line_start
        + source
            .get(line_start..caret_byte)?
            .find(|c: char| c != ' ' && c != '\t')
            .unwrap_or(caret_byte - line_start);
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(first..(caret_byte + 1).min(source.len()).max(first));
    let mut opened = false;
    // The outermost block the line closes: (start byte, start row).
    let mut closed: Option<(usize, usize)> = None;
    let mut matches = cursor.matches(query, tree.root_node(), source.as_bytes());
    while let Some(matched) = matches.next() {
        let Some(node) = matched
            .captures()
            .iter()
            .find(|capture| capture.index as usize == indent_index)
            .map(|capture| capture.node)
        else {
            continue;
        };
        let closing = matched
            .captures()
            .iter()
            .find(|capture| Some(capture.index as usize) == end_index)
            .map(|capture| capture.node.start_byte());
        // A block with a closing token holds what's before that token; one
        // without holds up to its own end.
        let holds = |byte: usize| match closing {
            Some(close) => node.start_byte() < byte && byte < close,
            None => node.start_byte() < byte && byte <= node.end_byte(),
        };
        let start_row = node.start_position().row;
        if start_row == row && holds(caret_byte) {
            opened = true;
        } else if start_row < row
            && holds(first)
            && !holds(caret_byte)
            && closed.is_none_or(|(start, _)| node.start_byte() < start)
        {
            closed = Some((node.start_byte(), start_row));
        }
    }
    if opened {
        Some(TreeIndent::Deeper(row))
    } else {
        closed.map(|(_, start_row)| TreeIndent::Like(start_row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tree_sitter::{Language, Parser};

    fn rust() -> Language {
        tree_sitter_rust::LANGUAGE.into()
    }

    fn parse(source: &str) -> Tree {
        let mut parser = Parser::new();
        parser.set_language(&rust()).unwrap();
        parser.parse(source, None).unwrap()
    }

    const OUTLINE: &str = r#"
(mod_item "mod" @context name: (identifier) @name) @item
(function_item "fn" @context name: (identifier) @name
  parameters: (parameters "(" @context.extra ")" @context.extra)) @item
"#;

    #[test]
    fn outline_lists_items_in_order_with_their_container() {
        let source = "mod shop {\n    fn list() {}\n    fn place() {}\n}\nfn main() {}\n";
        let query = Query::new(&rust(), OUTLINE).unwrap();
        let items = outline(&query, &parse(source), source);
        let shown: Vec<(&str, &str, &str, usize, usize)> = items
            .iter()
            .map(|item| {
                (
                    item.text.as_str(),
                    item.name.as_str(),
                    item.container.as_str(),
                    item.line,
                    item.byte,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("mod shop", "shop", "", 0, 4),
                ("fn list()", "list", "shop", 1, 7),
                ("fn place()", "place", "shop", 2, 7),
                ("fn main()", "main", "", 4, 3),
            ]
        );
    }

    #[test]
    fn outline_without_an_item_capture_is_empty() {
        let query = Query::new(&rust(), "(function_item name: (identifier) @name)").unwrap();
        let source = "fn main() {}";
        assert!(outline(&query, &parse(source), source).is_empty());
    }

    const INDENTS: &str = r#"
(block "}" @end) @indent
(arguments ")" @end) @indent
"#;

    // The indent answer for Enter at the `|` in `marked`.
    fn indent_at(marked: &str) -> Option<TreeIndent> {
        let caret_byte = marked.find('|').unwrap();
        let source = marked.replace('|', "");
        let row = source[..caret_byte].matches('\n').count();
        let column = caret_byte - source[..caret_byte].rfind('\n').map_or(0, |at| at + 1);
        let query = Query::new(&rust(), INDENTS).unwrap();
        indent(
            &query,
            &parse(&source),
            &source,
            Point::new(row, column),
            caret_byte,
        )
    }

    #[test]
    fn a_line_that_opens_a_block_goes_deeper() {
        assert_eq!(
            indent_at("fn f() {\n    insert(user,|\n        items);\n}\n"),
            Some(TreeIndent::Deeper(1))
        );
        assert_eq!(indent_at("fn f() {|\n}\n"), Some(TreeIndent::Deeper(0)));
    }

    #[test]
    fn a_line_that_closes_a_block_goes_back_to_where_it_started() {
        // Arguments lined up under the first one: after the last, back to
        // the call's line, not the arguments' column.
        assert_eq!(
            indent_at("fn f() {\n    insert(user,\n           items);|\n    done();\n}\n"),
            Some(TreeIndent::Like(1))
        );
    }

    #[test]
    fn an_ordinary_line_leaves_it_to_the_usual_rules() {
        assert_eq!(indent_at("fn f() {\n    a();|\n    b();\n}\n"), None);
        // Before the closing bracket: the new line holds the `}`.
        assert_eq!(indent_at("fn f() {|}\n"), None);
        // In a continued call: keep the line's own indentation.
        assert_eq!(
            indent_at("fn f() {\n    insert(user,\n           items,|\n           more);\n}\n"),
            None
        );
    }
}
