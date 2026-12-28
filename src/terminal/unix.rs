//! Linux and macOS: pseudoterminals, with a process session that ends with
//! the terminal.
//!
//! The lifecycle thread waits at one `poll` for output, a stop, a resize and
//! the shell's exit. Two more threads wait where `poll` can't: one for input
//! to write, one for the shell to exit. None of them wakes without a reason.
//!
//! What ends with a terminal is its whole process session: the shell, its
//! jobs, and what they started. A program that made a session of its own
//! (`setsid`, the servers of tmux and ssh-agent) asked not to, and stays.

use super::{LaunchSpec, SessionStatus, Shared, TerminalSize};
use std::ffi::{CStr, OsString};
use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Output goes to the parser in pieces of up to this size.
const PIECE: usize = 16 * 1024;
/// How long programs get to save what they have after SIGHUP.
const HANG_UP_WAIT: Duration = Duration::from_secs(1);
/// How long to wait for what SIGKILL ends. Only a program stuck in the
/// system, on a disk that doesn't answer, takes longer.
const KILL_WAIT: Duration = Duration::from_secs(2);

/// Wakes a thread that waits in `poll`. It stays set until `clear`.
pub(super) struct Signal {
    read: PipeReader,
    write: PipeWriter,
}

impl Signal {
    pub(super) fn new() -> Option<Self> {
        let (read, write) = io::pipe().ok()?;
        // Full means it is set already: neither end may wait.
        (set_nonblocking(read.as_raw_fd()) && set_nonblocking(write.as_raw_fd()))
            .then_some(Self { read, write })
    }

    pub(super) fn set(&self) {
        let _ = (&self.write).write(&[1]);
    }

    fn clear(&self) {
        let mut bytes = [0; 64];
        while matches!((&self.read).read(&mut bytes), Ok(count) if count == bytes.len()) {}
    }

    fn waited_for(&self) -> libc::pollfd {
        waited_for(self.read.as_raw_fd(), libc::POLLIN)
    }
}

fn set_nonblocking(end: RawFd) -> bool {
    unsafe {
        let flags = libc::fcntl(end, libc::F_GETFL);
        flags != -1 && libc::fcntl(end, libc::F_SETFL, flags | libc::O_NONBLOCK) != -1
    }
}

fn waited_for(end: RawFd, events: libc::c_short) -> libc::pollfd {
    libc::pollfd {
        fd: end,
        events,
        revents: 0,
    }
}

/// Waits until one of `ends` is ready, for `timeout` at most. An
/// interrupted wait returns with none ready.
fn wait(ends: &mut [libc::pollfd], timeout: Option<Duration>) -> Result<(), String> {
    // Rounded up: a wait of 0 ms would return at once, again and again.
    let timeout = timeout.map_or(-1, |timeout| {
        timeout.as_micros().div_ceil(1000) as libc::c_int
    });
    if unsafe { libc::poll(ends.as_mut_ptr(), ends.len() as libc::nfds_t, timeout) } == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(format!("Terminal poll: {error}"));
        }
        for end in ends {
            end.revents = 0;
        }
    }
    Ok(())
}

fn last_error(operation: &str) -> String {
    format!("{operation}: {}", io::Error::last_os_error())
}

struct Pty {
    master: OwnedFd,
    /// The programs' end. Kept, so that the terminal stays while a program
    /// has closed its own copies.
    slave: OwnedFd,
}

impl Pty {
    fn open(size: TerminalSize) -> Result<Self, String> {
        // Not `openpty`: what it opens could reach a program that another
        // thread starts before it is made close-on-exec.
        let open = |path: &CStr| {
            let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
            let end = unsafe { libc::open(path.as_ptr(), flags) };
            if end == -1 {
                return Err(last_error(&format!("Open {}", path.to_string_lossy())));
            }
            Ok(unsafe { OwnedFd::from_raw_fd(end) })
        };
        let master = open(c"/dev/ptmx")?;
        let end = master.as_raw_fd();
        if unsafe { libc::grantpt(end) != 0 || libc::unlockpt(end) != 0 } {
            return Err(last_error("Unlock the terminal"));
        }
        let path = {
            // Its answer is in memory that all callers share.
            static NAME: Mutex<()> = Mutex::new(());
            let _shared = NAME.lock().unwrap_or_else(|e| e.into_inner());
            let path = unsafe { libc::ptsname(end) };
            if path.is_null() {
                return Err(last_error("ptsname"));
            }
            unsafe { CStr::from_ptr(path) }.to_owned()
        };
        let slave = open(&path)?;
        // Only now: macOS may refuse both while no program's end is open.
        if !set_nonblocking(end) {
            return Err(last_error("Set up the terminal"));
        }
        let pty = Self { master, slave };
        pty.resize(size);
        pty.erase_whole_characters();
        Ok(pty)
    }

