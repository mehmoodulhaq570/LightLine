// Edits across files: a rename, a quick fix, one a language server sends
// itself, or the Search panel's Replace All. Open files change like typed edits, one undo step per
// file; files that aren't open are changed on disk.

use super::app::{remap_position, replace_all_edit};
use super::language::resolve_edits;
use super::*;
use lightline::lsp::{Command as LspCommand, FileEdit, TextEdit};

pub(super) struct Applied {
    pub(super) places: usize,
    pub(super) files: usize,
    // Files that couldn't be saved, with why.
    pub(super) failed: Vec<String>,
}

/// Edits as positions in a document, last first.
pub(super) type Resolved = Vec<(Pos, Pos, String)>;

/// One file's changes: a language server's edits, or Replace All's.
pub(super) enum Edits {
    Server(Vec<TextEdit>),
    ReplaceAll {
        query: String,
        with: String,
        options: SearchOptions,
    },
}

impl Edits {
    // The edits as positions in `doc`, last first, and how many places change.
    fn resolve(&self, doc: &Document) -> (Resolved, usize) {
        match self {
            Edits::Server(edits) => (resolve_edits(doc, edits), edits.len()),
            // One edit from the first match to the end of the last, as Find's
            // Replace All makes.
            Edits::ReplaceAll {
                query,
                with,
                options,
            } => match Matcher::new(query, *options)
                .ok()
                .and_then(|matcher| replace_all_edit(doc, &matcher, with))
            {
                Some((start, end, text, count)) => (vec![(start, end, text)], count),
                None => (Vec::new(), 0),
            },
        }
    }
}

impl App {
    /// Makes `files`' edits. Every file that isn't open is read first, so
    /// one that can't be read stops it all with nothing changed (Err says
    /// which). Those are saved, and `language`'s servers told. Open files
    /// without unsaved work are saved too, the active one only with
    /// `save_active`: a check run from disk (cargo check) would otherwise see
    /// the files changed on disk next to these unchanged, and report errors
    /// that last until they're saved.
    pub(super) fn apply_workspace_edit(
        &mut self,
        files: Vec<FileEdit>,
        language: LspLanguage,
        save_active: bool,
    ) -> Result<Applied, String> {
        // Places in a text that was edited since would be the wrong ones.
        let outdated = files.iter().find(|file| {
            file.version.is_some_and(|version| {
                self.open_tab_for_uri(&file.uri).is_some_and(|index| {
                    let tab = &self.tabs[index];
                    // A checker such as typos counts for itself.
                    let current = if tab.lsp_language == Some(language) {
                        tab.lsp_version
                    } else {
                        tab.tools_version
                    };
                    // Not every server counts; 0 says nothing.
                    version > 0 && version < current
                })
            })
        });
        if let Some(file) = outdated {
            let name = lsp::uri_to_path(&file.uri).map(|path| display_name(&path));
            let name = name.unwrap_or_else(|| file.uri.clone());
            return Err(format!("{name} was edited meanwhile, so try again"));
        }
        let files = files
            .into_iter()
            .map(|file| (file.uri, Edits::Server(file.edits)))
            .collect();
        self.apply_edits(files, Some(language), save_active)
    }

