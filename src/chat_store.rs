//! Earlier AI Assistant chats, kept on this PC only
//! (design/ai-chat-design.html, part 3). Each workspace has a folder under
//! `%APPDATA%\LightLine\chats\`, named by a hash of the workspace's path,
//! holding one JSON file per chat and an `index.json` with each chat's id,
//! title and time, so the list is one small read. The newest MAX_CHATS are
//! kept. Every write is atomic (a temporary file, then a rename), and the
//! whole folder is written by one save at a time.
//!
//! A picture sent with a question is copied into a folder named after the
//! chat (`<id>\`) when the chat is saved, so a reopened chat still has it;
//! the folder goes when the chat does.
//!
//! Nothing here runs at startup: the index is read when the list is opened,
//! and a chat when it's opened; a chat is written when an answer finishes.

use serde_json::{Value, json};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Chats kept per workspace; older ones are deleted.
pub const MAX_CHATS: usize = 50;
/// Pictures read back when a chat is opened, newest first: as many as a
/// follow-up question sends again (ai_chat.rs MAX_HISTORY_IMAGES).
const MAX_LOADED_PICTURES: usize = 8;

/// A chat's file is at most this big: the oldest questions and answers are
/// left out of the file past it.
const MAX_CHAT_BYTES: usize = 2 * 1024 * 1024;

// One save (chat and index) at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// A chat in the list: enough to show it and open it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    /// When it last changed, in milliseconds since 1970.
    pub updated: u64,
    /// It was a Claude Code conversation that can be continued.
    pub claude: bool,
}

/// A step of an answer, as kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StoredStep {
    pub summary: String,
    /// The tool's kind: "search", "read", "list", "problems", "change" or
    /// "other".
    pub kind: String,
    pub error: bool,
    /// Where in the answer's text it came.
    pub at: usize,
    /// For a read: the file and line it opens.
    pub opened: Option<(PathBuf, usize)>,
    /// A Claude Code step's tool line.
    pub tool: Option<StoredTool>,
}

/// A Claude Code step as a tool line, as kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StoredTool {
    /// The tool as shown ("Read", "Edit", "Run"…), what it was given, and
    /// what came of it.
    pub name: String,
    pub arg: String,
    pub result: String,
    /// An edit: its file, lines added and removed, and the first changed
    /// lines: "-", "+" or "…" (a "… N more lines" line), the line's number,
    /// and its text.
    pub path: Option<PathBuf>,
    pub added: usize,
    pub removed: usize,
    pub diff: Vec<(String, Option<usize>, String)>,
    /// A command: the last lines it printed.
    pub output: Vec<String>,
}

/// A file's chip on a question, as kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StoredChip {
    pub path: PathBuf,
    pub label: String,
    pub warn: bool,
    /// A picture's copy in the chat's folder, by file name. Set by `save`;
    /// on `load`, `path` points at the copy.
    pub stored: Option<String>,
}

/// A question or an answer, as kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StoredEntry {
    /// "user" or "assistant".
    pub role: String,
    /// The question as shown, or the answer.
    pub text: String,
    /// What the model was sent for a question (its code included), so a
    /// reopened chat can go on.
    pub prompt: String,
    pub context: Option<String>,
    pub chips: Vec<StoredChip>,
    pub steps: Vec<StoredStep>,
    /// The model that answered.
    pub model: String,
    pub error: Option<String>,
    /// How long the answer took, in milliseconds.
    pub took_ms: Option<u64>,
    /// What the answer cost, in US dollars, when it was paid for (Claude
    /// Code on an API key).
    pub cost_usd: Option<f64>,
    /// Claude Code's task list as the answer left it: each task's state
    /// ("pending", "in_progress" or "completed") and text.
    pub tasks: Vec<(String, String)>,
    /// A question's pictures, read back from the chat's folder by `load`
    /// (not kept in the JSON).
    pub images: Vec<crate::ai::Image>,
}

/// A whole chat.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StoredChat {
    pub id: String,
    pub title: String,
    pub updated: u64,
    pub entries: Vec<StoredEntry>,
    /// Claude Code's conversation, for `--resume`: the folder it ran in
    /// and its session id.
    pub claude_session: Option<(PathBuf, String)>,
}