    /// Tells the programs in the terminal, too (SIGWINCH). It can only fail
    /// on macOS, for a terminal whose shell has just ended.
    fn resize(&self, size: TerminalSize) {
        let size = libc::winsize {
            ws_row: size.rows,
            ws_col: size.columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size) };
    }

    /// Backspace takes a character of several bytes, not its last byte.
    fn erase_whole_characters(&self) {
        let end = self.slave.as_raw_fd();
        unsafe {
            let mut settings: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(end, &mut settings) == 0 {
                settings.c_iflag |= libc::IUTF8;
                libc::tcsetattr(end, libc::TCSANOW, &settings);
            }
        }
    }
}

/// The shell, which leads the terminal's process session.
struct Shell {
    /// Its process, and by that number its session.
    process: libc::pid_t,
    exited: Arc<AtomicBool>,
    /// Dropped to say that `process` isn't needed any more.
    keep: Sender<()>,
    /// Ends with the shell's wait status.
    waiter: JoinHandle<libc::c_int>,
    _adopted: crate::jobs::Adopted,
}

impl Shell {
    fn start(spec: &LaunchSpec, pty: &Pty, shared: Arc<Shared>) -> Result<Self, String> {
        if !spec.executable.is_absolute() || !spec.cwd.is_absolute() {
            return Err(
                "Terminal launch needs an absolute executable and working directory".into(),
            );
        }
        let end = || {
            let end = pty.slave.try_clone();
            end.map(Stdio::from)
                .map_err(|error| format!("Terminal: {error}"))
        };
        let mut command = Command::new(&spec.executable);
        command
            .args(&spec.arguments)
            .current_dir(&spec.cwd)
            .stdin(end()?)
            .stdout(end()?)
            .stderr(end()?);
        if spec.login {
            // As `login` does it, and every shell understands.
            let mut name = OsString::from("-");
            name.push(spec.executable.file_name().unwrap_or_default());
            command.arg0(name);
        }
        for (name, value) in &spec.environment {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let descriptors = descriptor_limit();
        unsafe { command.pre_exec(move || enter_terminal(descriptors)) };
        let child = command
            .spawn()
            .map_err(|error| format!("Could not start {}: {error}", spec.executable.display()))?;
        let adopted = crate::jobs::adopt(&child);
        let process = child.id() as libc::pid_t;
        let exited = Arc::new(AtomicBool::new(false));
        let told = exited.clone();
        let (keep, kept) = mpsc::channel();
        let waiter = thread::Builder::new()
            .name("terminal-waiter".into())
            .spawn(move || {
                wait_for_exit(process);
                told.store(true, Ordering::Release);
                if let Some(control) = &shared.control {
                    control.set();
                }
                // Until it is collected, the system gives its number to
                // nobody else, and the rest of its session can be found.
                let _ = kept.recv();
                collect(process)
            })
            .map_err(|error| {
                unsafe { libc::kill(process, libc::SIGKILL) };
                collect(process);
                format!("Start terminal waiter: {error}")
            })?;
        Ok(Self {
            process,
            exited,
            keep,
            waiter,
            _adopted: adopted,
        })
    }

    /// The programs left in the session, without those that have ended and
    /// those of another user (`sudo`), which only the system can hang up.
    fn members(&self) -> Vec<libc::pid_t> {
        let mut processes = all_processes();
        if processes.is_empty() {
            // No /proc: the shell can still be ended.
            processes.push(self.process);
        }
        let shell_ended = self.exited.load(Ordering::Acquire);
        processes.retain(|&process| {
            if shell_ended && process == self.process {
                return false;
            }
            (unsafe { libc::getsid(process) == self.process && libc::kill(process, 0) == 0 })
                && !has_ended(process)
        });
        processes
    }
}

/// Between fork and exec, where only async-signal-safe calls are allowed.
fn enter_terminal(descriptors: RawFd) -> io::Result<()> {
    // SIGRTMAX; macOS has no realtime signals.
    const LAST_SIGNAL: libc::c_int = if cfg!(target_os = "linux") { 64 } else { 31 };
    unsafe {
        // LightLine's handlers don't get past exec, but signals that it was
        // started to ignore (`nohup`), or blocks, stay so.
        for signal in 1..=LAST_SIGNAL {
            libc::signal(signal, libc::SIG_DFL);
        }
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
        // Standard input is the terminal by now.
        if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    close_on_exec(descriptors);
    Ok(())
}

/// Descriptors that a library opened, or LightLine was started with, don't
/// reach the shell. Not closed here: `Command` reports a failed start
/// through one of them.
fn close_on_exec(limit: RawFd) {
    #[cfg(target_os = "linux")]
    if unsafe {
        libc::syscall(
            libc::SYS_close_range,
            3 as libc::c_uint,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    } == 0
    {
        return;
    }
    // macOS, and Linux before 5.11.
    for end in 3..limit {
        unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}

fn descriptor_limit() -> RawFd {
    // The most a process may have on macOS unless it was changed.
    const MOST: libc::rlim_t = 10_240;
    let mut limit = libc::rlimit {
        rlim_cur: MOST,
        rlim_max: MOST,
    };
    unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    limit.rlim_cur.min(MOST) as RawFd
}

/// Waits for `process` to end, and leaves it to be collected.
fn wait_for_exit(process: libc::pid_t) {
    loop {
        let mut information: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                process as libc::id_t,
                &mut information,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if result == 0 || io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            return;
        }
    }
}

/// Collects `process`, once it has ended, and returns its wait status.
fn collect(process: libc::pid_t) -> libc::c_int {
    let mut status = 0;
    while unsafe { libc::waitpid(process, &mut status, 0) } == -1
        && io::Error::last_os_error().kind() == ErrorKind::Interrupted
    {}
    status
}

/// As a shell counts it: 128 and the signal's number for a program that a
/// signal ended.
fn exit_code(status: libc::c_int) -> u32 {
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status) as u32
    } else {
        libc::WEXITSTATUS(status) as u32
    }
}

#[cfg(target_os = "linux")]
fn all_processes() -> Vec<libc::pid_t> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

#[cfg(target_os = "macos")]
fn all_processes() -> Vec<libc::pid_t> {
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Room for those that start in between.
    let mut processes = vec![0; count.max(0) as usize + 256];
    let bytes = std::mem::size_of_val(processes.as_slice()) as libc::c_int;
    let count = unsafe { libc::proc_listallpids(processes.as_mut_ptr().cast(), bytes) };
    processes.truncate(count.max(0) as usize);
    // The kernel's own, which `getsid` would take to mean this process.
    processes.retain(|&process| process > 0);
    processes
}

/// Whether `process` only waits to be collected by its parent. The state is
/// the first field after the name, which is in parentheses and may hold any
/// character.
#[cfg(target_os = "linux")]
fn has_ended(process: libc::pid_t) -> bool {
    std::fs::read(format!("/proc/{process}/stat")).is_ok_and(|stat| {
        let after_name = stat.iter().rposition(|&byte| byte == b')');
        after_name.is_some_and(|end| matches!(stat.get(end + 2), Some(b'Z' | b'X')))
    })
}

/// macOS doesn't find a process that has ended by its number.
#[cfg(target_os = "macos")]
fn has_ended(_process: libc::pid_t) -> bool {
    false
}

struct Writer {
    thread: JoinHandle<()>,
    /// Ends its wait for the terminal to take more.
    stop: Arc<Signal>,
    /// Ends its wait for input.
    nudge: SyncSender<Vec<u8>>,
}

struct Runtime {
    shared: Arc<Shared>,
    pty: Arc<Pty>,
    output: SyncSender<Vec<u8>>,
    buffer: Box<[u8]>,
    /// The terminal has no more output: macOS takes it from its programs
    /// when the shell ends.
    closed: bool,
    writer: Option<Writer>,
    shell: Option<Shell>,
}

impl Runtime {
    /// Until the shell exits (true) or is to be stopped (false).
    fn attend(&mut self) -> Result<bool, String> {
        let shared = self.shared.clone();
        let (Some(control), Some(shell)) = (&shared.control, &self.shell) else {
            return Ok(false);
        };
        let exited = shell.exited.clone();
        loop {
            if shared.stop.load(Ordering::Acquire) {
                return Ok(false);
            }
            if exited.load(Ordering::Acquire) {
                return Ok(true);
            }
            let desired = shared.desired_size.load(Ordering::Acquire);
            if desired != shared.actual_size.load(Ordering::Acquire) {
                self.pty.resize(TerminalSize::unpack(desired));
                shared.actual_size.store(desired, Ordering::Release);
                shared.revision.fetch_add(1, Ordering::Release);
                shared.bell.ring();
            }
            self.wait_and_read(control, None)?;
        }
    }

