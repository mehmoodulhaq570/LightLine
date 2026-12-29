use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::extensions::language_servers::ServerCommand;
use crate::terminal::ShellKind;

/// User-configurable settings loaded from `%APPDATA%\LightLine\settings.json`.
/// All fields have sensible defaults matching the current hardcoded values so
/// an absent or partial file still produces a usable editor.
#[derive(Clone)]
pub struct Settings {
    pub font_family: Option<String>,
    pub font_size: i32,
    pub tab_size: usize,
    pub insert_spaces: bool,
    pub word_wrap: bool,
    pub auto_close_pairs: bool,
    pub auto_indent: bool,
    /// Typing in a tag's name renames its matching tag too.
    pub linked_tag_rename: bool,
    /// Typing `./` or `../` in a string lists the files there.
    pub path_completion: bool,
    pub format_on_save: bool,
    /// `autoSave`: "off", "afterDelay" or "onFocusChange" (auto_save.rs).
    pub auto_save: AutoSave,
    /// `autoSaveDelay`: milliseconds after the last edit for "afterDelay".
    pub auto_save_delay: u32,
    /// False once the user turns Prettier off in the Extensions panel; its
    /// file types are then left to the language server.
    pub prettier_enabled: bool,
    /// Show the language server's inlay hints (types, parameter names).
    pub inlay_hints: bool,
    /// Highlight the other uses of the name at the caret.
    pub occurrences_highlight: bool,
    /// Pin the first lines of the blocks the view is inside above the code.
    pub sticky_scroll: bool,
    pub bracket_matching: bool,
    pub indent_guides: bool,
    /// Show the file in miniature beside the editor. Off by default: it
    /// costs typing speed. Saved as `showMinimap`; the `minimap` key that
    /// v0.5.0 wrote (as true, while it did nothing) is ignored.
    pub minimap: bool,
    /// Color brackets by how deeply they're nested.
    pub bracket_pair_colors: bool,
    /// Show who last changed the caret's line, and when, after its end.
    pub git_blame: bool,
    /// Show Run and Debug above `main` and tests.
    pub code_lens: bool,
    /// Colour TODO, FIXME, HACK and NOTE in comments.
    pub todo_highlight: bool,
    /// A small square of the colour before each colour code.
    pub color_swatches: bool,
    /// Write the worst problem's message after its line. Saved as
    /// `inlineDiagnostics`: "off", "errors" or "errorsAndWarnings".
    pub inline_diagnostics: InlineDiagnostics,
    /// Keep a copy of a file each time it's saved (see local_history.rs).
    pub local_history: bool,
    /// Follow the project's `.editorconfig` files (editorconfig.rs).
    pub editor_config: bool,
    /// Wheel and Page Up/Down scrolls glide instead of jumping. Off by
    /// default: a gliding notch paints three frames, ~2.4x a jump's cost.
    pub smooth_scrolling: bool,
    /// Short motion: panels easing open, hover fades, smooth scrolling.
    /// Windows' "Show animations" turns it off too.
    pub animations: bool,
    pub parse_limit_kb: usize,
    pub default_terminal_profile: ShellKind,
    /// Load web images in Markdown previews without asking first.
    pub markdown_load_remote_images: bool,
    /// `aiProjectAccess`: whether the AI Assistant's model may search and
    /// read the project: "ask" (once per chat), "always" or "off".
    pub ai_project_access: AiProjectAccess,
    /// `aiIncludeOpenFile`: the AI Assistant offers the open file as a chip
    /// that goes with a question unless it's removed.
    pub ai_include_open_file: bool,
    /// `aiKeepChats`: the AI Assistant keeps earlier chats on this PC.
    pub ai_keep_chats: bool,
    /// `claudeCodeMode`: Claude Code's permission mode, as
    /// `--permission-mode` names it (lightline::claude_code::MODES).
    pub claude_code_mode: String,
    /// `claudeCodeEffort`: `--effort`; empty for Claude Code's own choice.
    pub claude_code_effort: String,
    /// `aiEffort`: how hard Claude API models think in the chat; empty
    /// for LightLine's own choice (medium).
    pub ai_effort: String,
    /// `claudeCodeWeb`: Claude Code may search the web and fetch pages.
    pub claude_code_web: bool,
    /// `claudeCodeAllowSkipQuestions`: offer the mode that runs edits and
    /// commands without asking.
    pub claude_code_allow_bypass: bool,
    /// The installed color-theme variant in use, by name (e.g. "Dracula");
    /// None is LightLine's own theme.
    pub color_theme: Option<String>,
    /// The AI Assistant's server: an OpenAI-compatible endpoint such as
    /// Ollama's (the default) or LM Studio's.
    pub ai_endpoint: String,
    /// The model the AI Assistant chats with; None until one is chosen,
    /// which is what leaves the assistant off.
    pub ai_model: Option<String>,
    /// The font the terminal draws private-use symbols with (prompt icons
    /// from oh-my-posh or Starship: git branch, folder, OS logo), e.g.
    /// "CaskaydiaCove Nerd Font Mono". None looks for an installed Nerd Font.
    /// Saved as `terminalSymbolFont`.
    pub terminal_symbol_font: Option<String>,
    /// Commands for language servers that language extensions name, by
    /// server name (`lua-language-server`) or language name (`Lua`). Saved
    /// as `languageServers`.
    pub language_servers: Vec<(String, ServerCommand)>,
    // Colors can be overridden; values are 0xRRGGBB.
    pub colors: HashMap<String, u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_family: None, // Auto-detect (Cascadia Mono / Consolas)
            font_size: 15,
            tab_size: 4,
            insert_spaces: true,
            word_wrap: false,
            auto_close_pairs: true,
            auto_indent: true,
            linked_tag_rename: true,
            path_completion: true,
            format_on_save: false,
            auto_save: AutoSave::Off,
            auto_save_delay: 1000,
            prettier_enabled: true,
            inlay_hints: true,
            occurrences_highlight: true,
            sticky_scroll: true,
            bracket_matching: true,
            indent_guides: true,
            minimap: false,
            bracket_pair_colors: true,
            git_blame: true,
            code_lens: true,
            todo_highlight: true,
            color_swatches: true,
            inline_diagnostics: InlineDiagnostics::ErrorsAndWarnings,
            local_history: true,
            editor_config: true,
            smooth_scrolling: false,
            animations: true,
            parse_limit_kb: 4096,
            default_terminal_profile: ShellKind::default(),
            markdown_load_remote_images: false,
            ai_project_access: AiProjectAccess::Ask,
            ai_include_open_file: true,
            ai_keep_chats: true,
            claude_code_mode: "manual".into(),
            claude_code_effort: String::new(),
            ai_effort: String::new(),
            claude_code_web: false,
            claude_code_allow_bypass: false,
            color_theme: None,
            ai_endpoint: crate::ai::DEFAULT_ENDPOINT.to_string(),
            ai_model: None,
            terminal_symbol_font: None,
            language_servers: Vec::new(),
            colors: HashMap::new(),
        }
    }
}

