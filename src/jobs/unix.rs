//! Linux and macOS: process groups. A program started with `background` leads
//! a group of its own, which what it starts belongs to.
//!
//! What must not outlive LightLine is told to a small shell script that waits
//! at a pipe (`watch.sh`): the system closes the pipe when LightLine ends,
//! however it does. Linux alone could end a program with its parent
//! (PR_SET_PDEATHSIG), but only that one program, not what it started, and
//! it counts the thread that started it as the parent.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;

pub(super) fn background(command: &mut Command) {
    // A session of its own is a group of its own too. Without LightLine's
    // terminal, a program that asks a question there fails at once; in a
    // background group it would be stopped and waited for without end.
    // setsid is all that runs between fork and exec, and is safe there.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    };
    if let Some(path) = crate::user_path::for_programs() {
        command.env("PATH", path);
    }
}

/// The watching script, and the sessions it knows of.
struct Watch {
    /// Started with the first program, never at launch.
    script: Option<(Child, ChildStdin)>,
    /// Programs that are running.
    running: Vec<libc::pid_t>,
    /// Programs that ended but left others in their group. The group keeps
    /// the number until it is empty; then it can come to mean another's.
    /// Looked through whenever a program starts or ends here, so what remains
    /// is a group that emptied since, and whose number went to a new group
    /// that its own first program has left as well.
    left: Vec<libc::pid_t>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    script: None,
    running: Vec::new(),
    left: Vec::new(),
});

fn script() -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", include_str!("watch.sh"), "lightline-watch"])
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    background(&mut command);
    command
}

impl Watch {
    /// Forgets the groups that are empty, or another's by now.
    fn forget_empty(&mut self) {
        for ended in std::mem::take(&mut self.left) {
            if was_left(ended) {
                self.left.push(ended);
            } else {
                self.tell('-', ended);
            }
        }
    }

    fn add(&mut self, session: libc::pid_t) {
        self.forget_empty();
        self.running.push(session);
        if !self.tell('+', session) {
            // Not started yet, or someone ended it.
            self.script = start_script();
            for session in self.running.clone() {
                self.tell('+', session);
            }
            for session in self.left.clone() {
                self.tell('+', session);
                self.tell('=', session);
            }
        }
    }

    fn remove(&mut self, session: libc::pid_t) {
        self.running.retain(|&other| other != session);
        self.forget_empty();
        if was_left(session) {
            self.left.push(session);
            self.tell('=', session);
        } else {
            self.tell('-', session);
        }
    }

    fn tell(&mut self, sign: char, session: libc::pid_t) -> bool {
        self.script.as_mut().is_some_and(|(_, input)| {
            input
                .write_all(format!("{sign} {session}\n").as_bytes())
                .is_ok()
        })
    }
}

fn start_script() -> Option<(Child, ChildStdin)> {
    let mut child = script().spawn().ok()?;
    let input = child.stdin.take()?;
    Some((child, input))
}