    /// Waits for `control`, reported by true, or for output, which it reads.
    fn wait_and_read(
        &mut self,
        control: &Signal,
        timeout: Option<Duration>,
    ) -> Result<bool, String> {
        let master = waited_for(self.pty.master.as_raw_fd(), libc::POLLIN);
        let mut ends = [control.waited_for(), master];
        let waited = if self.closed { 1 } else { 2 };
        wait(&mut ends[..waited], timeout)?;
        if ends[1].revents & libc::POLLNVAL != 0 {
            self.closed = true;
            return Err("The system can't wait for the terminal's output".into());
        }
        if ends[1].revents != 0 {
            self.read();
        }
        let told = ends[0].revents != 0;
        if told {
            control.clear();
        }
        Ok(told)
    }

    /// Hands the output there is to the parser, one piece at most, and
    /// returns its size. Waits while the parser is behind, and with it the
    /// programs: it never waits for this thread in turn.
    fn read(&mut self) -> usize {
        let mut length = 0;
        while length < self.buffer.len() {
            let rest = &mut self.buffer[length..];
            let count = unsafe {
                libc::read(
                    self.pty.master.as_raw_fd(),
                    rest.as_mut_ptr().cast(),
                    rest.len(),
                )
            };
            if count > 0 {
                length += count as usize;
                continue;
            }
            let error = io::Error::last_os_error();
            if count < 0 && error.kind() == ErrorKind::Interrupted {
                continue;
            }
            if count < 0 && error.kind() == ErrorKind::WouldBlock {
                break;
            }
            // EIO and an empty read both say that the programs' end is gone.
            if count < 0 && error.raw_os_error() != Some(libc::EIO) {
                self.shared.fail(format!("Terminal read: {error}"));
            }
            self.closed = true;
            break;
        }
        if length > 0 {
            if self.output.send(self.buffer[..length].to_vec()).is_err() {
                self.shared.fail("Terminal parser disconnected".into());
                self.closed = true;
            }
            self.shared.bell.ring();
        }
        length
    }

