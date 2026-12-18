//! Code inside other code: the parts of a file a language extension's
//! `injections.scm` marks as another language (JavaScript in an HTML
//! `<script>`, HEEx in an Elixir `~H` sigil) colored with that language's
//! grammar, when LightLine has one (built in or installed).
//!
//! Each embedded language gets one tree over all its parts in the file
//! (tree-sitter's included ranges), so positions are the file's own: an edit
//! applies to that tree as it does to the file's, and a reparse is
//! incremental. One level deep: an embedded language's own injections are
//! not followed.

use super::{Color, Grammar, Span, line_end, snippet_grammar};
use tree_sitter::{
    InputEdit, Node, Parser, Point, Query, QueryCursor, Range, StreamingIterator, Tree,
};

// Bounds, so a file with thousands of embedded parts can't make every
// keystroke slow: languages per file, and parts in all.
const MAX_LAYERS: usize = 8;
const MAX_PARTS: usize = 4096;

pub(super) struct Injections {
    query: Query,
    content: u32,
    language: Option<u32>,
    // The file's own language, never embedded in itself here.
    host: Option<String>,
    layers: Vec<Layer>,
    // Languages without a grammar here, not looked up again.
    missing: Vec<String>,
    // Every embedded part with a grammar here, by its layer, in file
    // order; None until the first look at the file. Kept between parses
    // and moved with each edit, so a parse looks again only where the file
    // changed: the query over a whole file costs tens of milliseconds.
    parts: Option<Vec<(usize, Range)>>,
}

// One embedded language: its grammar, and its tree over its parts.
struct Layer {
    name: String,
    color: fn(&str) -> Option<Color>,
    parser: Parser,
    query: Query,
    tree: Option<Tree>,
    // Its parts its tree was parsed over, in order, not overlapping.
    ranges: Vec<Range>,
    // An edit since the last parse touched one of its parts.
    touched: bool,
}

impl Injections {
    /// None when the query marks nothing as embedded code.
    pub(super) fn new(query: Query, host: Option<&str>) -> Option<Self> {
        let content = query
            .capture_index_for_name("injection.content")
            .or_else(|| query.capture_index_for_name("content"))?;
        let language = query
            .capture_index_for_name("injection.language")
            .or_else(|| query.capture_index_for_name("language"));
        Some(Self {
            query,
            content,
            language,
            host: host.map(str::to_ascii_lowercase),
            layers: Vec::new(),
            missing: Vec::new(),
            parts: None,
        })
    }

    /// Moves the embedded trees and parts along with an edit to the file.
    pub(super) fn edit(&mut self, edit: &InputEdit) {
        for layer in &mut self.layers {
            if let Some(tree) = &mut layer.tree {
                tree.edit(edit);
            }
            for range in &mut layer.ranges {
                layer.touched |=
                    edit.start_byte <= range.end_byte && edit.old_end_byte >= range.start_byte;
                shift(range, edit);
            }
        }
        for (_, range) in self.parts.iter_mut().flatten() {
            shift(range, edit);
        }
    }

    /// Finds the embedded parts in the file's `tree` (everywhere the first
    /// time, then on the `changed` rows) and parses each language over its
    /// parts. Returns the rows whose colors may have changed (first, last).
    pub(super) fn update(
        &mut self,
        tree: &Tree,
        source: &str,
        line_starts: &[usize],
        changed: &[(usize, usize)],
    ) -> Vec<(usize, usize)> {
        let mut parts = match self.parts.take() {
            None => self.find_parts(tree, source, None),
            Some(mut parts) => {
                for &(first, last) in changed {
                    if first >= line_starts.len() {
                        continue;
                    }
                    let last = last.min(line_starts.len() - 1);
                    let (from, to) = (line_starts[first], line_end(source, line_starts, last));
                    parts.retain(|(_, range)| range.end_byte < from || range.start_byte > to);
                    for part in self.find_parts(tree, source, Some(from..to)) {
                        if !parts.contains(&part) {
                            parts.push(part);
                        }
                    }
                }
                parts
            }
        };
        parts.sort_by_key(|(_, range)| range.start_byte);
        parts.truncate(MAX_PARTS);
        let mut rows = Vec::new();
        for (index, layer) in self.layers.iter_mut().enumerate() {
            let mut ranges: Vec<Range> = parts
                .iter()
                .filter(|(layer, _)| *layer == index)
                .map(|&(_, range)| range)
                .collect();
            ranges.dedup_by(|later, earlier| later.start_byte < earlier.end_byte);
            // When parts came, went or changed shape, the language is parsed
            // afresh and all its parts recolored: rare, and an old tree
            // over other parts can't say what changed. Typing inside a part
            // keeps the parts and reparses incrementally.
            let touched = std::mem::take(&mut layer.touched);
            // Edits elsewhere only moved this tree (`edit`): nothing to parse.
            if layer.ranges == ranges && !touched && layer.tree.is_some() {
                continue;
            }
            let mut old = layer.tree.take();
            if layer.ranges != ranges {
                old = None;
                for range in layer.ranges.iter().chain(&ranges) {
                    rows.push((range.start_point.row, range.end_point.row));
                }
            }
            if ranges.is_empty() || layer.parser.set_included_ranges(&ranges).is_err() {
                layer.ranges.clear();
                continue;
            }
            let Some(new) = layer.parser.parse(source, old.as_ref()) else {
                layer.ranges.clear();
                continue;
            };
            match &old {
                Some(old) => rows.extend(
                    old.changed_ranges(&new)
                        .map(|range| (range.start_point.row, range.end_point.row)),
                ),
                None => rows.extend(
                    ranges
                        .iter()
                        .map(|range| (range.start_point.row, range.end_point.row)),
                ),
            }
            layer.tree = Some(new);
            layer.ranges = ranges;
        }
        self.parts = Some(parts);
        rows
    }