/// The folder for `workspace`'s chats (or for chats with no folder open),
/// under `base` (`%APPDATA%\LightLine\chats`).
pub fn workspace_dir(base: &Path, workspace: Option<&Path>) -> PathBuf {
    match workspace {
        Some(root) => {
            let key = root.to_string_lossy();
            // One folder on Windows, however it's written.
            #[cfg(windows)]
            let key = key.replace('/', "\\").to_lowercase();
            let key = key.trim_end_matches(std::path::MAIN_SEPARATOR);
            base.join(format!("{:016x}", fnv1a(key.as_bytes())))
        }
        None => base.join("no-folder"),
    }
}

/// `%APPDATA%\LightLine\chats`.
pub fn base_dir() -> Option<PathBuf> {
    Some(crate::settings::Settings::settings_dir()?.join("chats"))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// A chat's title: its first question's first line, at most 80 characters.
pub fn title_for(question: &str) -> String {
    let line = question
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty());
    let line = line.unwrap_or("Chat");
    if line.chars().count() > 80 {
        let cut: String = line.chars().take(79).collect();
        format!("{}\u{2026}", cut.trim_end())
    } else {
        line.to_string()
    }
}

// Only ids LightLine made (digits) name files, so an index entry can't
// point outside the folder.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_digit())
}

