use crate::profiles::Profile;
use egui_term::{PtyEvent, TerminalBackend};
use std::ffi::c_void;
use std::ptr;
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    PROCESS_TERMINATE,
};

pub struct Session {
    pub id: u64,
    pub backend: TerminalBackend,
    pub shell_pid: u32,
    job: Option<Job>,
    pub job_error: Option<String>,
}

impl Session {
    pub fn new(
        id: u64,
        profile: Profile,
        ctx: egui::Context,
        events: Sender<(u64, PtyEvent)>,
    ) -> Result<Self, String> {
        let (shell, args) = profile
            .command()
            .ok_or_else(|| format!("{} was not found", profile.label()))?;

        let backend = TerminalBackend::new(
            id,
            ctx,
            events,
            egui_term::BackendSettings {
                shell: shell.to_string_lossy().into_owned(),
                args,
                working_directory: profile.working_directory(),
            },
        )
        .map_err(|err| format!("Failed to start {}: {err}", profile.label()))?;

        let shell_pid = backend.pty_id();
        // shortcut: assigned just after spawn, so a child created during shell startup could escape the job.
        let (job, job_error) = match Job::create_for(shell_pid) {
            Ok(job) => (Some(job), None),
            Err(err) => {
                log::warn!("job object for pid {shell_pid} failed: {err}");
                (None, Some(err))
            }
        };

        Ok(Self {
            id,
            backend,
            shell_pid,
            job,
            job_error,
        })
    }

    pub fn terminate(&self) {
        if let Some(job) = &self.job {
            job.terminate();
            return;
        }

        // Fallback when the job could not be assigned: shell only, children may survive.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, self.shell_pid);
            if !process.is_null() {
                TerminateProcess(process, 1);
                CloseHandle(process);
            }
        }
    }
}

struct Job(HANDLE);

impl Job {
    fn create_for(pid: u32) -> Result<Self, String> {
        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(last_error("CreateJobObjectW"));
            }

            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                std::mem::size_of_val(&limits) as u32,
            ) != 0;
            if !configured {
                let err = last_error("SetInformationJobObject");
                CloseHandle(handle);
                return Err(err);
            }

            let process = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if process.is_null() {
                let err = last_error("OpenProcess");
                CloseHandle(handle);
                return Err(err);
            }

            let assigned = AssignProcessToJobObject(handle, process) != 0;
            let err = (!assigned).then(|| last_error("AssignProcessToJobObject"));
            CloseHandle(process);

            if let Some(err) = err {
                CloseHandle(handle);
                return Err(err);
            }

            Ok(Self(handle))
        }
    }

    fn terminate(&self) {
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn last_error(call: &str) -> String {
    format!("{call}: {}", std::io::Error::last_os_error())
}

#[cfg(test)]
mod tests {
    use super::Job;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn terminating_job_kills_its_process() {
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let job = Job::create_for(child.id()).unwrap();

        job.terminate();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exited = false;
        while Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        if !exited {
            child.kill().ok();
            child.wait().ok();
        }
        assert!(exited, "job termination did not end the child");
    }
}
