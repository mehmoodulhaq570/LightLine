//! Windows: jobs, which end their programs when their last handle closes.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

struct Job(HANDLE);
// The handle is owned here and only closed in Drop.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn new() -> Option<Self> {
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return None;
        }
        let job = Job(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        (set != 0).then_some(job)
    }

    fn assign(&self, child: &Child) -> bool {
        unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) != 0 }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// Never dropped: its handle closes when LightLine's process ends.
fn lifetime_job() -> Option<&'static Job> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    JOB.get_or_init(Job::new).as_ref()
}

pub(super) fn background(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Nothing to hold: a job keeps its programs until LightLine ends.
pub(super) type Adopted = ();

pub(super) fn adopt(child: &Child) {
    if let Some(job) = lifetime_job() {
        job.assign(child);
    }
}

/// A job inside the lifetime job: ending it leaves LightLine's other
/// programs alone. It ends its programs when dropped, too.
pub(super) struct Tree(Option<Job>);

impl Tree {
    pub(super) fn new(child: &Child) -> Self {
        Self(Job::new().filter(|job| job.assign(child)))
    }

    pub(super) fn kill(&self) {
        if let Some(job) = &self.0 {
            unsafe { TerminateJobObject(job.0, 1) };
        }
    }
}