    /// Ends what is left of the session and returns the shell's wait status,
    /// or None if it can't be ended.
    fn finish(&mut self) -> Option<libc::c_int> {
        self.shared.set_status(SessionStatus::Stopping);
        self.shared.io_stop.store(true, Ordering::Release);
        if let Some(writer) = self.writer.take() {
            writer.stop.set();
            // With no room for it, the writer has input to read, and sees
            // io_stop before it writes any.
            let _ = writer.nudge.try_send(Vec::new());
            let _ = writer.thread.join();
        }
        let shell = self.shell.take()?;
        if !self.end_members(&shell, libc::SIGHUP, HANG_UP_WAIT) {
            self.end_members(&shell, libc::SIGKILL, KILL_WAIT);
        }
        // The last lines of programs that have ended. Limited, since one with
        // a session of its own may still be writing.
        let mut rest: usize = 1024 * 1024;
        while !self.closed && rest > 0 {
            match self.read() {
                0 => break,
                size => rest = rest.saturating_sub(size),
            }
        }
        // Without the shell's end, the waiter collects it whenever it comes.
        drop(shell.keep);
        let exited = shell.exited.load(Ordering::Acquire);
        exited.then(|| shell.waiter.join().ok()).flatten()
    }

    /// Sends `signal` to the session and waits until nothing is left of it,
    /// for `patience` at most. Reads meanwhile: a program may have to write
    /// its last lines before it can end.
    fn end_members(&mut self, shell: &Shell, signal: libc::c_int, patience: Duration) -> bool {
        let shared = self.shared.clone();
        let deadline = Instant::now() + patience;
        let mut pause = Duration::from_millis(2);
        let mut first = true;
        loop {
            let members = shell.members();
            if members.is_empty() {
                return shell.exited.load(Ordering::Acquire) || self.last_wait(shell, deadline);
            }
            for &process in &members {
                // Once is enough to be asked: a second SIGHUP cuts short what
                // the first began. But a killed program may have started
                // another just before.
                if first || signal == libc::SIGKILL {
                    unsafe { libc::kill(process, signal) };
                }
                if first {
                    // A stopped program (Ctrl+Z) can't answer.
                    unsafe { libc::kill(process, libc::SIGCONT) };
                }
            }
            first = false;
            if Instant::now() >= deadline {
                return false;
            }
            let until = Instant::now() + pause;
            pause = (pause * 2).min(Duration::from_millis(50));
            self.read_until(shared.control.as_ref(), until);
        }
    }

    /// Nothing of the session is left but the waiter's word that the shell
    /// has ended, which comes at once.
    fn last_wait(&mut self, shell: &Shell, deadline: Instant) -> bool {
        let shared = self.shared.clone();
        while !shell.exited.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            self.read_until(shared.control.as_ref(), deadline);
        }
        true
    }