/// `%APPDATA%\LightLine`.
#[cfg(windows)]
fn own_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    var("APPDATA").map(|base| PathBuf::from(base).join("LightLine"))
}

/// `~/Library/Application Support/LightLine`.
#[cfg(target_os = "macos")]
fn own_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let home = var("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join("Library/Application Support/LightLine"))
}

/// `$XDG_CONFIG_HOME/lightline`, which is `~/.config/lightline` unless it's
/// set. The standard says to ignore a relative one.
#[cfg(not(any(windows, target_os = "macos")))]
fn own_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let configured = var("XDG_CONFIG_HOME").map(PathBuf::from);
    let base = match configured.filter(|path| path.is_absolute()) {
        Some(path) => path,
        None => PathBuf::from(var("HOME").filter(|home| !home.is_empty())?).join(".config"),
    };
    Some(base.join("lightline"))
}

#[cfg(unix)]
fn make_private(folder: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match std::fs::metadata(folder) {
        Ok(found) if found.permissions().mode() & 0o077 != 0 => {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
        }
        Ok(_) => Ok(()),
        Err(_) => {
            // The folders above it (~/.config) are everyone's to make.
            if let Some(above) = folder.parent() {
                std::fs::create_dir_all(above)?;
            }
            std::fs::DirBuilder::new().mode(0o700).create(folder)
        }
    }
}

impl Settings {
    /// LightLine's own folder: settings, the session, extensions and all else
    /// it keeps for the user.
    pub fn settings_dir() -> Option<PathBuf> {
        own_folder(|name| std::env::var_os(name))
    }

    /// Makes LightLine's own folder one that only this user can open, once at
    /// the start: it holds copies of the user's files (Local History), unsaved
    /// text and chats. Windows' profile folders are private already.
    #[cfg(unix)]
    pub fn keep_private() {
        if let Some(folder) = Self::settings_dir() {
            let _ = make_private(&folder);
        }
    }

    pub fn settings_path() -> Option<PathBuf> {
        Self::settings_dir().map(|dir| dir.join("settings.json"))
    }

    /// Load settings from the user's settings file, falling back to defaults
    /// for any missing or unparseable fields.
    pub fn load() -> Self {
        Self::try_load().unwrap_or_default()
    }

