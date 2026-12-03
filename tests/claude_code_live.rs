//! Drives the real `claude` program (Claude Code) through
//! lightline::claude_code. Needs Claude Code installed and signed in, and
//! uses a little of that account's usage, so every test is ignored:
//! `cargo test --test claude_code_live -- --ignored --test-threads=1`.

use lightline::claude_code::{self, Event, Session};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(120);

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lightline-claude-live-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start(dir: &std::path::Path, resume: Option<&str>) -> (Session, Receiver<Event>) {
    let program = claude_code::find_program().expect("claude isn't installed");
    let (tx, rx) = mpsc::channel();
    let session = Session::start(
        &program,
        dir,
        &claude_code::Options {
            model: "haiku".into(),
            resume: resume.map(str::to_string),
            ..Default::default()
        },
        move |event| {
            let _ = tx.send(event);
        },
        |_| {},
    )
    .expect("claude didn't start");
    (session, rx)
}

/// Events up to and including the end of the turn: (session id, words,
/// error).
fn turn(rx: &Receiver<Event>) -> (Option<String>, String, Option<String>) {
    let (mut session, mut words) = (None, String::new());
    loop {
        match rx.recv_timeout(WAIT).expect("no end of turn") {
            Event::Started { session_id, .. } => session = Some(session_id),
            Event::Text(text) => words.push_str(&text),
            Event::TurnEnded { error, .. } => return (session, words, error),
            _ => {}
        }
    }
}

#[test]
#[ignore]
fn check_finds_the_program_signed_in() {
    let status = claude_code::check().expect("check failed");
    assert!(!status.version.is_empty());
    assert!(status.signed_in, "claude isn't signed in");
}

#[test]
#[ignore]
fn the_account_s_models_are_listed() {
    let program = claude_code::find_program().expect("claude isn't installed");
    let models = claude_code::list_models(&program).expect("no models");
    assert!(models.iter().any(|m| m.value == "sonnet"), "{models:?}");
    assert!(models.iter().all(|m| !m.name.is_empty()), "{models:?}");
}

#[test]
#[ignore]
fn answers_stream_and_a_conversation_resumes_after_a_restart() {
    let dir = folder("resume");
    let (session, rx) = start(&dir, None);
    session
        .ask("Remember the word ORCHID. Reply with only: ok")
        .unwrap();
    let (id, words, error) = turn(&rx);
    assert_eq!(error, None);
    assert!(!words.trim().is_empty());
    let id = id.expect("no session id");
    drop(session);

    let (session, rx) = start(&dir, Some(&id));
    session
        .ask("Which word did I ask you to remember? Reply with only that word.")
        .unwrap();
    let (_, words, error) = turn(&rx);
    assert_eq!(error, None);
    assert!(words.to_uppercase().contains("ORCHID"), "{words}");
}

#[test]
#[ignore]
fn an_interrupted_turn_still_ends_and_the_next_question_works() {
    let dir = folder("interrupt");
    let (mut session, rx) = start(&dir, None);
    session
        .ask("Count from 1 to 300, one number per line, nothing else.")
        .unwrap();
    // Interrupt once the answer has started.
    loop {
        if let Event::Text(_) = rx.recv_timeout(WAIT).expect("no answer") {
            break;
        }
    }
    session.interrupt().unwrap();
    let (_, _, _) = turn(&rx);
    session.ask("Reply with only: pong").unwrap();
    let (_, words, error) = turn(&rx);
    assert_eq!(error, None);
    assert!(words.to_lowercase().contains("pong"), "{words}");
}

#[test]
#[ignore]
fn effort_mode_and_default_model_are_accepted_and_the_mode_changes_live() {
    let dir = folder("options");
    let program = claude_code::find_program().expect("claude isn't installed");
    let (tx, rx) = mpsc::channel();
    let mut session = Session::start(
        &program,
        &dir,
        &claude_code::Options {
            model: "default".into(),
            effort: Some("low".into()),
            mode: "plan".into(),
            resume: None,
        },
        move |event| {
            let _ = tx.send(event);
        },
        |_| {},
    )
    .expect("claude didn't start");
    session.set_mode("acceptEdits").unwrap();
    session.ask("Reply with only: pong").unwrap();
    let (_, words, error) = turn(&rx);
    assert_eq!(error, None);
    assert!(words.to_lowercase().contains("pong"), "{words}");
}
