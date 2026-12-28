use std::process::Child;

#[cfg(windows)]
mod platform {
    use std::{ffi::c_void, os::windows::io::AsRawHandle, process::Child, sync::OnceLock};

    #[repr(C)]
    struct BasicLimits {
        per_process_user_time: i64,
        per_job_user_time: i64,
        flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            length: u32,
        ) -> i32;
        pub(super) fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        #[cfg(test)]
        pub(super) fn IsProcessInJob(
            process: *mut c_void,
            job: *mut c_void,
            result: *mut i32,
        ) -> i32;
    }

    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    struct Job(usize);

    static JOB: OnceLock<Option<Job>> = OnceLock::new();

    fn create() -> Option<Job> {
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let mut limits: ExtendedLimits = unsafe { std::mem::zeroed() };
        limits.basic.flags = KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job,
                EXTENDED_LIMIT_INFORMATION,
                (&raw const limits).cast(),
                std::mem::size_of::<ExtendedLimits>() as u32,
            )
        };
        (ok != 0).then_some(Job(job as usize))
    }

    pub fn adopt(child: &Child) -> bool {
        let Some(job) = JOB.get_or_init(create) else {
            return false;
        };
        let ok =
            unsafe { AssignProcessToJobObject(job.0 as *mut c_void, child.as_raw_handle().cast()) };
        ok != 0
    }
}

#[cfg(not(windows))]
mod platform {
    use std::process::Child;

    pub fn adopt(_child: &Child) -> bool {
        false
    }
}

pub fn adopt(child: &Child) -> bool {
    platform::adopt(child)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{os::windows::io::AsRawHandle, process::Command};

    #[test]
    fn an_adopted_child_is_in_a_job() {
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let adopted = adopt(&child);
        let mut inside = 0;
        let ok = unsafe {
            platform::IsProcessInJob(
                child.as_raw_handle().cast(),
                std::ptr::null_mut(),
                &mut inside,
            )
        };
        let _ = child.kill();
        let _ = child.wait();
        assert!(adopted);
        assert!(ok != 0 && inside != 0);
    }
}