    /// Reads output until `until`, or until `control` is set.
    fn read_until(&mut self, control: Option<&Signal>, until: Instant) {
        let Some(control) = control else { return };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || !matches!(self.wait_and_read(control, Some(left)), Ok(false)) {
                return;
            }
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // After an error or a panic; otherwise it is done already.
        if self.writer.is_some() || self.shell.is_some() {
            self.finish();
        }
    }
}

/// Writes all of `bytes`, waiting while the program doesn't read them.
/// False when the writer must stop.
fn write_bytes(pty: &Pty, shared: &Shared, stop: &Signal, mut bytes: &[u8]) -> bool {
    let end = pty.master.as_raw_fd();
    while !bytes.is_empty() {
        if shared.io_stop.load(Ordering::Acquire) {
            return false;
        }
        let count = unsafe { libc::write(end, bytes.as_ptr().cast(), bytes.len()) };
        if count > 0 {
            bytes = &bytes[count as usize..];
            continue;
        }
        let error = io::Error::last_os_error();
        let result = match error.kind() {
            ErrorKind::Interrupted if count < 0 => Ok(()),
            ErrorKind::WouldBlock if count < 0 => {
                let mut ends = [stop.waited_for(), waited_for(end, libc::POLLOUT)];
                wait(&mut ends, None)
            }
            // The shell has ended, which its exit reports.
            _ if error.raw_os_error() == Some(libc::EIO) => return false,
            _ => Err(format!("Terminal write: {error}")),
        };
        if let Err(error) = result {
            if !shared.io_stop.load(Ordering::Acquire) {
                shared.fail(error);
            }
            return false;
        }
    }
    true
}

fn write_input(
    pty: &Pty,
    shared: &Shared,
    stop: &Signal,
    input: &Receiver<Vec<u8>>,
    replies: &Receiver<Vec<u8>>,
) {
    while !shared.io_stop.load(Ordering::Acquire) {
        // Replies first: a program that asked waits for them.
        while let Ok(reply) = replies.try_recv() {
            if !write_bytes(pty, shared, stop, &reply) {
                return;
            }
        }
        // The parser sends an empty nudge when replies are queued, and the
        // end of the session one to stop.
        match input.recv() {
            Ok(bytes) if write_bytes(pty, shared, stop, &bytes) => {}
            _ => return,
        }
    }
}

pub(super) fn run(
    spec: LaunchSpec,
    size: TerminalSize,
    shared: Arc<Shared>,
    input: Receiver<Vec<u8>>,
    writer_nudge: SyncSender<Vec<u8>>,
    output: SyncSender<Vec<u8>>,
    replies: Receiver<Vec<u8>>,
) -> SessionStatus {
    let result = run_inner(
        spec,
        size,
        shared.clone(),
        input,
        writer_nudge,
        output,
        replies,
    );
    // The session has ended, whatever the result: see Runtime::finish.
    let failure = shared
        .failure
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(error) = failure {
        return SessionStatus::Failed(error);
    }
    match result {
        Ok(Some(code)) => SessionStatus::Exited { code },
        Ok(None) => SessionStatus::Stopped,
        Err(error) => SessionStatus::Failed(error),
    }
}