    /// Like `load`, but reports a settings file that exists and can't be
    /// used instead of silently falling back to defaults. A missing file is
    /// not an error: it just means nothing has been customized yet.
    pub fn try_load() -> Result<Self, String> {
        let Some(path) = Self::settings_path() else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Could not read settings.json: {e}")),
        }
    }

    /// Save current settings to the settings file, creating the directory
    /// if needed.
    pub fn save(&self) -> Result<(), String> {
        let dir = Self::settings_dir().ok_or("Could not determine settings directory")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create settings dir: {e}"))?;
        let path = dir.join("settings.json");
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Could not read settings.json: {e}")),
        };
        let json = self.merged_json(existing.as_deref())?;
        crate::document::write_whole(&path, json.as_bytes())
            .map_err(|e| format!("Could not write settings: {e}"))
    }

    /// The settings file's text `existing` with these settings written over
    /// LightLine's own keys. Every other key, such as "colors", is kept as it
    /// was: saving used to rewrite the file from scratch and drop them. A file
    /// that isn't valid JSON is left alone rather than replaced, so a hand
    /// edit with a typo in it isn't lost.
    fn merged_json(&self, existing: Option<&str>) -> Result<String, String> {
        let existing = existing.filter(|text| !text.trim().is_empty());
        let mut obj = match existing.map(serde_json::from_str::<serde_json::Value>) {
            None => serde_json::Map::new(),
            Some(Ok(serde_json::Value::Object(obj))) => obj,
            Some(_) => {
                return Err(
                    "settings.json has an error, so it wasn't changed. Fix it with Open Settings (JSON)"
                        .into(),
                );
            }
        };
        // Keys left unset (no color theme, no model) must go, not linger.
        for key in OWN_KEYS {
            obj.remove(*key);
        }
        obj.extend(self.to_object());
        Ok(serde_json::to_string_pretty(&serde_json::Value::Object(obj)).unwrap_or_default())
    }

    fn parse(text: &str) -> Result<Self, String> {
        let value = serde_json::from_str::<serde_json::Value>(text)
            .map_err(|e| format!("settings.json is invalid JSON ({e}); settings not applied"))?;
        let mut settings = Self::default();
        if let Some(s) = value.get("fontFamily").and_then(|v| v.as_str()) {
            settings.font_family = Some(s.to_owned());
        }
        if let Some(n) = value.get("fontSize").and_then(|v| v.as_i64()) {
            settings.font_size = (n as i32).clamp(8, 48);
        }
        if let Some(n) = value.get("tabSize").and_then(|v| v.as_u64()) {
            settings.tab_size = (n as usize).clamp(1, 16);
        }
        if let Some(b) = value.get("insertSpaces").and_then(|v| v.as_bool()) {
            settings.insert_spaces = b;
        }
        if let Some(b) = value.get("wordWrap").and_then(|v| v.as_bool()) {
            settings.word_wrap = b;
        }
        if let Some(b) = value.get("autoClosePairs").and_then(|v| v.as_bool()) {
            settings.auto_close_pairs = b;
        }
        if let Some(b) = value.get("autoIndent").and_then(|v| v.as_bool()) {
            settings.auto_indent = b;
        }
        if let Some(b) = value.get("formatOnSave").and_then(|v| v.as_bool()) {
            settings.format_on_save = b;
        }
        if let Some(mode) = value
            .get("autoSave")
            .and_then(|v| v.as_str())
            .and_then(AutoSave::parse)
        {
            settings.auto_save = mode;
        }
        if let Some(n) = value.get("autoSaveDelay").and_then(|v| v.as_u64()) {
            settings.auto_save_delay = n.clamp(100, 600_000) as u32;
        }
        if let Some(b) = value.get("prettierEnabled").and_then(|v| v.as_bool()) {
            settings.prettier_enabled = b;
        }
        if let Some(b) = value.get("inlayHints").and_then(|v| v.as_bool()) {
            settings.inlay_hints = b;
        }
        if let Some(b) = value.get("occurrencesHighlight").and_then(|v| v.as_bool()) {
            settings.occurrences_highlight = b;
        }
        if let Some(b) = value.get("stickyScroll").and_then(|v| v.as_bool()) {
            settings.sticky_scroll = b;
        }
        if let Some(b) = value.get("bracketMatching").and_then(|v| v.as_bool()) {
            settings.bracket_matching = b;
        }
        if let Some(b) = value.get("indentGuides").and_then(|v| v.as_bool()) {
            settings.indent_guides = b;
        }
        if let Some(b) = value.get("showMinimap").and_then(|v| v.as_bool()) {
            settings.minimap = b;
        }
        if let Some(b) = value
            .get("bracketPairColorization")
            .and_then(|v| v.as_bool())
        {
            settings.bracket_pair_colors = b;
        }
        if let Some(b) = value.get("gitBlame").and_then(|v| v.as_bool()) {
            settings.git_blame = b;
        }
        if let Some(b) = value.get("codeLens").and_then(|v| v.as_bool()) {
            settings.code_lens = b;
        }
        if let Some(b) = value.get("linkedTagRename").and_then(|v| v.as_bool()) {
            settings.linked_tag_rename = b;
        }
        if let Some(b) = value.get("pathCompletion").and_then(|v| v.as_bool()) {
            settings.path_completion = b;
        }
        if let Some(b) = value.get("todoHighlight").and_then(|v| v.as_bool()) {
            settings.todo_highlight = b;
        }
        if let Some(b) = value.get("colorSwatches").and_then(|v| v.as_bool()) {
            settings.color_swatches = b;
        }
        if let Some(mode) = value
            .get("inlineDiagnostics")
            .and_then(|v| v.as_str())
            .and_then(InlineDiagnostics::parse)
        {
            settings.inline_diagnostics = mode;
        }
        if let Some(b) = value.get("localHistory").and_then(|v| v.as_bool()) {
            settings.local_history = b;
        }
        if let Some(b) = value.get("editorConfig").and_then(|v| v.as_bool()) {
            settings.editor_config = b;
        }
        if let Some(b) = value.get("smoothScrolling").and_then(|v| v.as_bool()) {
            settings.smooth_scrolling = b;
        }
        if let Some(b) = value.get("animations").and_then(|v| v.as_bool()) {
            settings.animations = b;
        }
        if let Some(n) = value.get("parseLimitKb").and_then(|v| v.as_u64()) {
            settings.parse_limit_kb = (n as usize).clamp(32, 16384);
        }
        if let Some(name) = value.get("colorTheme").and_then(|v| v.as_str()) {
            let name = name.trim();
            if !name.is_empty() {
                settings.color_theme = Some(name.to_owned());
            }
        }
        if let Some(endpoint) = value.get("aiEndpoint").and_then(|v| v.as_str()) {
            let endpoint = endpoint.trim();
            if !endpoint.is_empty() {
                settings.ai_endpoint = endpoint.to_owned();
            }
        }
        if let Some(model) = value.get("aiModel").and_then(|v| v.as_str()) {
            let model = model.trim();
            if !model.is_empty() {
                settings.ai_model = Some(model.to_owned());
            }
        }
        if let Some(font) = value.get("terminalSymbolFont").and_then(|v| v.as_str()) {
            let font = font.trim();
            if !font.is_empty() {
                settings.terminal_symbol_font = Some(font.to_owned());
            }
        }
        if let Some(b) = value
            .get("markdownLoadRemoteImages")
            .and_then(|v| v.as_bool())
        {
            settings.markdown_load_remote_images = b;
        }
        if let Some(include) = value.get("aiIncludeOpenFile").and_then(|v| v.as_bool()) {
            settings.ai_include_open_file = include;
        }
        if let Some(keep) = value.get("aiKeepChats").and_then(|v| v.as_bool()) {
            settings.ai_keep_chats = keep;
        }
        if let Some(mode) = value.get("claudeCodeMode").and_then(|v| v.as_str())
            && crate::claude_code::MODES.contains(&mode)
        {
            settings.claude_code_mode = mode.to_string();
        }
        if let Some(effort) = value.get("claudeCodeEffort").and_then(|v| v.as_str())
            && (effort.is_empty() || crate::claude_code::EFFORTS.contains(&effort))
        {
            settings.claude_code_effort = effort.to_string();
        }
        if let Some(effort) = value.get("aiEffort").and_then(|v| v.as_str())
            && (effort.is_empty() || crate::claude_code::EFFORTS.contains(&effort))
        {
            settings.ai_effort = effort.to_string();
        }
        if let Some(web) = value.get("claudeCodeWeb").and_then(|v| v.as_bool()) {
            settings.claude_code_web = web;
        }
        if let Some(allow) = value
            .get("claudeCodeAllowSkipQuestions")
            .and_then(|v| v.as_bool())
        {
            settings.claude_code_allow_bypass = allow;
        }
        if let Some(access) = value
            .get("aiProjectAccess")
            .and_then(|v| v.as_str())
            .and_then(AiProjectAccess::parse)
        {
            settings.ai_project_access = access;
        }
        if let Some(s) = value
            .get("terminalDefaultProfile")
            .or_else(|| value.get("terminalShell"))
            .and_then(|v| v.as_str())
        {
            settings.default_terminal_profile = ShellKind::from_setting(s);
        }
        // {"lua-language-server": {"command": "...", "args": [...]}} or
        // {"TOML": "taplo lsp stdio"}.
        if let Some(obj) = value.get("languageServers").and_then(|v| v.as_object()) {
            for (name, entry) in obj {
                let command = match entry {
                    serde_json::Value::String(line) => ServerCommand::parse_line(line),
                    serde_json::Value::Object(fields) => fields
                        .get("command")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|command| !command.is_empty())
                        .map(|command| ServerCommand {
                            command: command.to_owned(),
                            args: fields
                                .get("args")
                                .and_then(|v| v.as_array())
                                .map(|args| {
                                    args.iter()
                                        .filter_map(|arg| arg.as_str().map(str::to_owned))
                                        .collect()
                                })
                                .unwrap_or_default(),
                        }),
                    _ => None,
                };
                if let Some(command) = command
                    && !name.trim().is_empty()
                {
                    settings
                        .language_servers
                        .push((name.trim().to_owned(), command));
                }
            }
        }
        if let Some(obj) = value.get("colors").and_then(|v| v.as_object()) {
            for (key, val) in obj {
                if let Some(hex) = val.as_str()
                    && let Some(color) = parse_hex_color(hex)
                {
                    settings.colors.insert(key.clone(), color);
                }
            }
        }
        Ok(settings)
    }

    #[cfg(test)]
    fn to_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::Value::Object(self.to_object()))
            .unwrap_or_default()
    }

    fn to_object(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut obj = serde_json::Map::new();
        if let Some(ref family) = self.font_family {
            obj.insert(
                "fontFamily".into(),
                serde_json::Value::String(family.clone()),
            );
        }
        obj.insert(
            "fontSize".into(),
            serde_json::Value::Number(self.font_size.into()),
        );
        obj.insert(
            "tabSize".into(),
            serde_json::Value::Number(self.tab_size.into()),
        );
        obj.insert(
            "insertSpaces".into(),
            serde_json::Value::Bool(self.insert_spaces),
        );
        obj.insert("wordWrap".into(), serde_json::Value::Bool(self.word_wrap));
        obj.insert(
            "autoClosePairs".into(),
            serde_json::Value::Bool(self.auto_close_pairs),
        );
        obj.insert(
            "autoIndent".into(),
            serde_json::Value::Bool(self.auto_indent),
        );
        obj.insert(
            "formatOnSave".into(),
            serde_json::Value::Bool(self.format_on_save),
        );
        obj.insert(
            "autoSave".into(),
            serde_json::Value::String(self.auto_save.key().into()),
        );
        obj.insert(
            "autoSaveDelay".into(),
            serde_json::Value::from(self.auto_save_delay),
        );
        obj.insert(
            "prettierEnabled".into(),
            serde_json::Value::Bool(self.prettier_enabled),
        );
        obj.insert(
            "inlayHints".into(),
            serde_json::Value::Bool(self.inlay_hints),
        );
        obj.insert(
            "occurrencesHighlight".into(),
            serde_json::Value::Bool(self.occurrences_highlight),
        );
        obj.insert(
            "stickyScroll".into(),
            serde_json::Value::Bool(self.sticky_scroll),
        );
        obj.insert(
            "bracketMatching".into(),
            serde_json::Value::Bool(self.bracket_matching),
        );
        obj.insert(
            "indentGuides".into(),
            serde_json::Value::Bool(self.indent_guides),
        );
        obj.insert("showMinimap".into(), serde_json::Value::Bool(self.minimap));
        obj.insert(
            "bracketPairColorization".into(),
            serde_json::Value::Bool(self.bracket_pair_colors),
        );
        obj.insert("gitBlame".into(), serde_json::Value::Bool(self.git_blame));
        obj.insert("codeLens".into(), serde_json::Value::Bool(self.code_lens));
        obj.insert(
            "linkedTagRename".into(),
            serde_json::Value::Bool(self.linked_tag_rename),
        );
        obj.insert(
            "pathCompletion".into(),
            serde_json::Value::Bool(self.path_completion),
        );
        obj.insert(
            "todoHighlight".into(),
            serde_json::Value::Bool(self.todo_highlight),
        );
        obj.insert(
            "colorSwatches".into(),
            serde_json::Value::Bool(self.color_swatches),
        );
        obj.insert(
            "inlineDiagnostics".into(),
            serde_json::Value::String(self.inline_diagnostics.key().into()),
        );
        obj.insert(
            "localHistory".into(),
            serde_json::Value::Bool(self.local_history),
        );
        obj.insert(
            "editorConfig".into(),
            serde_json::Value::Bool(self.editor_config),
        );
        obj.insert(
            "smoothScrolling".into(),
            serde_json::Value::Bool(self.smooth_scrolling),
        );
        obj.insert(
            "animations".into(),
            serde_json::Value::Bool(self.animations),
        );
        obj.insert(
            "parseLimitKb".into(),
            serde_json::Value::Number(self.parse_limit_kb.into()),
        );
        if let Some(name) = &self.color_theme {
            obj.insert("colorTheme".into(), serde_json::Value::String(name.clone()));
        }
        obj.insert(
            "aiEndpoint".into(),
            serde_json::Value::String(self.ai_endpoint.clone()),
        );
        if let Some(model) = &self.ai_model {
            obj.insert("aiModel".into(), serde_json::Value::String(model.clone()));
        }
        if let Some(font) = &self.terminal_symbol_font {
            obj.insert(
                "terminalSymbolFont".into(),
                serde_json::Value::String(font.clone()),
            );
        }
        obj.insert(
            "markdownLoadRemoteImages".into(),
            serde_json::Value::Bool(self.markdown_load_remote_images),
        );
        obj.insert(
            "aiProjectAccess".into(),
            serde_json::Value::String(self.ai_project_access.key().into()),
        );
        obj.insert(
            "aiIncludeOpenFile".into(),
            serde_json::Value::Bool(self.ai_include_open_file),
        );
        obj.insert(
            "aiKeepChats".into(),
            serde_json::Value::Bool(self.ai_keep_chats),
        );
        obj.insert(
            "claudeCodeMode".into(),
            serde_json::Value::String(self.claude_code_mode.clone()),
        );
        obj.insert(
            "claudeCodeEffort".into(),
            serde_json::Value::String(self.claude_code_effort.clone()),
        );
        obj.insert(
            "aiEffort".into(),
            serde_json::Value::String(self.ai_effort.clone()),
        );
        obj.insert(
            "claudeCodeWeb".into(),
            serde_json::Value::Bool(self.claude_code_web),
        );
        obj.insert(
            "claudeCodeAllowSkipQuestions".into(),
            serde_json::Value::Bool(self.claude_code_allow_bypass),
        );
        obj.insert(
            "terminalDefaultProfile".into(),
            serde_json::Value::String(self.default_terminal_profile.setting().to_string()),
        );
        if !self.language_servers.is_empty() {
            let servers: serde_json::Map<String, serde_json::Value> = self
                .language_servers
                .iter()
                .map(|(name, command)| {
                    (
                        name.clone(),
                        serde_json::json!({"command": command.command, "args": command.args}),
                    )
                })
                .collect();
            obj.insert("languageServers".into(), serde_json::Value::Object(servers));
        }
        obj
    }
}

