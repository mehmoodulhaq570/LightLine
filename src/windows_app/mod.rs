mod accessibility;
mod ai_attach;
mod ai_chat;
mod ai_composer;
mod ai_edits;
mod ai_history;
mod ai_project;
mod ai_provider;
mod ai_select;
mod app;
mod ask;
mod auto_save;
mod background_save;
mod binary_view;
mod blame;
mod bracket_colors;
mod builtin_icons;
mod claude_code_ask;
mod claude_code_chat;
mod claude_code_input;
mod code_actions;
mod codelens;
mod column_select;
mod comment;
mod crash;
mod debug_panel;
mod dialog;
mod editor_context;
mod events;
mod extensions_panel;
mod find_widget;
mod frame;
mod git;
mod git_history;
mod goto_line;
mod hscroll;
mod image_view;
mod keybindings;
mod keys;
mod local_history;
mod markdown_view;
mod menu_bar;
mod merge_conflict;
mod more_menu;
mod motion;
mod platform;
mod rename;
mod replace_in_files;
mod timers;
mod workspace_edit;
mod wrap;
use ask::{AfterSave, Ask, Then};
use code_actions::{CodeActionMenu, CodeActionRequest};
use frame::{Frame, UpdateArea};
use keys::*;
use platform::{
    ALL_FILES, AppIcon, Canvas, Cursor, Dc, Face, FileFilter, FontHandle, GdiCanvas, MenuItem,
    MenuPlace, Picture, SentPicture, Waker, Win, default_code_family, family_installed,
    font_metrics, free_font, installed_families, make_font, measuring, smooth_pill, smooth_radio,
    svg_fonts, usable, warm_font_fallback,
};
mod debug_console;
mod editor_config;
mod hot;
mod indent;
mod inlay;
mod inline_diagnostics;
mod language_tools;
mod linked_tag;
mod occurrences;
mod path_complete;
#[cfg(debug_assertions)]
mod screenshot;
mod scroll_blit;
mod snippet;
mod snippet_packs;
mod sticky;
mod tab_drag;
mod todo_highlight;
mod updates;
use debug_console::DebugConsole;
use hot::{Hot, hover_fill};
use inlay::{INLAY_TIMER, InlayHintAt, InlayRequest};
use occurrences::{OCCURRENCE_TIMER, Occurrences};
use snippet::SnippetSession;
mod minimap;
mod multi_cursor;
mod problems;
mod signature;
use signature::{SignatureCard, SignatureRequest};
mod symbols;
use markdown_view::{MARKDOWN_TIMER, MarkdownPreview};
use rename::{RenameBox, RenameRequest};
use symbols::{FileSymbols, OutlineSymbols, SymbolsRequest, WorkspaceSearch};
mod panels;
mod run_choice;
mod run_config_panel;
mod run_config_ui;
mod run_language;
mod search_options;
mod server_health;
mod server_setup;
mod session;
mod settings_panel;
mod terminal;
mod workspace;
use app::{
    App, Closing, EditorView, ExplorerEntry, ExplorerInputState, ExplorerRow, Extension,
    ExtensionInstallKind, ExtensionsFilter, FileAction, GhostText, GitAction, SideView, Tab,
    TerminalPane, TerminalTab, WATCHER_EVENT_MESSAGE, WORKER_EVENT_MESSAGE, WorkerMessage,
    is_c_family_path, is_cpp_path,
};
use auto_save::AutoSaveReason;
use debug_panel::{DebugButton, DebugHot};
use editor_context::{EditorContextDiagnostic, EditorContextMenu};
use extensions_panel::{ExtensionsButton, ExtensionsHot};
use git::{GitButton, GitHot};
use menu_bar::MenuBar;
use more_menu::{DebugMenu, GitMenu, MoreMenu};
use settings_panel::SettingsHot;
use terminal::TerminalHot;
mod debugger;
use debugger::{DEBUG_EVENT_MESSAGE, DebugConfig};
mod input;
mod language;
use ai_chat::{AI_EVENT_MESSAGE, AiChat, AiTask};
use language::LSP_EVENT_MESSAGE;
use terminal::TERMINAL_EVENT_MESSAGE;
mod render;
use render::{CaretFrame, WelcomeAction};
mod window;
pub use window::run;

mod color_theme_adapter;
mod icons;
mod own_icons;
mod theme;
mod theme_picker;
use theme::{Theme, label_on, themed, ui};