fn run_inner(
    spec: LaunchSpec,
    size: TerminalSize,
    shared: Arc<Shared>,
    input: Receiver<Vec<u8>>,
    writer_nudge: SyncSender<Vec<u8>>,
    output: SyncSender<Vec<u8>>,
    replies: Receiver<Vec<u8>>,
) -> Result<Option<u32>, String> {
    let too_many = "Too many files are open to start a terminal";
    if shared.control.is_none() {
        return Err(too_many.into());
    }
    let stop = Arc::new(Signal::new().ok_or(too_many)?);
    let mut runtime = Runtime {
        shared: shared.clone(),
        pty: Arc::new(Pty::open(size)?),
        output,
        buffer: vec![0; PIECE].into_boxed_slice(),
        closed: false,
        writer: None,
        shell: None,
    };
    let (writer_pty, writer_shared) = (runtime.pty.clone(), shared.clone());
    let writer_stop = stop.clone();
    let thread = thread::Builder::new()
        .name("terminal-writer".into())
        .spawn(move || {
            write_input(&writer_pty, &writer_shared, &writer_stop, &input, &replies);
        })
        .map_err(|error| format!("Start terminal writer: {error}"))?;
    runtime.writer = Some(Writer {
        thread,
        stop,
        nudge: writer_nudge,
    });
    runtime.shell = Some(Shell::start(&spec, &runtime.pty, shared.clone())?);
    shared.set_status(SessionStatus::Running);
    let exited = runtime.attend()?;
    let status = runtime.finish();
    Ok(status.filter(|_| exited).map(exit_code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{RunCommand, RunPlan};
    use crate::terminal::{
        ControlError, LaunchRequest, MAX_INPUT_BYTES, SessionId, SessionKind, ShellKind, Snapshot,
        TerminalService,
    };
    use std::path::PathBuf;

    /// For a slow, busy machine: nothing here should take a second.
    const PATIENCE: Duration = Duration::from_secs(60);

    struct Terminal {
        service: TerminalService,
        id: SessionId,
    }

    impl Terminal {
        fn start(request: LaunchRequest) -> Self {
            let mut service = TerminalService::default();
            let size = TerminalSize::new(12, 80).unwrap();
            let id = service
                .start(SessionKind::ManagedRun, request, size)
                .unwrap();
            Self { service, id }
        }

        /// Runs `script` with sh.
        fn run(script: &str) -> Self {
            Self::start(LaunchRequest::Run {
                cwd: std::env::temp_dir(),
                command: script.into(),
            })
        }

        fn input(&self, bytes: &[u8]) {
            let deadline = Instant::now() + PATIENCE;
            for piece in bytes.chunks(MAX_INPUT_BYTES) {
                while let Err(error) = self.service.input(self.id, piece) {
                    assert_eq!(error, ControlError::Busy);
                    assert!(Instant::now() < deadline, "the input is never taken");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }

        fn wait(&mut self, what: &str, done: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
            let deadline = Instant::now() + PATIENCE;
            loop {
                let snapshot = self.service.snapshot(self.id);
                if let Some(snapshot) = snapshot.as_ref().filter(|snapshot| done(snapshot)) {
                    return snapshot.clone();
                }
                if Instant::now() >= deadline {
                    let last = snapshot.map(|last| (last.status.clone(), last.text()));
                    panic!("Waited too long for {what}: {last:?}");
                }
                thread::sleep(Duration::from_millis(5));
            }
        }

        fn wait_for(&mut self, text: &str) -> Arc<Snapshot> {
            self.wait(text, |snapshot| snapshot.text().contains(text))
        }

        /// The last frame, once the session has ended with `status`.
        fn ends(&mut self, status: SessionStatus) -> String {
            let last = self.wait("the end", |snapshot| snapshot.status.is_final());
            assert_eq!(last.status, status, "{}", last.text());
            self.service.remove(self.id).unwrap();
            last.text()
        }
    }

    /// The numbers a script printed as `<name>=<number>.`.
    fn numbers(text: &str, name: &str) -> Vec<libc::pid_t> {
        text.split(&format!("{name}="))
            .skip(1)
            .filter_map(|rest| rest.split_once('.')?.0.parse().ok())
            .collect()
    }

    fn wait_until_gone(process: libc::pid_t) {
        let deadline = Instant::now() + PATIENCE;
        while unsafe { libc::kill(process, 0) } == 0 && !has_ended(process) {
            assert!(
                Instant::now() < deadline,
                "process {process} is still there"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn terminal_shows_output_and_the_exit_code() {
        // Enough that the last lines are still on their way at the exit.
        let mut terminal =
            Terminal::run("i=0; while [ $i -lt 500 ]; do i=$((i+1)); echo line $i; done; exit 7");
        let text = terminal.ends(SessionStatus::Exited { code: 7 });
        assert!(text.contains("line 500"), "{text}");
    }

    #[test]
    fn terminal_reports_a_signal_as_shells_do() {
        // Neither a signal LightLine ignores nor one it blocks stays so.
        let mut blocked: libc::sigset_t = unsafe { std::mem::zeroed() };
        unsafe {
            libc::signal(libc::SIGUSR2, libc::SIG_IGN);
            libc::sigemptyset(&mut blocked);
            libc::sigaddset(&mut blocked, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &blocked, std::ptr::null_mut());
        }
        // The session's threads take the mask from this one.
        let mut ignored = Terminal::run("kill -USR2 $$; echo STILL HERE");
        let mut terminated = Terminal::run("kill -TERM $$; echo STILL HERE");
        unsafe {
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &blocked, std::ptr::null_mut());
        }
        let code = |signal: libc::c_int| SessionStatus::Exited {
            code: 128 + signal as u32,
        };
        ignored.ends(code(libc::SIGUSR2));
        terminated.ends(code(libc::SIGTERM));
    }

    #[test]
    fn terminal_echoes_input_and_ends_it() {
        let mut terminal =
            Terminal::run("read line; [ \"$line\" = ab ] && echo WHOLE; cat; echo DONE");
        // Backspace takes a whole character.
        terminal.input("a\u{e9}\u{7f}b\r".as_bytes());
        terminal.wait_for("WHOLE");
        terminal.input("h\u{e9}llo \u{754c}\r".as_bytes());
        // Once by the terminal, once by cat.
        terminal.wait("the echo", |snapshot| {
            snapshot.text().matches("h\u{e9}llo \u{754c}").count() == 2
        });
        // Ctrl+D.
        terminal.input(&[4]);
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("DONE"), "{text}");
    }

    #[test]
    fn terminal_programs_see_a_resize() {
        let mut terminal = Terminal::run("stty size; read answer; stty size");
        terminal.wait_for("12 80");
        let size = TerminalSize::new(15, 90).unwrap();
        terminal.service.resize(terminal.id, size).unwrap();
        terminal.wait("the new size", |snapshot| snapshot.size == size);
        terminal.input(b"\r");
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("15 90"), "{text}");
    }

    #[test]
    fn terminal_takes_a_large_paste_while_the_program_prints() {
        // The program prints all it reads before it reads on, and awk checks
        // that no line is lost, doubled or out of order.
        const LINES: usize = 128 * 1024;
        let paste: String = (0..LINES).map(|line| format!("{line:07}\n")).collect();
        assert_eq!(paste.len(), 1024 * 1024);
        let mut terminal = Terminal::run(&format!(
            "stty -icanon -echo; echo READY; head -c {} | tee /dev/tty | \
             awk '$0 + 0 != NR - 1 {{ wrong++ }} END {{ print \"GOT\", NR, wrong + 0, \"WRONG\" }}'",
            paste.len()
        ));
        terminal.wait_for("READY");
        terminal.input(paste.as_bytes());
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains(&format!("GOT {LINES} 0 WRONG")), "{text}");
    }

    #[test]
    fn terminal_stops_while_a_paste_waits_for_a_program_that_does_not_read() {
        let mut terminal = Terminal::run("stty -icanon -echo; echo READY; exec sleep 1000");
        terminal.wait_for("READY");
        terminal.input(&vec![b'x'; 4 * MAX_INPUT_BYTES]);
        terminal.service.stop(terminal.id).unwrap();
        terminal.ends(SessionStatus::Stopped);
    }

    #[test]
    fn terminal_stop_ends_what_ignores_a_hang_up() {
        // With job control each job has a process group of its own.
        let mut terminal = Terminal::run(
            "trap '' HUP; set -m; echo shell=$$.; sleep 1000 & echo job=$!.; \
             (sleep 1000; echo) & echo job=$!.; echo READY; wait",
        );
        let text = terminal.wait_for("READY").text();
        let (shell, jobs) = (numbers(&text, "shell"), numbers(&text, "job"));
        assert_eq!((shell.len(), jobs.len()), (1, 2), "{text}");
        terminal.service.stop(terminal.id).unwrap();
        terminal.ends(SessionStatus::Stopped);
        // Not even a zombie is left of the shell.
        assert_eq!(unsafe { libc::kill(shell[0], 0) }, -1);
        for job in jobs {
            wait_until_gone(job);
        }
    }

    #[test]
    fn terminal_exit_ends_what_the_shell_left_behind() {
        let mut terminal =
            Terminal::run("trap '' HUP; sleep 1000 & echo job=$!.; echo LAST; exit 3");
        let text = terminal.ends(SessionStatus::Exited { code: 3 });
        assert!(text.contains("LAST"), "{text}");
        let jobs = numbers(&text, "job");
        assert_eq!(jobs.len(), 1, "{text}");
        wait_until_gone(jobs[0]);
    }

    #[test]
    fn terminal_closing_does_not_wait() {
        let mut terminal =
            Terminal::run("trap '' HUP; echo shell=$$.; while :; do sleep 1000; done");
        let text = terminal.wait_for("shell=").text();
        let shell = numbers(&text, "shell");
        let started = Instant::now();
        drop(terminal);
        // The shell gets a second to end, which nobody waits for here.
        assert!(started.elapsed() < HANG_UP_WAIT);
        wait_until_gone(shell[0]);
    }

    #[test]
    fn terminal_keeps_descriptors_from_the_shell() {
        // As a careless library opens them: not close-on-exec.
        let mut careless = [0; 2];
        assert_eq!(unsafe { libc::pipe(careless.as_mut_ptr()) }, 0);
        let paths = careless.map(|end| format!("/dev/fd/{end}"));
        assert!(paths.iter().all(|path| std::path::Path::new(path).exists()));
        let mut terminal = Terminal::run(&format!(
            "for end in 0 1 2 {} {}; do [ -e /dev/fd/$end ] && echo open=$end.; done; echo DONE",
            careless[0], careless[1]
        ));
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("DONE"));
        assert_eq!(numbers(&text, "open"), [0, 1, 2], "{text}");
        for end in careless {
            unsafe { libc::close(end) };
        }
    }

    #[test]
    fn terminal_joins_a_character_split_over_reads() {
        // The rest of the character is only written once its first byte has
        // been read.
        let mut terminal =
            Terminal::run("stty -echo; printf 'A\\347'; read answer; printf '\\225\\214B\\n'");
        terminal.wait_for("A");
        terminal.input(b"\r");
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("A\u{754c}B"), "{text}");
    }

    #[test]
    fn terminal_survives_more_questions_than_it_can_answer() {
        let mut terminal = Terminal::run(
            "stty -echo; i=0; while [ $i -lt 2000 ]; do i=$((i+1)); printf '\\033[5n'; done; \
             echo ALIVE",
        );
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("ALIVE"), "{text}");
    }

    #[test]
    fn terminal_shell_is_interactive_and_knows_its_terminal() {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        let request = LaunchRequest::with_shell(folder.clone(), ShellKind::Sh).without_profile();
        let mut terminal = Terminal::start(request);
        terminal.input(b"echo \"is $TERM $COLORTERM $TERM_PROGRAM\"\r");
        terminal.wait_for("is xterm-256color truecolor LightLine");
        terminal.input(b"[ \"$(pwd)\" = \"$PWD\" ] && [ -t 0 ] && echo \"in $(pwd | wc -l)\"\r");
        terminal.wait("the folder", |snapshot| {
            let text = snapshot.text();
            text.lines()
                .any(|line| line.strip_prefix("in").is_some_and(|n| n.trim() == "1"))
        });
        terminal.input(b"exit 5\r");
        terminal.ends(SessionStatus::Exited { code: 5 });
        assert!(terminal.service.input(terminal.id, b"late").is_err());
    }

    #[test]
    fn terminal_reports_what_cannot_start() {
        let mut terminal =
            Terminal::start(LaunchRequest::shell("/lightline-no-such-folder".into()));
        let last = terminal.wait("the failure", |snapshot| snapshot.status.is_final());
        assert!(matches!(last.status, SessionStatus::Failed(_)));
        let pty = Pty::open(TerminalSize::default()).unwrap();
        let spec = LaunchSpec {
            executable: "/lightline-no-such-shell".into(),
            arguments: Vec::new(),
            cwd: "/".into(),
            environment: Vec::new(),
            login: false,
        };
        let wake = Arc::new(crate::terminal::Wake {
            pending: AtomicBool::new(false),
            callback: Arc::new(|| {}),
        });
        let shared = Arc::new(Shared::new(TerminalSize::default(), wake));
        let error = Shell::start(&spec, &pty, shared).err().unwrap();
        assert!(error.contains("/lightline-no-such-shell"), "{error}");
    }

    #[test]
    fn terminal_runs_a_plan_without_reading_its_words() {
        let command = |program: &str, arguments: &[&str]| RunCommand {
            program: PathBuf::from(program),
            arguments: arguments.iter().map(OsString::from).collect(),
        };
        let run = |commands, environment: &[(&str, &str)]| {
            let plan = RunPlan {
                cwd: std::env::temp_dir(),
                commands,
            };
            let environment = environment
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect();
            let script = plan.shell_command_with_environment(&environment).unwrap();
            Terminal::run(&script)
        };
        let odd = "it's $(echo bad) `x` \\ \"&;";
        let print = "printf '%s\\n' \"$1\"";
        let mut terminal = run(
            vec![
                command("/bin/sh", &["-c", "echo FIRST"]),
                command("/bin/sh", &["-c", print, "sh", odd]),
                command("/usr/bin/printenv", &["odd.name"]),
            ],
            &[("odd.name", odd)],
        );
        let text = terminal.ends(SessionStatus::Exited { code: 0 });
        assert!(text.contains("FIRST"), "{text}");
        assert_eq!(text.matches(odd).count(), 2, "{text}");
        // What comes after a command that fails doesn't run.
        let mut terminal = run(
            vec![
                command("/bin/sh", &["-c", "exit 9"]),
                command("/bin/sh", &["-c", "echo SECOND"]),
            ],
            &[],
        );
        let text = terminal.ends(SessionStatus::Exited { code: 9 });
        assert!(!text.contains("SECOND"), "{text}");
    }
}