/// Whether the AI Assistant's model may search and read the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiProjectAccess {
    /// Asks once per chat.
    Ask,
    Always,
    Off,
}

impl AiProjectAccess {
    /// Its value in settings.json.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Always => "always",
            Self::Off => "off",
        }
    }

    /// Reads a settings.json value. None leaves the default.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(Self::Ask),
            "always" | "on" | "true" => Some(Self::Always),
            "off" | "never" | "false" => Some(Self::Off),
            _ => None,
        }
    }
}

/// When files save without Ctrl+S.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoSave {
    Off,
    /// `autoSaveDelay` ms after the last edit.
    AfterDelay,
    /// On switching tabs or to another program.
    OnFocusChange,
}

impl AutoSave {
    /// Its value in settings.json.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::AfterDelay => "afterDelay",
            Self::OnFocusChange => "onFocusChange",
        }
    }

    /// Reads a settings.json value; VS Code's `onWindowChange` counts as
    /// `onFocusChange`. None leaves the default.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "none" => Some(Self::Off),
            "afterdelay" | "delay" | "on" | "true" => Some(Self::AfterDelay),
            "onfocuschange" | "onwindowchange" | "focus" => Some(Self::OnFocusChange),
            _ => None,
        }
    }
}

/// Which problems get their message written after their line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineDiagnostics {
    Off,
    Errors,
    ErrorsAndWarnings,
}