    /// apply_workspace_edit for any `Edits`, by file URI; with no `language`
    /// every running server hears of the files saved. Files where nothing
    /// changes aren't counted or saved.
    pub(super) fn apply_edits(
        &mut self,
        files: Vec<(String, Edits)>,
        language: Option<LspLanguage>,
        save_active: bool,
    ) -> Result<Applied, String> {
        // Which tabs are unsaved, and so which get saved below, is known
        // once a background save is done; and two saves mustn't overlap.
        self.finish_background_save(self.hwnd);
        let mut in_tabs: Vec<(usize, Resolved)> = Vec::new();
        let mut on_disk: Vec<(PathBuf, String, Document)> = Vec::new();
        let mut places = 0;
        for (uri, edits) in files {
            if let Some(index) = self.open_tab_for_uri(&uri) {
                let (resolved, count) = edits.resolve(&self.tabs[index].document);
                if !resolved.is_empty() {
                    places += count;
                    in_tabs.push((index, resolved));
                }
                continue;
            }
            let Some(path) = lsp::uri_to_path(&uri) else {
                return Err(format!("it changes {uri}"));
            };
            match Document::open(path.clone()) {
                Ok(mut document) => {
                    let (resolved, count) = edits.resolve(&document);
                    if resolved.is_empty() {
                        continue;
                    }
                    places += count;
                    for (start, end, text) in resolved {
                        document.replace(start, end, &text);
                    }
                    on_disk.push((path, uri, document));
                }
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
        let applied_files = in_tabs.len() + on_disk.len();
        let mut saved = Vec::new();
        let mut failed = Vec::new();
        for (path, uri, mut document) in on_disk {
            match document.save(&path) {
                Ok(()) => saved.push(uri),
                Err(error) => failed.push(format!("{}: {error}", display_name(&path))),
            }
        }
        if !saved.is_empty() {
            for client in self
                .lsp
                .iter()
                .filter(|client| language.is_none_or(|language| client.language() == language))
            {
                client.send(LspCommand::FilesChanged {
                    uris: saved.clone(),
                });
            }
        }
        for (index, edits) in in_tabs {
            let save =
                !self.tabs[index].document.is_dirty() && (save_active || index != self.active);
            self.apply_edits_to_tab(index, edits);
            if save && let Err(error) = self.save_tab_quietly(index) {
                let name = self.tabs[index].document.path.as_deref().map(display_name);
                failed.push(format!("{}: {error}", name.unwrap_or_default()));
            }
        }
        self.gutter_done = None;
        self.refresh_active_git_diff();
        self.refresh_git();
        self.keep_cursor_visible(self.hwnd);
        Ok(Applied {
            places,
            files: applied_files,
            failed,
        })
    }

    // Writes tab `index`'s file, without format-on-save or questions: one
    // that changed on disk since it was read stays unsaved, with the error.
    pub(super) fn save_tab_quietly(&mut self, index: usize) -> io::Result<()> {
        let Some(path) = self.tabs[index].document.path.clone() else {
            return Ok(());
        };
        self.tabs[index].document.save(&path)?;
        let active = self.active;
        // lsp_after_save tells the active tab's server.
        self.active = index;
        self.lsp_after_save(self.hwnd, Some(&path));
        self.active = active;
        Ok(())
    }

    /// The tab with `uri`'s text in memory.
    pub(super) fn open_tab_for_uri(&self, uri: &str) -> Option<usize> {
        self.tabs.iter().position(|tab| {
            !tab.unloaded
                && !tab.is_placeholder()
                && tab.markdown.is_none()
                && tab
                    .document
                    .path
                    .as_deref()
                    .is_some_and(|path| lsp::same_file_uri(&lsp::file_uri(path), uri))
        })
    }

    // Applies resolved edits (last first) to tab `index` as one undo step,
    // keeping each view's caret and selection on their code.
    pub(super) fn apply_edits_to_tab(&mut self, index: usize, resolved: Resolved) {
        let active = self.active;
        // replace_range edits the active tab.
        self.active = index;
        let mut views = self.tab().views.clone();
        for view in &mut views {
            // Only the main caret is moved along below.
            view.extra.clear();
        }
        self.doc_mut().begin_group();
        for (start, end, text) in resolved {
            self.replace_range(start, end, &text);
            let inserted = self.view().cursor;
            for view in &mut views {
                view.cursor = remap_position(view.cursor, start, end, inserted);
                view.selection_anchor = view
                    .selection_anchor
                    .map(|anchor| remap_position(anchor, start, end, inserted));
            }
        }
        self.doc_mut().end_group();
        let tab = &mut self.tabs[index];
        for view in &mut views {
            view.cursor = tab.document.clamp(view.cursor);
            view.selection_anchor = view.selection_anchor.map(|pos| tab.document.clamp(pos));
        }
        tab.views = views;
        self.active = active;
    }
}

/// "1 place", "3 places".
pub(super) fn count(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_is_counted_in_the_singular() {
        assert_eq!(count(0, "file"), "0 files");
        assert_eq!(count(1, "file"), "1 file");
        assert_eq!(count(2, "file"), "2 files");
        assert_eq!(count(31, "place"), "31 places");
    }

    #[test]
    fn a_file_is_shown_by_its_name_alone() {
        assert_eq!(display_name(Path::new("main.rs")), "main.rs");
        let nested: PathBuf = ["project", "src", "main.rs"].iter().collect();
        assert_eq!(display_name(&nested), "main.rs");
    }

    #[test]
    fn a_path_without_a_file_name_is_shown_whole() {
        assert_eq!(display_name(Path::new("..")), "..");
        assert_eq!(display_name(Path::new("/")), "/");
        assert_eq!(display_name(Path::new("")), "");
    }
}
