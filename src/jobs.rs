//! Keeps the programs LightLine starts from outliving it. Language servers,
//! the debug adapter, formatters, builds and runs are put in a Windows job
//! that ends them when LightLine exits, however it exits: the job's handle
//! closes with the process, even on a crash or a forced kill. Linux and
//! macOS use process groups, and a script that notices LightLine's end
//! (`unix.rs`).
//!
//! Only what LightLine runs for its own work belongs here: a window it opens
//! for the user (Explorer, a browser) must survive it, so nothing is adopted
//! automatically.
//!
//! A program is adopted just after it starts. Anything it starts in that
//! moment, before adoption, is not covered; what it starts afterwards is.

#[cfg(windows)]
#[path = "jobs/windows.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "jobs/unix.rs"]
mod platform;

use std::io;
use std::process::{Child, Command, ExitStatus, Output};

/// Sets `command` up to run in the background: without a console window on
/// Windows, and on Linux and macOS in a group of its own, so `ProcessTree`
/// can end all of it.
pub fn background(command: &mut Command) -> &mut Command {
    platform::background(command);
    command
}

/// Ends `child`, and whatever it starts from now on, when LightLine ends.
/// Keep the answer until `child` has been waited for: on Linux and macOS its
/// number can mean another program afterwards.
#[must_use]
pub fn adopt(child: &Child) -> Adopted {
    Adopted {
        _until_dropped: platform::adopt(child),
    }
}

/// See `adopt`.
pub struct Adopted {
    _until_dropped: platform::Adopted,
}

/// A started program and everything it starts, ended together by `kill` or
/// when this is dropped. `child.kill()` alone ends only the program itself:
/// for an npm `.cmd` launcher that is `cmd.exe`, and the `node` under it
/// keeps running.
pub struct ProcessTree {
    // Dropped in this order: what is left of the tree is ended first.
    tree: platform::Tree,
    _adopted: Adopted,
}

impl ProcessTree {
    /// Adopts `child` (see `adopt`) and gathers it in a tree of its own.
    pub fn new(child: &Child) -> Self {
        let adopted = adopt(child);
        Self {
            tree: platform::Tree::new(child),
            _adopted: adopted,
        }
    }

    pub fn kill(&self) {
        self.tree.kill();
    }
}

/// `command.output()`, with the program adopted while it runs.
pub fn output(command: &mut Command) -> io::Result<Output> {
    use std::process::Stdio;
    let child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let _adopted = adopt(&child);
    child.wait_with_output()
}

/// `command.status()`, with the program adopted while it runs.
pub fn status(command: &mut Command) -> io::Result<ExitStatus> {
    let mut child = command.spawn()?;
    let _adopted = adopt(&child);
    child.wait()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};
    use std::time::{Duration, Instant};

    #[test]
    fn killing_a_tree_ends_what_its_program_started() {
        // cmd starts ping, the way an npm .cmd launcher starts node. Both
        // hold the output pipe, so it only closes once both have ended.
        #[cfg(windows)]
        let (shell, arguments) = ("cmd", ["/C", "ping -n 30 127.0.0.1"]);
        #[cfg(not(windows))]
        let (shell, arguments) = ("sh", ["-c", "(echo started; sleep 30) & wait"]);
        let mut child = background(Command::new(shell).args(arguments))
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let tree = ProcessTree::new(&child);
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        // The first lines show it is running.
        while line.trim().is_empty() {
            line.clear();
            output.read_line(&mut line).unwrap();
        }
        let started = Instant::now();
        tree.kill();
        let mut rest = Vec::new();
        output.read_to_end(&mut rest).unwrap();
        child.wait().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "what it started outlived its tree"
        );
    }

    /// It is killed while it starts one program after another, each of which
    /// holds the output pipe.
    #[cfg(unix)]
    #[test]
    fn nothing_started_while_a_tree_is_killed_gets_away() {
        for _ in 0..40 {
            let script = "echo started; for n in 1 2 3 4 5 6 7 8 9 10; do sleep 30 & done; wait";
            let mut child = background(Command::new("sh").args(["-c", script]))
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let tree = ProcessTree::new(&child);
            let mut output = BufReader::new(child.stdout.take().unwrap());
            output.read_line(&mut String::new()).unwrap();
            let started = Instant::now();
            tree.kill();
            output.read_to_end(&mut Vec::new()).unwrap();
            child.wait().unwrap();
            assert!(started.elapsed() < Duration::from_secs(20), "one got away");
        }
    }
}
