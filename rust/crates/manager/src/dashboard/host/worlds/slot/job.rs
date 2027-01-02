//! An interrupted generator may outlive the manager. Keep its files until
//! exit is confirmed, and leave ambiguous leases for manual inspection.
use super::*;

// A second slot allows a new job while a previous process finishes.
pub(super) const SLOTS: [Kind; 2] = [
    Kind(".map-job-v1", "work"),
    Kind(".map-job-v1-spare", "work"),
];

pub(in crate::dashboard::host::worlds) fn reserve(host: &Host) -> Result<(Slot, PathBuf)> {
    SLOTS
        .into_iter()
        .find_map(|kind| {
            let slot = Slot::create(host, kind, None)?;
            let path = slot.directory()?;
            Some((slot, path))
        })
        .ok_or(Error(409, "Map work directories occupied or unavailable"))
}

pub(super) fn idle(work: &Path) -> Option<bool> {
    for lease in ["check/.runtime-owner", "run/.runtime-owner"] {
        if files::resolve(work, lease).ok()?.is_none() {
            continue;
        }
        let bytes = files::json_bytes(work, lease, INVALID).ok()?;
        let text = std::str::from_utf8(&bytes).ok()?;
        let pid = text
            .lines()
            .nth(1)?
            .strip_suffix(" generating")?
            .parse::<u32>()
            .ok()?;
        if pid == 0 {
            return None;
        }
        if !exited(pid)? {
            return Some(false);
        }
    }
    Some(true)
}

pub(super) fn wait_for_exit(slot: Slot) {
    // Never block dashboard startup. Drop rechecks the original signed
    // identities and lease before touching anything, including on timeout.
    let _ = std::thread::Builder::new()
        .name("map-job-recovery".into())
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(240);
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(250));
                if slot.directory().as_deref().and_then(idle) != Some(false) {
                    break;
                }
            }
        });
}

#[cfg(windows)]
fn exited(pid: u32) -> Option<bool> {
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: request only synchronization access, poll without waiting and
    // close the handle exactly once. Access denial is not proof of exit.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return (GetLastError() == ERROR_INVALID_PARAMETER).then_some(true);
        }
        let status = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        match status {
            WAIT_OBJECT_0 => Some(true),
            WAIT_TIMEOUT => Some(false),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
fn exited(pid: u32) -> Option<bool> {
    // Orphans can remain zombies until the container's init process reaps them.
    fs::metadata("/proc/self/stat").ok()?;
    match fs::read(format!("/proc/{pid}/stat")) {
        Ok(stat) => Some(*stat.get(stat.iter().rposition(|b| *b == b')')? + 2)? == b'Z'),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(true),
        _ => None,
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn exited(_: u32) -> Option<bool> {
    None
}