impl InlineDiagnostics {
    /// The worst LSP severity that still shows (1 error, 2 warning); 0 for
    /// none.
    pub fn max_severity(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Errors => 1,
            Self::ErrorsAndWarnings => 2,
        }
    }

    /// Its value in settings.json.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Errors => "errors",
            Self::ErrorsAndWarnings => "errorsAndWarnings",
        }
    }

    /// Reads a settings.json value; `true`/`false` style words are accepted
    /// too. None leaves the default.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "false" => Some(Self::Off),
            "errors" | "error" => Some(Self::Errors),
            "errorsandwarnings" | "all" | "on" | "true" => Some(Self::ErrorsAndWarnings),
            _ => None,
        }
    }
}

// Every key `to_object` can write.
const OWN_KEYS: &[&str] = &[
    "fontFamily",
    "fontSize",
    "tabSize",
    "insertSpaces",
    "wordWrap",
    "autoClosePairs",
    "autoIndent",
    "formatOnSave",
    "autoSave",
    "autoSaveDelay",
    "prettierEnabled",
    "inlayHints",
    "occurrencesHighlight",
    "stickyScroll",
    "bracketMatching",
    "indentGuides",
    "showMinimap",
    "bracketPairColorization",
    "gitBlame",
    "codeLens",
    "linkedTagRename",
    "pathCompletion",
    "todoHighlight",
    "colorSwatches",
    "inlineDiagnostics",
    "localHistory",
    "editorConfig",
    "smoothScrolling",
    "animations",
    "parseLimitKb",
    "colorTheme",
    "aiEndpoint",
    "aiModel",
    "markdownLoadRemoteImages",
    "aiProjectAccess",
    "aiIncludeOpenFile",
    "aiKeepChats",
    "claudeCodeMode",
    "claudeCodeEffort",
    "aiEffort",
    "claudeCodeWeb",
    "claudeCodeAllowSkipQuestions",
    "terminalDefaultProfile",
    "terminalSymbolFont",
    "languageServers",
];