    // The embedded parts in `bytes` (the whole file for None), each with
    // its layer. A language seen for the first time gets its layer here;
    // parts in a language without a grammar here are left out.
    fn find_parts(
        &mut self,
        tree: &Tree,
        source: &str,
        bytes: Option<std::ops::Range<usize>>,
    ) -> Vec<(usize, Range)> {
        // Each match's language, whether it takes the nodes whole, and its
        // nodes; layers are looked up after, as that needs `self`.
        let mut found_parts: Vec<(String, bool, Vec<Node>)> = Vec::new();
        let mut cursor = QueryCursor::new();
        if let Some(bytes) = bytes {
            cursor.set_byte_range(bytes);
        }
        let mut matches = cursor.matches(&self.query, tree.root_node(), source.as_bytes());
        while let Some(found) = matches.next() {
            if found_parts.len() >= MAX_PARTS {
                break;
            }
            let mut name = None;
            let mut whole = false;
            for property in self.query.property_settings(found.pattern_index) {
                match &*property.key {
                    "injection.language" | "language" => {
                        name = property.value.as_deref().map(str::to_owned);
                    }
                    "injection.include-children" | "include-children" => whole = true,
                    _ => {}
                }
            }
            let mut nodes = Vec::new();
            for capture in found.captures() {
                if capture.index == self.content {
                    nodes.push(capture.node);
                } else if Some(capture.index) == self.language {
                    name = source
                        .get(capture.node.byte_range())
                        .map(|text| text.trim().to_owned());
                }
            }
            let Some(name) = name.map(|name| name.to_ascii_lowercase()) else {
                continue;
            };
            if name.is_empty() || self.host.as_ref() == Some(&name) {
                continue;
            }
            found_parts.push((name, whole, nodes));
        }
        let mut parts = Vec::new();
        for (name, whole, nodes) in found_parts {
            let Some(layer) = self.layer_for(&name) else {
                continue;
            };
            for node in nodes {
                if whole {
                    parts.push((layer, node.range()));
                } else {
                    content_ranges(node, |range| parts.push((layer, range)));
                }
            }
        }
        parts
    }

    // The layer for language `name`, made the first time it's seen; None
    // without a grammar here, or past the limit of languages.
    fn layer_for(&mut self, name: &str) -> Option<usize> {
        if let Some(index) = self.layers.iter().position(|layer| layer.name == name) {
            return Some(index);
        }
        if self.layers.len() >= MAX_LAYERS || self.missing.iter().any(|missing| missing == name) {
            return None;
        }
        match Layer::new(name) {
            Some(layer) => {
                self.layers.push(layer);
                Some(self.layers.len() - 1)
            }
            None => {
                self.missing.push(name.to_owned());
                None
            }
        }
    }

    /// Colors lines `first..=last` (whose spans hold the file's own colors)
    /// inside embedded parts: the file's colors there are dropped, and the
    /// embedded language's are added.
    pub(super) fn color(
        &self,
        first: usize,
        last: usize,
        source: &str,
        line_starts: &[usize],
        spans: &mut [Vec<Span>],
    ) {
        let (from, to) = (line_starts[first], line_end(source, line_starts, last));
        for layer in &self.layers {
            let Some(tree) = &layer.tree else {
                continue;
            };
            let at = layer.ranges.partition_point(|range| range.end_byte <= from);
            let parts: Vec<&Range> = layer.ranges[at..]
                .iter()
                .take_while(|range| range.start_byte < to)
                .collect();
            if parts.is_empty() {
                continue;
            }
            // The file's own colors inside the parts go.
            for part in &parts {
                for line in part.start_point.row.max(first)..=part.end_point.row.min(last) {
                    let start = line_starts[line];
                    carve(
                        &mut spans[line],
                        part.start_byte.saturating_sub(start),
                        part.end_byte.saturating_sub(start),
                    );
                }
            }
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(from..to);
            let mut captures = cursor.captures(&layer.query, tree.root_node(), source.as_bytes());
            while let Some((matched, capture_index)) = captures.next() {
                let capture = matched.captures()[*capture_index];
                let name = layer.query.capture_names()[capture.index as usize];
                let Some(color) = (layer.color)(name) else {
                    continue;
                };
                let (start, end) = (capture.node.start_byte(), capture.node.end_byte());
                // Only inside the parts: never over the file's own text.
                for part in &parts {
                    let (start, end) = (start.max(part.start_byte), end.min(part.end_byte));
                    if start >= end {
                        continue;
                    }
                    let first_row = line_of(line_starts, start).max(first);
                    let last_row = line_of(line_starts, end).min(last);
                    for line in first_row..=last_row {
                        let line_start = line_starts[line];
                        let text_end = line_end(source, line_starts, line);
                        let (from, to) = (start.max(line_start), end.min(text_end));
                        if from < to && source.is_char_boundary(from) && source.is_char_boundary(to)
                        {
                            spans[line].push(Span {
                                start: from - line_start,
                                end: to - line_start,
                                color,
                            });
                        }
                    }
                }
            }
        }
    }
}

