//! Linux and macOS: process groups. A program started with `background` leads
//! a group of its own, which what it starts belongs to.

use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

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
}

/// Nothing yet: ending with LightLine however it exits comes with Step 4.2
/// of docs/port/PLAN.md. Until then a program that LightLine doesn't end
/// itself can outlive it.
pub(super) fn adopt(_child: &Child) {}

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