/// The chats in `dir`, newest first. A missing or unreadable index is an
/// empty list.
pub fn list(dir: &Path) -> Vec<ChatSummary> {
    let Ok(text) = fs::read_to_string(dir.join("index.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let mut chats: Vec<ChatSummary> = value
        .get("chats")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_str()?.to_string();
                    valid_id(&id).then(|| ChatSummary {
                        id,
                        title: item
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Chat")
                            .to_string(),
                        updated: item.get("updated").and_then(Value::as_u64).unwrap_or(0),
                        claude: item.get("claude").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
    chats
}

/// Chat `id` from `dir`; None when it's gone or unreadable.
pub fn load(dir: &Path, id: &str) -> Option<StoredChat> {
    if !valid_id(id) {
        return None;
    }
    let text = fs::read_to_string(dir.join(format!("{id}.json"))).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let mut chat = chat_from_value(&value, id);
    let pictures = dir.join(id);
    // Claude Code reads a picture from its file, so only other chats need
    // the pictures themselves.
    let mut left = if chat.claude_session.is_some() {
        0
    } else {
        MAX_LOADED_PICTURES
    };
    for entry in chat.entries.iter_mut().rev() {
        for chip in &mut entry.chips {
            let Some(name) = chip
                .stored
                .as_deref()
                .filter(|name| valid_picture_name(name))
            else {
                continue;
            };
            chip.path = pictures.join(name);
        }
        let paths: Vec<PathBuf> = entry
            .chips
            .iter()
            .filter(|chip| !chip.warn && chip.stored.as_deref().is_some_and(valid_picture_name))
            .map(|chip| chip.path.clone())
            .collect();
        if entry.role == "user" && paths.len() <= left {
            entry.images = paths
                .iter()
                .filter_map(|path| fs::read(path).ok())
                .filter(|bytes| bytes.len() <= crate::ai::MAX_IMAGE_BYTES)
                .filter_map(crate::ai::Image::from_bytes)
                .collect();
            left -= paths.len();
        }
    }
    Some(chat)
}

/// The name a picture's copy gets: from its path, size and time, so the
/// same picture is copied once however often the chat is saved.
fn picture_name(path: &Path, meta: &fs::Metadata) -> Option<String> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos());
    // FNV-1a: stable across runs and versions, unlike DefaultHasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let key = format!("{}|{}|{modified}", path.to_string_lossy(), meta.len());
    for byte in key.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    Some(format!("{hash:016x}.{extension}"))
}

/// A name `picture_name` gives: never a path out of the chat's folder.
fn valid_picture_name(name: &str) -> bool {
    let Some((stem, extension)) = name.split_once('.') else {
        return false;
    };
    stem.len() == 16
        && stem.bytes().all(|byte| byte.is_ascii_hexdigit())
        && matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "webp")
}

/// Copies each picture chip's file into `folder` (once) and names the copy
/// on the chip.
fn store_pictures(folder: &Path, chat: &mut StoredChat) {
    for chip in chat.entries.iter_mut().flat_map(|entry| &mut entry.chips) {
        if chip.warn {
            continue;
        }
        // Already a copy: a reopened chat's chip.
        if chip.path.parent() == Some(folder)
            && let Some(name) = chip
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            && valid_picture_name(&name)
        {
            chip.stored = Some(name);
            continue;
        }
        let Ok(meta) = fs::metadata(&chip.path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > crate::ai::MAX_IMAGE_BYTES as u64 {
            continue;
        }
        let Some(name) = picture_name(&chip.path, &meta) else {
            continue;
        };
        let copy = folder.join(&name);
        if !copy.exists() {
            let temporary = copy.with_extension(format!("{}.tmp", std::process::id()));
            let copied = fs::create_dir_all(folder)
                .and_then(|()| fs::copy(&chip.path, &temporary))
                .and_then(|_| fs::rename(&temporary, &copy));
            if copied.is_err() {
                let _ = fs::remove_file(&temporary);
                continue;
            }
        }
        chip.stored = Some(name);
    }
}

/// Writes `chat` to `dir` and puts it first in the index; past MAX_CHATS,
/// the oldest are deleted.
pub fn save(dir: &Path, chat: &StoredChat) -> io::Result<()> {
    if !valid_id(&chat.id) {
        return Err(io::Error::other("not a chat id"));
    }
    let _writing = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    fs::create_dir_all(dir)?;
    let mut chat = chat.clone();
    let pictures = dir.join(&chat.id);
    store_pictures(&pictures, &mut chat);
    let chat = &chat;
    let mut value = chat_to_value(chat);
    let mut text = serde_json::to_string(&value).map_err(io::Error::other)?;
    // Too big: the oldest questions and answers go first.
    while text.len() > MAX_CHAT_BYTES {
        let Some(entries) = value.get_mut("entries").and_then(Value::as_array_mut) else {
            break;
        };
        if entries.len() <= 2 {
            break;
        }
        entries.drain(..2);
        text = serde_json::to_string(&value).map_err(io::Error::other)?;
    }
    write_atomic(&dir.join(format!("{}.json", chat.id)), &text)?;
    // Copies no chip names any more: their questions were left out for
    // size. An empty folder goes too.
    let named: std::collections::HashSet<&str> = value["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["chips"].as_array().into_iter().flatten())
        .filter_map(|chip| chip["stored"].as_str())
        .collect();
    if let Ok(files) = fs::read_dir(&pictures) {
        for file in files.flatten() {
            if !named.contains(file.file_name().to_string_lossy().as_ref()) {
                let _ = fs::remove_file(file.path());
            }
        }
        let _ = fs::remove_dir(&pictures);
    }

    let mut chats = list(dir);
    chats.retain(|summary| summary.id != chat.id);
    chats.insert(
        0,
        ChatSummary {
            id: chat.id.clone(),
            title: chat.title.clone(),
            updated: chat.updated,
            claude: chat.claude_session.is_some(),
        },
    );
    chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
    for old in chats.split_off(MAX_CHATS.min(chats.len())) {
        let _ = fs::remove_file(dir.join(format!("{}.json", old.id)));
        let _ = fs::remove_dir_all(dir.join(&old.id));
    }
    write_index(dir, &chats)
}

/// Takes chat `id` out of `dir`.
pub fn delete(dir: &Path, id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Ok(());
    }
    let _writing = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut chats = list(dir);
    chats.retain(|summary| summary.id != id);
    match fs::remove_file(dir.join(format!("{id}.json"))) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let _ = fs::remove_dir_all(dir.join(id));
    write_index(dir, &chats)
}

/// Deletes every kept chat, of every workspace.
pub fn delete_all(base: &Path) -> io::Result<()> {
    let _writing = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match fs::remove_dir_all(base) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn write_index(dir: &Path, chats: &[ChatSummary]) -> io::Result<()> {
    let value = json!({
        "format": 1,
        "chats": chats.iter().map(|chat| json!({
            "id": chat.id,
            "title": chat.title,
            "updated": chat.updated,
            "claude": chat.claude,
        })).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&value).map_err(io::Error::other)?;
    write_atomic(&dir.join("index.json"), &text)
}

fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

fn chat_to_value(chat: &StoredChat) -> Value {
    json!({
        "format": 1,
        "title": chat.title,
        "updated": chat.updated,
        "claudeSession": chat.claude_session.as_ref().map(|(folder, id)| json!({
            "folder": folder.to_string_lossy(),
            "id": id,
        })),
        "entries": chat.entries.iter().map(|entry| json!({
            "role": entry.role,
            "text": entry.text,
            "prompt": entry.prompt,
            "context": entry.context,
            "chips": entry.chips.iter().map(|chip| json!({
                "path": chip.path.to_string_lossy(),
                "label": chip.label,
                "warn": chip.warn,
                "stored": chip.stored,
            })).collect::<Vec<_>>(),
            "steps": entry.steps.iter().map(|step| json!({
                "summary": step.summary,
                "kind": step.kind,
                "error": step.error,
                "at": step.at,
                "opened": step.opened.as_ref().map(|(path, line)| json!([path.to_string_lossy(), line])),
                "tool": step.tool.as_ref().map(|tool| json!({
                    "name": tool.name,
                    "arg": tool.arg,
                    "result": tool.result,
                    "path": tool.path.as_ref().map(|path| path.to_string_lossy()),
                    "added": tool.added,
                    "removed": tool.removed,
                    "diff": tool.diff.iter().map(|(mark, number, text)| json!([mark, number, text])).collect::<Vec<_>>(),
                    "output": tool.output,
                })),
            })).collect::<Vec<_>>(),
            "model": entry.model,
            "error": entry.error,
            "tookMs": entry.took_ms,
            "costUsd": entry.cost_usd,
            "tasks": entry.tasks.iter().map(|(state, text)| json!([state, text])).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn chat_from_value(value: &Value, id: &str) -> StoredChat {
    let text = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let entries = value
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    matches!(
                        item.get("role").and_then(Value::as_str),
                        Some("user" | "assistant")
                    )
                })
                .map(|item| StoredEntry {
                    role: text(item, "role"),
                    text: text(item, "text"),
                    prompt: text(item, "prompt"),
                    context: item
                        .get("context")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    chips: item
                        .get("chips")
                        .and_then(Value::as_array)
                        .map(|chips| {
                            chips
                                .iter()
                                .map(|chip| StoredChip {
                                    path: PathBuf::from(text(chip, "path")),
                                    label: text(chip, "label"),
                                    warn: chip
                                        .get("warn")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    stored: chip
                                        .get("stored")
                                        .and_then(Value::as_str)
                                        .map(str::to_string),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    steps: item
                        .get("steps")
                        .and_then(Value::as_array)
                        .map(|steps| {
                            steps
                                .iter()
                                .map(|step| StoredStep {
                                    summary: text(step, "summary"),
                                    kind: text(step, "kind"),
                                    error: step
                                        .get("error")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    at: step.get("at").and_then(Value::as_u64).unwrap_or(0)
                                        as usize,
                                    opened: step.get("opened").and_then(Value::as_array).and_then(
                                        |pair| {
                                            Some((
                                                PathBuf::from(pair.first()?.as_str()?),
                                                pair.get(1)?.as_u64()? as usize,
                                            ))
                                        },
                                    ),
                                    tool: step
                                        .get("tool")
                                        .filter(|tool| tool.is_object())
                                        .map(|tool| tool_from_value(tool, &text)),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    model: text(item, "model"),
                    error: item
                        .get("error")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    took_ms: item.get("tookMs").and_then(Value::as_u64),
                    cost_usd: item.get("costUsd").and_then(Value::as_f64),
                    tasks: item
                        .get("tasks")
                        .and_then(Value::as_array)
                        .map(|tasks| {
                            tasks
                                .iter()
                                .filter_map(|task| {
                                    let pair = task.as_array()?;
                                    Some((
                                        pair.first()?.as_str()?.to_string(),
                                        pair.get(1)?.as_str()?.to_string(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    images: Vec::new(),
                })
                .collect()
        })
        .unwrap_or_default();
    StoredChat {
        id: id.to_string(),
        title: value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Chat")
            .to_string(),
        updated: value.get("updated").and_then(Value::as_u64).unwrap_or(0),
        entries,
        claude_session: value.get("claudeSession").and_then(|session| {
            let folder = session.get("folder")?.as_str().filter(|f| !f.is_empty())?;
            let id = session.get("id")?.as_str().filter(|id| !id.is_empty())?;
            Some((PathBuf::from(folder), id.to_string()))
        }),
    }
}

fn tool_from_value(tool: &Value, text: &dyn Fn(&Value, &str) -> String) -> StoredTool {
    let count = |key: &str| tool.get(key).and_then(Value::as_u64).unwrap_or(0) as usize;
    let lines = |key: &str| tool.get(key).and_then(Value::as_array);
    StoredTool {
        name: text(tool, "name"),
        arg: text(tool, "arg"),
        result: text(tool, "result"),
        path: tool
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
        added: count("added"),
        removed: count("removed"),
        diff: lines("diff")
            .map(|lines| {
                lines
                    .iter()
                    .filter_map(|line| {
                        let line = line.as_array()?;
                        Some((
                            line.first()?.as_str()?.to_string(),
                            line.get(1)?.as_u64().map(|number| number as usize),
                            line.get(2)?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        output: lines("output")
            .map(|lines| {
                lines
                    .iter()
                    .filter_map(|line| Some(line.as_str()?.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lightline-chats-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_chat_keeps_its_pictures_until_it_is_deleted() {
        let dir = folder("pictures");
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        let png = source.join("shot.png");
        let bytes = b"\x89PNG\r\n\x1a\nnot really a picture".to_vec();
        fs::write(&png, &bytes).unwrap();
        let mut kept = chat(7, "Why is it cut off?");
        kept.entries[0].chips.push(StoredChip {
            path: png.clone(),
            label: "shot.png \u{b7} picture, 1 KB".into(),
            warn: false,
            stored: None,
        });
        save(&dir, &kept).unwrap();
        // The original can go: the chat has its own copy.
        fs::remove_file(&png).unwrap();

        let opened = load(&dir, "7").unwrap();
        let chip = &opened.entries[0].chips[1];
        let name = chip.stored.clone().unwrap();
        assert!(valid_picture_name(&name));
        assert_eq!(chip.path, dir.join("7").join(&name));
        assert_eq!(fs::read(&chip.path).unwrap(), bytes);
        assert_eq!(opened.entries[0].images.len(), 1);
        // The text file's chip is left alone.
        assert_eq!(opened.entries[0].chips[0].stored, None);

        // Saving the reopened chat keeps the one copy.
        save(&dir, &opened).unwrap();
        assert_eq!(fs::read_dir(dir.join("7")).unwrap().count(), 1);

        // A Claude Code chat reads its pictures from the files, not back.
        let mut claude = opened.clone();
        claude.claude_session = Some((dir.clone(), "s".into()));
        save(&dir, &claude).unwrap();
        assert!(load(&dir, "7").unwrap().entries[0].images.is_empty());

        delete(&dir, "7").unwrap();
        assert!(!dir.join("7").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stored_picture_name_cannot_leave_the_chat_s_folder() {
        assert!(valid_picture_name("0123456789abcdef.png"));
        assert!(!valid_picture_name("..\\..\\secret.png"));
        assert!(!valid_picture_name("0123456789abcdef.exe"));
        assert!(!valid_picture_name("0123456789abcdef"));
    }

    fn chat(id: u64, title: &str) -> StoredChat {
        StoredChat {
            id: id.to_string(),
            title: title.into(),
            updated: id,
            entries: vec![
                StoredEntry {
                    role: "user".into(),
                    text: title.into(),
                    prompt: format!("{title}\n\nFile src/a.rs:\n```rust\nfn a() {{}}\n```"),
                    chips: vec![StoredChip {
                        path: PathBuf::from("D:\\ws\\src\\a.rs"),
                        label: "a.rs \u{b7} 1 line".into(),
                        warn: false,
                        stored: None,
                    }],
                    ..Default::default()
                },
                StoredEntry {
                    role: "assistant".into(),
                    text: "Let me look.\n\nIt returns NaN.".into(),
                    steps: vec![
                        StoredStep {
                            summary: "Read src/a.rs \u{b7} 1 line".into(),
                            kind: "read".into(),
                            error: false,
                            at: 12,
                            opened: Some((PathBuf::from("D:\\ws\\src\\a.rs"), 1)),
                            tool: None,
                        },
                        StoredStep {
                            summary: "Changed src/a.rs".into(),
                            kind: "change".into(),
                            at: 12,
                            tool: Some(StoredTool {
                                name: "Edit".into(),
                                arg: "src/a.rs".into(),
                                result: "+1 \u{2212}1".into(),
                                path: Some(PathBuf::from("D:\\ws\\src\\a.rs")),
                                added: 1,
                                removed: 1,
                                diff: vec![
                                    ("-".into(), Some(1), "fn a() {}".into()),
                                    ("+".into(), Some(1), "fn a() -> f64 { 0.0 }".into()),
                                ],
                                output: Vec::new(),
                            }),
                            ..Default::default()
                        },
                    ],
                    model: "claude-opus-5-5".into(),
                    took_ms: Some(1400),
                    cost_usd: Some(0.0042),
                    tasks: vec![
                        ("completed".into(), "Read a.rs".into()),
                        ("in_progress".into(), "Fix a".into()),
                    ],
                    ..Default::default()
                },
            ],
            claude_session: None,
        }
    }

    #[test]
    fn a_chat_is_saved_listed_and_loaded_back() {
        let dir = folder("round-trip");
        save(&dir, &chat(100, "First")).unwrap();
        save(&dir, &chat(200, "Second")).unwrap();
        let listed = list(&dir);
        assert_eq!(
            listed.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
            ["Second", "First"]
        );
        assert_eq!(load(&dir, "100"), Some(chat(100, "First")));
        // Saving it again moves it to the top, once.
        let mut again = chat(100, "First");
        again.updated = 300;
        save(&dir, &again).unwrap();
        assert_eq!(list(&dir)[0].id, "100");
        assert_eq!(list(&dir).len(), 2);
        delete(&dir, "100").unwrap();
        assert_eq!(list(&dir).len(), 1);
        assert_eq!(load(&dir, "100"), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_claude_code_conversation_is_kept_for_resume() {
        let dir = folder("claude");
        let mut claude = chat(100, "Fix calc.js");
        claude.claude_session = Some((PathBuf::from("D:\\ws"), "8063-96e1".into()));
        save(&dir, &claude).unwrap();
        save(&dir, &chat(200, "Plain")).unwrap();
        assert_eq!(load(&dir, "100"), Some(claude));
        let claude_flags: Vec<_> = list(&dir)
            .iter()
            .map(|c| (c.id.clone(), c.claude))
            .collect();
        assert_eq!(claude_flags, [("200".into(), false), ("100".into(), true)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn chats_kept_before_claude_sessions_still_load() {
        let dir = folder("old-format");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("index.json"),
            r#"{"format":1,"chats":[{"id":"7","title":"Old","updated":7}]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("7.json"),
            r#"{"format":1,"title":"Old","updated":7,"entries":[{"role":"user","text":"hi"}]}"#,
        )
        .unwrap();
        assert!(!list(&dir)[0].claude);
        let old = load(&dir, "7").unwrap();
        assert_eq!(old.claude_session, None);
        assert_eq!(old.entries.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_newest_chats_are_kept() {
        let dir = folder("limit");
        for id in 1..=(MAX_CHATS as u64 + 3) {
            save(&dir, &chat(id, "Chat")).unwrap();
        }
        let listed = list(&dir);
        assert_eq!(listed.len(), MAX_CHATS);
        assert_eq!(listed.last().unwrap().id, "4");
        assert!(!dir.join("3.json").exists());
        assert!(dir.join("4.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ids_never_name_a_file_outside_the_folder() {
        let dir = folder("ids");
        assert_eq!(load(&dir, "..\\..\\settings"), None);
        assert!(save(&dir, &chat(1, "x")).is_ok());
        let mut bad = chat(1, "x");
        bad.id = "../x".into();
        assert!(save(&dir, &bad).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn folders_that_differ_in_case_are_different_workspaces() {
        let dir = |workspace: &str| workspace_dir(Path::new("/chats"), Some(Path::new(workspace)));
        assert_eq!(dir("/projects/app"), dir("/projects/app/"));
        assert_ne!(dir("/projects/app"), dir("/projects/App"));
    }

    #[cfg(windows)]
    #[test]
    fn each_workspace_has_its_own_folder() {
        let base = Path::new("C:\\chats");
        let a = workspace_dir(base, Some(Path::new("D:\\Projects\\App")));
        assert_eq!(
            a,
            workspace_dir(base, Some(Path::new("d:\\projects\\app\\")))
        );
        assert_ne!(
            a,
            workspace_dir(base, Some(Path::new("D:\\Projects\\Other")))
        );
        assert_eq!(workspace_dir(base, None), base.join("no-folder"));
    }

    #[test]
    fn titles_come_from_the_first_question() {
        assert_eq!(
            title_for("\n  What does mean() do?\nMore"),
            "What does mean() do?"
        );
        assert_eq!(title_for(""), "Chat");
        let long = "x".repeat(100);
        assert_eq!(title_for(&long).chars().count(), 80);
    }

    #[test]
    fn deleting_everything_is_fine_when_nothing_is_there() {
        let base = folder("all");
        assert!(delete_all(&base).is_ok());
        save(&workspace_dir(&base, None), &chat(5, "x")).unwrap();
        delete_all(&base).unwrap();
        assert!(!base.exists());
    }
}