/// Whether anything is left in the group of the program `session`, which has
/// ended. While there is, the system gives the number to no new program: one
/// that has it leads another group.
fn was_left(session: libc::pid_t) -> bool {
    let there = unsafe { libc::kill(session, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
    !there && unsafe { libc::killpg(session, 0) } == 0
}

/// A program that ends with LightLine, until this is dropped: then it is
/// taken to have ended.
pub(super) struct Adopted(Option<libc::pid_t>);

pub(super) fn adopt(child: &Child) -> Adopted {
    let process = child.id() as libc::pid_t;
    // One that wasn't started with `background` shares LightLine's group.
    let leads_group = unsafe { libc::getpgid(process) } == process;
    if leads_group {
        WATCH.lock().unwrap_or_else(|e| e.into_inner()).add(process);
    }
    Adopted(leads_group.then_some(process))
}

impl Drop for Adopted {
    fn drop(&mut self) {
        if let Some(process) = self.0 {
            WATCH
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(process);
        }
    }
}

/// The group `child` leads, or just `child` if it wasn't started with
/// `background`: its group is then LightLine's own.
pub(super) struct Tree {
    process: libc::pid_t,
    leads_group: bool,
}

impl Tree {
    pub(super) fn new(child: &Child) -> Self {
        let process = child.id() as libc::pid_t;
        // It fails for a program that has ended already (macOS), which may
        // have left others in its group.
        let group = unsafe { libc::getpgid(process) };
        let leads_group = group == process || group == -1;
        Self {
            process,
            leads_group,
        }
    }

    pub(super) fn kill(&self) {
        if !self.leads_group {
            unsafe { libc::kill(self.process, libc::SIGKILL) };
            return;
        }
        // On macOS a program that one of the group is starting at this very
        // moment is missed (Linux doesn't let it start), so the group is
        // killed again until nothing is left in it: a millisecond or two.
        let times = if cfg!(target_os = "macos") { 20 } else { 1 };
        for time in 0..times {
            if time > 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if unsafe { libc::killpg(self.process, libc::SIGKILL) } == -1 {
                return;
            }
        }
    }
}

impl Drop for Tree {
    /// As a Windows job does when it closes. The system keeps a group's
    /// number while anything is left in it. A lone program that was waited
    /// for is gone, and its number may be another's by now.
    fn drop(&mut self) {
        if self.leads_group {
            self.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::time::{Duration, Instant};

    fn running(process: libc::pid_t) -> bool {
        // Whoever adopts orphans here may be slow to collect them.
        let ended = std::fs::read_to_string(format!("/proc/{process}/stat"))
            .is_ok_and(|stat| stat.rsplit(") ").next().is_some_and(|s| s.starts_with('Z')));
        unsafe { libc::kill(process, 0) == 0 && !ended }
    }

    #[test]
    fn what_lightline_started_ends_when_its_pipe_closes() {
        // Two that ignore what they are asked, the second in a group that
        // only Linux finds, and one that LightLine took back.
        let start = |script: &str| {
            let mut child = background_shell(script);
            let mut line = String::new();
            let mut output = BufReader::new(child.stdout.take().unwrap());
            output.read_line(&mut line).unwrap();
            (child, line.trim().parse::<libc::pid_t>().unwrap())
        };
        let (mut stubborn, job) = start("trap '' TERM HUP; set -m; sleep 1000 & echo $!; wait");
        let (mut ended, _) = start("echo 0; exec sleep 1000");
        let mut child = script().spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let (first, second) = (stubborn.id(), ended.id());
        write!(input, "+ {first}\n+ {second}\n- {second}\n").unwrap();
        // One whose group was left behind, and whose number a program has: it
        // is another's.
        let (mut other, _) = start("echo 0; exec sleep 1000");
        write!(input, "+ {0}\n= {0}\n", other.id()).unwrap();
        // As when LightLine ends.
        drop(input);
        child.wait().unwrap();
        stubborn.wait().unwrap();
        assert!(running(second as libc::pid_t));
        assert!(running(other.id() as libc::pid_t));
        other.kill().unwrap();
        other.wait().unwrap();
        ended.kill().unwrap();
        ended.wait().unwrap();
        if cfg!(target_os = "linux") {
            let deadline = Instant::now() + Duration::from_secs(60);
            while running(job) {
                assert!(Instant::now() < deadline, "the job is still there");
                std::thread::sleep(Duration::from_millis(5));
            }
        } else {
            unsafe { libc::kill(job, libc::SIGKILL) };
        }
    }

    fn background_shell(script: &str) -> Child {
        let mut command = Command::new("sh");
        command.args(["-c", script]).stdout(Stdio::piped());
        background(&mut command);
        command.spawn().unwrap()
    }

    #[test]
    fn the_watch_knows_what_runs_and_what_was_left() {
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 1000 & read line; exit 0"])
            .stdin(Stdio::piped());
        background(&mut command);
        let mut child = command.spawn().unwrap();
        let process = child.id() as libc::pid_t;
        let adopted = adopt(&child);
        assert_eq!(adopted.0, Some(process));
        let watch = || WATCH.lock().unwrap_or_else(|e| e.into_inner());
        assert!(watch().running.contains(&process));
        // It ends, and leaves what it started.
        drop(child.stdin.take());
        child.wait().unwrap();
        drop(adopted);
        assert!(!watch().running.contains(&process));
        assert!(watch().left.contains(&process));
        // A program that has the number shows that it is another's now.
        assert!(!was_left(unsafe { libc::getpid() }));
        unsafe { libc::killpg(process, libc::SIGKILL) };
        let deadline = Instant::now() + Duration::from_secs(60);
        while was_left(process) {
            assert!(Instant::now() < deadline, "the group is still there");
            std::thread::sleep(Duration::from_millis(5));
        }
        watch().forget_empty();
        assert!(!watch().left.contains(&process));
    }
}