impl Layer {
    fn new(name: &str) -> Option<Self> {
        let grammar = grammar_named(name)?;
        let (language, highlights) = grammar.load()?;
        let mut parser = Parser::new();
        parser.set_language(&language).ok()?;
        let query = Query::new(&language, &highlights).ok()?;
        Some(Self {
            name: name.to_owned(),
            color: grammar.color,
            parser,
            query,
            tree: None,
            ranges: Vec::new(),
            touched: false,
        })
    }
}

// A language named in an injection: LightLine's own ("javascript", "js"...),
// else an installed one by its name ("CSS", in any case).
fn grammar_named(name: &str) -> Option<Grammar> {
    snippet_grammar(name).or_else(|| {
        crate::extensions::language::installed()
            .iter()
            .find(|language| language.name.eq_ignore_ascii_case(name))
            .cloned()
            .map(Grammar::extension)
    })
}

// A node's text less its children's (tree-sitter's default for an
// injection): a string's quotes and escapes stay the file's.
fn content_ranges(node: Node, mut push: impl FnMut(Range)) {
    let (mut start_byte, mut start_point) = (node.start_byte(), node.start_position());
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.start_byte() > start_byte {
            push(Range {
                start_byte,
                end_byte: child.start_byte(),
                start_point,
                end_point: child.start_position(),
            });
        }
        (start_byte, start_point) = (child.end_byte(), child.end_position());
    }
    if node.end_byte() > start_byte {
        push(Range {
            start_byte,
            end_byte: node.end_byte(),
            start_point,
            end_point: node.end_position(),
        });
    }
}

// Takes bytes `from..to` of a line out of its spans, splitting a span that
// covers them.
fn carve(spans: &mut Vec<Span>, from: usize, to: usize) {
    if from >= to || !spans.iter().any(|span| span.start < to && span.end > from) {
        return;
    }
    let mut kept = Vec::with_capacity(spans.len() + 1);
    for span in spans.drain(..) {
        if span.end <= from || span.start >= to {
            kept.push(span);
            continue;
        }
        if span.start < from {
            kept.push(Span { end: from, ..span });
        }
        if span.end > to {
            kept.push(Span { start: to, ..span });
        }
    }
    *spans = kept;
}

// The line a byte is on.
fn line_of(line_starts: &[usize], byte: usize) -> usize {
    line_starts.partition_point(|&start| start <= byte) - 1
}

// Where `point` is after `edit`, for one at or after its old end.
fn shift_point(point: Point, edit: &InputEdit) -> Point {
    let (old_end, new_end) = (edit.old_end_position, edit.new_end_position);
    if point.row == old_end.row {
        Point::new(new_end.row, point.column - old_end.column + new_end.column)
    } else {
        Point::new(point.row - old_end.row + new_end.row, point.column)
    }
}

// Moves a part along with an edit: a part after it shifts, and one it
// happened inside of grows or shrinks with it. The next update finds the
// parts again; this keeps the unchanged ones comparing equal.
fn shift(range: &mut Range, edit: &InputEdit) {
    if range.end_byte < edit.start_byte {
        return;
    }
    if range.start_byte >= edit.old_end_byte {
        range.start_byte = range.start_byte - edit.old_end_byte + edit.new_end_byte;
        range.start_point = shift_point(range.start_point, edit);
    } else if range.start_byte > edit.start_byte {
        range.start_byte = edit.new_end_byte.min(range.start_byte);
        range.start_point = edit.new_end_position;
    }
    if range.end_byte >= edit.old_end_byte {
        range.end_byte = range.end_byte - edit.old_end_byte + edit.new_end_byte;
        range.end_point = shift_point(range.end_point, edit);
    } else {
        range.end_byte = edit.new_end_byte;
        range.end_point = edit.new_end_position;
    }
    if range.start_byte > range.end_byte {
        range.start_byte = range.end_byte;
        range.start_point = range.end_point;
    }
}