use icons::{AppIcons, DebugGlyph, GenericIcon, IconSet};
use lightline::debug::{
    Command as DebugCommand, DebugClient, Event as DebugEvent, Scope as DebugScope,
    StackFrame as DebugFrame, Variable as DebugVariable,
};
use lightline::document::{Document, Pos};
use lightline::geometry::{Point, Rect, Size};
use lightline::lsp::{
    self, Client as LspClient, CompletionItem as LspCompletionItem, Diagnostic as LspDiagnostic,
    Event as LspEvent, Language as LspLanguage,
};
use lightline::syntax::{Color, Syntax};
use lightline::terminal::{
    Cell, Color as TermColor, Key as TermKey, LaunchRequest, MAX_DRAIN_EVENTS,
    Modifiers as TermModifiers, SessionId, SessionKind, SessionStatus, ShellKind, Snapshot,
    TerminalService, TerminalSize,
};
use lightline::text_search::{Matcher, SearchOptions};
pub use lightline::workflow::{
    self, Change, CommitEntry, DiffHunk, DiffRow, DiffScope, GutterDiff, RepoState, SearchHit,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_BREAK_EVENT, CTRL_C_EVENT, GetConsoleWindow,
    SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
// The keyboard and mouse services below are window services (Step 2.4);
// key codes are LightLine's own (`keys.rs`).
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VK_TO_VSC,
    MapVirtualKeyExW, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    ToUnicodeEx, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Compact workbench proportions, as VS Code's (design/layout-smooth-design.html):
// a 35 px title bar and tab strip, 22 px breadcrumbs and status bar, a 48 px
// activity rail, flat panels meeting at 1 px lines. The activity bar carries
// only icons; the Explorer owns the readable labels and project hierarchy.
const RAIL: i32 = 48;
const SIDEBAR: i32 = 286;
const WORKBENCH_HEADER: i32 = 35;
// Editor gutter lanes, from left to right: folding, breakpoints, line numbers.
// Keeping these positions shared also keeps pointer hit-testing aligned with
// the painted controls at every DPI scale.
const GUTTER: i32 = 62;
const GUTTER_FOLD_LANE: i32 = 18;
const GUTTER_FOLD_CENTER: i32 = 9;
const GUTTER_BREAKPOINT_CENTER: i32 = 25;
const GUTTER_NUMBER_RIGHT_INSET: i32 = 6;
const TOP: i32 = 5;
const STATUS: i32 = 22;
const PAD: i32 = 10;
// The editor's vertical scrollbar, down the right edge of each code pane.
const SCROLLBAR: i32 = 14;
const TAB_HEIGHT: i32 = 35;
const BREADCRUMB_HEIGHT: i32 = 22;
const TAB_WIDTH: i32 = 180;
const EXPLORER_ROW: i32 = 22;
// Where the Explorer's rows start, in the side panel's coordinates: under its
// 40 px header (35 shown, see SIDE_SHIFT) and the 24 px workspace row.
const EXPLORER_TOP: i32 = 65;
// The side panels lay out a 40 px header; the panel is drawn (and clicked)
// this much higher, so the header shows 35 px, level with the tab strip.
const SIDE_SHIFT: i32 = 5;
// The rail's ☰ (toggle the side panel) sits in the top row, where the
// Welcome page's rail has Home, so the icons below line up on both.
const RAIL_MENU_ROW: i32 = 0;
const RAIL_FIRST_ROW: i32 = RAIL_MENU_ROW + RAIL_ROW;
const RAIL_ROW: i32 = 48;
// Height of the AI Assistant panel's header (title and close button).
const AI_HEADER: i32 = 35;
// The AI Assistant panel's width until it's dragged, and the least it can be
// dragged to (96-dpi pixels).
const AI_WIDTH: i32 = 420;
const AI_MIN_WIDTH: i32 = 300;
// The 1 px line between the side panel, editor and terminal; they meet flat,
// with square corners.
const CARD_GAP: i32 = 1;
/// Corners of rows and of popups, as `rounded_fill` takes them: 4 and 8 px.
const ROW_ROUND: i32 = 8;
const POPUP_ROUND: i32 = 16;
const CARD_RADIUS: i32 = 0;
const TRANSITION_MS: u128 = 150;
// WM_TIMER id for the next session snapshot (see arm_recovery).
const RECOVERY_TIMER: usize = 7;
// WM_TIMER id for the debounced gutter diff (see schedule_gutter_diff).
const GUTTER_DIFF_TIMER: usize = 8;
// WM_TIMER id that repaints once a status message expires (see fresh_status).
const STATUS_TIMER: usize = 9;
// Rows the Quick Open list shows at once; longer lists scroll.
const QUICK_ROWS: usize = 7;
fn scaled(pixels: i32, dpi: u32, zoom: i32) -> i32 {
    ((pixels as i64 * dpi as i64 * zoom as i64 + 4800) / 9600) as i32
}
// Windows' canonicalize() returns the `\\?\` extended-length form; strip it for display.
fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| text.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or(text)
}
// A file's path relative to a repository root. Opened files carry
// canonicalize()'s `\\?\` form while Git reports its root as `C:/...`, so
// both are reduced to the plain form first; names compare case-insensitively
// as a fallback, the way Windows itself resolves them.
fn repo_relative(path: &Path, root: &Path) -> Option<PathBuf> {
    let plain = |p: &Path| PathBuf::from(display_path(p).replace('/', "\\"));
    let (path, root) = (plain(path), plain(root));
    if let Ok(rest) = path.strip_prefix(&root) {
        return Some(rest.to_path_buf());
    }
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let depth = lower(&path)
        .strip_prefix(lower(&root))
        .ok()?
        .components()
        .count();
    let components: Vec<_> = path.components().collect();
    Some(components[components.len() - depth..].iter().collect())
}
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Surface {
    fn new(reference: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(reference);
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(reference, width, height);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

struct Transition {
    previous_frame: Surface,
    started: Instant,
    left: i32,
    top: i32,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