/// Parse a CSS-style hex color string like "#1c2b3f" or "1c2b3f" into a Win32
/// COLORREF (0x00BBGGRR).
fn parse_hex_color(hex: &str) -> Option<u32> {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(vars: &[(&str, &str)]) -> Option<PathBuf> {
        own_folder(|name| {
            let (_, value) = vars.iter().find(|(known, _)| *known == name)?;
            Some(OsString::from(value))
        })
    }

    #[test]
    fn a_colour_that_is_none_is_left_out() {
        assert_eq!(parse_hex_color("#1c2b3f"), Some(0x003f_2b1c));
        // Six bytes, but not six digits.
        assert_eq!(parse_hex_color("\u{7ea2}\u{8272}"), None);
        assert_eq!(parse_hex_color("#12345"), None);
    }

    #[cfg(unix)]
    #[test]
    fn lightlines_folder_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let above = std::env::temp_dir().join(format!("lightline-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&above);
        let folder = above.join("config").join("lightline");
        let mode = || std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
        make_private(&folder).unwrap();
        assert_eq!(mode(), 0o700);
        // One that an earlier version made.
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        make_private(&folder).unwrap();
        assert_eq!(mode(), 0o700);
        std::fs::remove_dir_all(&above).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_folder_is_in_appdata() {
        let folder = folder_with(&[("APPDATA", r"C:\Users\me\AppData\Roaming")]);
        assert_eq!(
            folder,
            Some(PathBuf::from(r"C:\Users\me\AppData\Roaming\LightLine"))
        );
        assert_eq!(folder_with(&[]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_folder_is_in_application_support() {
        let folder = folder_with(&[("HOME", "/Users/me")]);
        assert_eq!(
            folder,
            Some("/Users/me/Library/Application Support/LightLine".into())
        );
        assert_eq!(folder_with(&[("HOME", "")]), None);
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn the_folder_follows_xdg() {
        let home = ("HOME", "/home/me");
        let usual = Some(PathBuf::from("/home/me/.config/lightline"));
        assert_eq!(folder_with(&[home]), usual);
        assert_eq!(folder_with(&[home, ("XDG_CONFIG_HOME", "")]), usual);
        assert_eq!(folder_with(&[home, ("XDG_CONFIG_HOME", "conf")]), usual);
        assert_eq!(
            folder_with(&[home, ("XDG_CONFIG_HOME", "/conf")]),
            Some("/conf/lightline".into())
        );
        assert_eq!(folder_with(&[]), None);
    }

    #[test]
    fn default_settings_have_expected_values() {
        let s = Settings::default();
        assert_eq!(s.font_size, 15);
        assert_eq!(s.tab_size, 4);
        assert!(s.auto_close_pairs);
        assert!(s.auto_indent);
        assert!(s.bracket_matching);
        assert!(!s.format_on_save);
        assert_eq!(s.parse_limit_kb, 4096);
        assert_eq!(s.default_terminal_profile, ShellKind::default());
    }

    #[test]
    fn parse_limit_round_trips() {
        let s = Settings {
            parse_limit_kb: 8192,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(loaded.parse_limit_kb, 8192);
    }

    #[test]
    fn format_on_save_round_trips() {
        let s = Settings {
            format_on_save: true,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert!(loaded.format_on_save);
    }

    #[test]
    fn auto_save_round_trips_and_reads_loose_values() {
        assert_eq!(Settings::default().auto_save, AutoSave::Off);
        assert_eq!(Settings::default().auto_save_delay, 1000);
        for mode in [AutoSave::Off, AutoSave::AfterDelay, AutoSave::OnFocusChange] {
            let s = Settings {
                auto_save: mode,
                auto_save_delay: 2500,
                ..Settings::default()
            };
            let loaded = Settings::parse(&s.to_json()).unwrap();
            assert_eq!(loaded.auto_save, mode);
            assert_eq!(loaded.auto_save_delay, 2500);
        }
        let read = |text: &str| Settings::parse(text).unwrap();
        assert_eq!(
            read(r#"{"autoSave": "onWindowChange"}"#).auto_save,
            AutoSave::OnFocusChange
        );
        assert_eq!(read(r#"{"autoSave": "soon"}"#).auto_save, AutoSave::Off);
        assert_eq!(read(r#"{"autoSaveDelay": 5}"#).auto_save_delay, 100);
    }

    #[test]
    fn inline_diagnostics_round_trip_and_read_loose_values() {
        assert_eq!(
            Settings::default().inline_diagnostics,
            InlineDiagnostics::ErrorsAndWarnings
        );
        for mode in [
            InlineDiagnostics::Off,
            InlineDiagnostics::Errors,
            InlineDiagnostics::ErrorsAndWarnings,
        ] {
            let s = Settings {
                inline_diagnostics: mode,
                ..Settings::default()
            };
            assert_eq!(
                Settings::parse(&s.to_json()).unwrap().inline_diagnostics,
                mode
            );
        }
        let read = |text: &str| Settings::parse(text).unwrap().inline_diagnostics;
        assert_eq!(
            read(r#"{"inlineDiagnostics": "Errors"}"#),
            InlineDiagnostics::Errors
        );
        assert_eq!(
            read(r#"{"inlineDiagnostics": "off"}"#),
            InlineDiagnostics::Off
        );
        // Anything else keeps the default.
        assert_eq!(
            read(r#"{"inlineDiagnostics": "loud"}"#),
            InlineDiagnostics::ErrorsAndWarnings
        );
    }

    #[test]
    fn path_completion_is_on_until_turned_off() {
        assert!(Settings::default().path_completion);
        let s = Settings {
            path_completion: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().path_completion);
    }

    #[test]
    fn linked_tag_rename_is_on_until_turned_off() {
        assert!(Settings::default().linked_tag_rename);
        let s = Settings {
            linked_tag_rename: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().linked_tag_rename);
    }

    #[test]
    fn todo_highlight_is_on_until_turned_off() {
        assert!(Settings::default().todo_highlight);
        let s = Settings {
            todo_highlight: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().todo_highlight);
    }

    #[test]
    fn editor_config_is_on_until_turned_off() {
        assert!(Settings::default().editor_config);
        let s = Settings {
            editor_config: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().editor_config);
    }

    #[test]
    fn inlay_hints_are_on_until_turned_off() {
        assert!(Settings::default().inlay_hints);
        let s = Settings {
            inlay_hints: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().inlay_hints);
    }

    #[test]
    fn occurrence_highlights_are_on_until_turned_off() {
        assert!(Settings::default().occurrences_highlight);
        let s = Settings {
            occurrences_highlight: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().occurrences_highlight);
    }

    #[test]
    fn new_editor_features_are_on_until_turned_off() {
        let defaults = Settings::default();
        assert!(!defaults.minimap && defaults.bracket_pair_colors);
        assert!(defaults.git_blame && defaults.code_lens);
        // v0.5.0 saved "minimap": true while it did nothing; that stays off.
        assert!(!Settings::parse(r#"{"minimap": true}"#).unwrap().minimap);
        assert!(Settings::parse(r#"{"showMinimap": true}"#).unwrap().minimap);
        let s = Settings {
            minimap: false,
            bracket_pair_colors: false,
            git_blame: false,
            code_lens: false,
            ..Settings::default()
        };
        let parsed = Settings::parse(&s.to_json()).unwrap();
        assert!(!parsed.minimap && !parsed.bracket_pair_colors);
        assert!(!parsed.git_blame && !parsed.code_lens);
    }

    #[test]
    fn sticky_scroll_is_on_until_turned_off() {
        assert!(Settings::default().sticky_scroll);
        let s = Settings {
            sticky_scroll: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().sticky_scroll);
    }

    #[test]
    fn prettier_is_on_until_turned_off() {
        assert!(Settings::default().prettier_enabled);
        let s = Settings {
            prettier_enabled: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_json()).unwrap().prettier_enabled);
    }

    #[test]
    fn saving_keeps_colors_and_unknown_keys() {
        let existing = r##"{"colors": {"text": "#d8dee9"}, "myKey": 1, "fontSize": 20}"##;
        let s = Settings {
            font_size: 16,
            ..Settings::default()
        };
        let saved: serde_json::Value =
            serde_json::from_str(&s.merged_json(Some(existing)).unwrap()).unwrap();
        assert_eq!(saved["colors"]["text"], "#d8dee9");
        assert_eq!(saved["myKey"], 1);
        assert_eq!(saved["fontSize"], 16);
        assert_eq!(Settings::parse(&saved.to_string()).unwrap().colors.len(), 1);
    }

    #[test]
    fn saving_removes_settings_that_were_unset() {
        let existing = r#"{"colorTheme": "Dracula", "aiModel": "llama3.2:1b"}"#;
        let saved: serde_json::Value =
            serde_json::from_str(&Settings::default().merged_json(Some(existing)).unwrap())
                .unwrap();
        assert!(saved.get("colorTheme").is_none());
        assert!(saved.get("aiModel").is_none());
    }

    #[test]
    fn saving_leaves_a_broken_file_alone() {
        let settings = Settings::default();
        assert!(
            settings
                .merged_json(Some("{ \"fontSize\": 14,, }"))
                .is_err()
        );
        assert!(settings.merged_json(Some("[1, 2]")).is_err());
        assert!(
            settings
                .merged_json(Some(
                    "  
"
                ))
                .is_ok()
        );
        assert!(settings.merged_json(None).is_ok());
    }

    #[test]
    fn color_theme_round_trips() {
        assert!(Settings::default().color_theme.is_none());
        let s = Settings {
            color_theme: Some("Catppuccin Mocha".into()),
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(loaded.color_theme.as_deref(), Some("Catppuccin Mocha"));
    }

    #[test]
    fn ai_settings_round_trip() {
        let defaults = Settings::default();
        assert_eq!(defaults.ai_endpoint, "http://localhost:11434");
        assert!(defaults.ai_model.is_none(), "the assistant starts off");
        let s = Settings {
            ai_endpoint: "http://localhost:1234/v1".into(),
            ai_model: Some("qwen2.5-coder:7b".into()),
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(loaded.ai_endpoint, "http://localhost:1234/v1");
        assert_eq!(loaded.ai_model.as_deref(), Some("qwen2.5-coder:7b"));
    }

    #[test]
    fn markdown_remote_images_setting_round_trips() {
        assert!(!Settings::default().markdown_load_remote_images);
        let s = Settings {
            markdown_load_remote_images: true,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert!(loaded.markdown_load_remote_images);
    }

    #[test]
    fn claude_code_choices_round_trip_and_unknown_ones_are_ignored() {
        let s = Settings::default();
        assert_eq!(s.claude_code_mode, "manual");
        assert!(s.claude_code_effort.is_empty() && !s.claude_code_web);
        let s = Settings {
            claude_code_mode: "plan".into(),
            claude_code_effort: "xhigh".into(),
            claude_code_web: true,
            claude_code_allow_bypass: true,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(
            (
                loaded.claude_code_mode.as_str(),
                loaded.claude_code_effort.as_str()
            ),
            ("plan", "xhigh")
        );
        assert!(loaded.claude_code_web && loaded.claude_code_allow_bypass);
        let odd =
            Settings::parse(r#"{"claudeCodeMode":"yolo","claudeCodeEffort":"huge"}"#).unwrap();
        assert_eq!(odd.claude_code_mode, "manual");
        assert!(odd.claude_code_effort.is_empty());
    }

    #[test]
    fn ai_effort_round_trips_and_an_unknown_one_is_ignored() {
        assert!(Settings::default().ai_effort.is_empty());
        let s = Settings {
            ai_effort: "high".into(),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_json()).unwrap().ai_effort, "high");
        let odd = Settings::parse(r#"{"aiEffort":"huge"}"#).unwrap();
        assert!(odd.ai_effort.is_empty());
    }

    #[test]
    fn ai_keep_chats_round_trips() {
        assert!(Settings::default().ai_keep_chats);
        let s = Settings {
            ai_keep_chats: false,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert!(!loaded.ai_keep_chats);
    }

    #[test]
    fn ai_include_open_file_round_trips() {
        assert!(Settings::default().ai_include_open_file);
        let s = Settings {
            ai_include_open_file: false,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert!(!loaded.ai_include_open_file);
    }

    #[test]
    fn ai_project_access_round_trips() {
        assert_eq!(Settings::default().ai_project_access, AiProjectAccess::Ask);
        for access in [
            AiProjectAccess::Ask,
            AiProjectAccess::Always,
            AiProjectAccess::Off,
        ] {
            let s = Settings {
                ai_project_access: access,
                ..Settings::default()
            };
            assert_eq!(
                Settings::parse(&s.to_json()).unwrap().ai_project_access,
                access
            );
        }
        let loose = Settings::parse(r#"{"aiProjectAccess": "never"}"#).unwrap();
        assert_eq!(loose.ai_project_access, AiProjectAccess::Off);
        let unknown = Settings::parse(r#"{"aiProjectAccess": "maybe"}"#).unwrap();
        assert_eq!(unknown.ai_project_access, AiProjectAccess::Ask);
    }

    #[test]
    fn terminal_profile_round_trips() {
        let s = Settings {
            default_terminal_profile: ShellKind::GitBash,
            ..Settings::default()
        };
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(loaded.default_terminal_profile, ShellKind::GitBash);
    }

    #[test]
    fn language_servers_parse_both_forms_and_round_trip() {
        let json = r#"{
            "languageServers": {
                "lua-language-server": {"command": "C:\\tools\\lua-ls.exe", "args": ["--stdio"]},
                "TOML": "taplo lsp stdio",
                "broken": {"args": ["x"]},
                "empty": "   ",
                "number": 4
            }
        }"#;
        let s = Settings::parse(json).unwrap();
        assert_eq!(
            s.language_servers,
            [
                (
                    "TOML".to_string(),
                    ServerCommand {
                        command: "taplo".into(),
                        args: vec!["lsp".into(), "stdio".into()],
                    }
                ),
                (
                    "lua-language-server".to_string(),
                    ServerCommand {
                        command: r"C:\tools\lua-ls.exe".into(),
                        args: vec!["--stdio".into()],
                    }
                ),
            ]
        );
        let loaded = Settings::parse(&s.to_json()).unwrap();
        assert_eq!(loaded.language_servers, s.language_servers);
        // None set: nothing written.
        assert!(!Settings::default().to_json().contains("languageServers"));
    }

    #[test]
    fn parses_valid_json_settings() {
        let json = r##"{
            "fontFamily": "JetBrains Mono",
            "fontSize": 18,
            "tabSize": 2,
            "autoClosePairs": false,
            "colors": { "editorBg": "#0c1523" }
        }"##;
        let s = Settings::parse(json).unwrap();
        assert_eq!(s.font_family.as_deref(), Some("JetBrains Mono"));
        assert_eq!(s.font_size, 18);
        assert_eq!(s.tab_size, 2);
        assert!(!s.auto_close_pairs);
        assert!(s.auto_indent); // default preserved
        assert_eq!(s.colors.get("editorBg"), Some(&0x23150c));
    }

    #[test]
    fn malformed_json_is_reported() {
        let error = Settings::parse("not json {{{").err().unwrap();
        assert!(error.contains("invalid"));
        // A trailing comma is the usual hand-editing mistake.
        assert!(Settings::parse("{\"formatOnSave\": true,}").is_err());
    }

    #[test]
    fn hex_color_parsing() {
        assert_eq!(parse_hex_color("#ff0000"), Some(0x0000ff));
        assert_eq!(parse_hex_color("00ff00"), Some(0x00ff00));
        assert_eq!(parse_hex_color("#0000ff"), Some(0xff0000));
        assert_eq!(parse_hex_color("nope"), None);
        assert_eq!(parse_hex_color("#fff"), None);
    }

    #[test]
    fn round_trip_serialization() {
        let mut s = Settings {
            font_family: Some("Fira Code".into()),
            ..Settings::default()
        };
        s.font_size = 20;
        let json = s.to_json();
        let loaded = Settings::parse(&json).unwrap();
        assert_eq!(loaded.font_family.as_deref(), Some("Fira Code"));
        assert_eq!(loaded.font_size, 20);
    }
}
