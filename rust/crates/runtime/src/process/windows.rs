use super::{Process, Resources};
use std::{
    io,
    mem::size_of,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE},
    System::{Diagnostics::ToolHelp::*, JobObjects::*, ProcessStatus::*, Threading::*},
};

pub(super) struct Job(OwnedHandle);

fn check(status: i32) -> io::Result<()> {
    if status == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Job {
    fn new(mib: u32) -> io::Result<Self> {
        // SAFETY: unnamed job, no inherited handles. All structs have the documented ABI.
        unsafe {
            let raw = CreateJobObjectW(null(), null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(raw));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            limits.ProcessMemoryLimit = (mib as usize) << 20;
            check(SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(job)
        }
    }

    fn cap(&self, process: HANDLE) -> io::Result<u32> {
        let job = self.0.as_raw_handle();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut member = 0;
        // SAFETY: handles are live and the output buffers match the selected information class.
        unsafe {
            check(IsProcessInJob(process, job, &mut member))?;
            check(QueryInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(),
                size_of_val(&limits) as u32,
                null_mut(),
            ))?;
        }
        if member == 0
            || limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_PROCESS_MEMORY == 0
        {
            return Err(io::Error::other("missing process memory limit"));
        }
        Ok((limits.ProcessMemoryLimit >> 20) as u32)
    }
}

// std::process retains only the process handle. Locate the suspended primary
// thread and verify its owner before resuming it. No game code has run yet.
fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: checked handles are owned for the duration of each API call.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        check(Thread32First(snapshot.as_raw_handle(), &mut entry))?;
        loop {
            if entry.th32OwnerProcessID == pid {
                let raw = OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    entry.th32ThreadID,
                );
                if raw.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let thread = OwnedHandle::from_raw_handle(raw);
                if GetProcessIdOfThread(thread.as_raw_handle()) != pid
                    || ResumeThread(thread.as_raw_handle()) != 1
                {
                    return Err(io::Error::other("could not resume owned child"));
                }
                return Ok(());
            }
            check(Thread32Next(snapshot.as_raw_handle(), &mut entry))?;
        }
    }
}

pub(super) fn launch(command: &mut Command, mib: u32) -> Result<Process, super::SpawnFailure> {
    let job = Job::new(mib).map_err(super::SpawnFailure::no_child)?;
    let result = command.creation_flags(CREATE_SUSPENDED).spawn();
    command.creation_flags(0);
    let mut child = result.map_err(super::SpawnFailure::no_child)?;
    let bind = || {
        let process = child.as_raw_handle();
        // SAFETY: both handles are owned here and the child is still suspended.
        check(unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), process) })?;
        if job.cap(process)? != mib {
            return Err(io::Error::other("unexpected memory limit"));
        }
        resume(child.id())
    };
    if let Err(error) = bind() {
        // Only abort our own unstarted child on setup failure. Never escalate a game timeout.
        if let Err(error) = child.kill().and_then(|()| child.wait()) {
            return Err(super::SpawnFailure {
                error,
                may_be_running: true,
            });
        }
        return Err(super::SpawnFailure::no_child(error));
    }
    Ok(Process {
        child,
        job: Some(job),
    })
}

pub(super) fn sample(process: &Process) -> io::Result<Resources> {
    let handle = process.child.as_raw_handle();
    let mut info = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: GetProcessMemoryInfo accepts the extended layout when cb is its full size.
    check(unsafe { GetProcessMemoryInfo(handle, (&raw mut info).cast(), info.cb) })?;
    Ok(Resources {
        cpu_nanos: {
            let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: the child owns a live process handle and four distinct writable FILETIMEs.
            let ok =
                unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) };
            let units =
                |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (ok != 0).then(|| (units(kernel) + units(user)) * 100)
        },
        pid: process.child.id(),
        cap_mib: process
            .job
            .as_ref()
            .map(|job| job.cap(handle))
            .transpose()?,
        resident_bytes: Some(info.WorkingSetSize as u64),
        private_bytes: Some(info.PrivateUsage as u64),
    })
}
