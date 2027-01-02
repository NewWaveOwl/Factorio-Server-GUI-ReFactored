//! One spawn path for both generation and server processes.
use std::{
    io,
    process::{Child, Command},
};

#[cfg(all(windows, target_pointer_width = "64"))]
mod windows;

#[derive(Clone, Copy, Debug)]
pub struct Resources {
    pub cpu_nanos: Option<u64>,
    pub pid: u32,
    /// None means inherit. This is a per-process commit ceiling, not reserved RAM.
    pub cap_mib: Option<u32>,
    pub resident_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
}

pub(crate) struct Process {
    pub(crate) child: Child,
    #[cfg(all(windows, target_pointer_width = "64"))]
    job: Option<windows::Job>,
}

pub const MAX_CAP_MIB: u32 = 1_048_576;
pub const MIN_CAP_MIB: u32 = 512;
pub const SUPPORTS_CAP: bool = cfg!(all(windows, target_pointer_width = "64"));

pub fn check_cap(cap_mib: u32) -> io::Result<()> {
    if cap_mib == 0 {
        return Ok(());
    }
    if !(MIN_CAP_MIB..=MAX_CAP_MIB).contains(&cap_mib) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected 512–1048576 MiB or zero",
        ));
    }
    if !SUPPORTS_CAP {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "memory caps require 64-bit Windows",
        ));
    }
    Ok(())
}

pub(crate) struct SpawnFailure {
    pub error: io::Error,
    pub may_be_running: bool,
}

impl SpawnFailure {
    fn no_child(error: io::Error) -> Self {
        Self {
            error,
            may_be_running: false,
        }
    }
}

impl Process {
    pub fn spawn(command: &mut Command, cap_mib: u32) -> Result<Self, SpawnFailure> {
        check_cap(cap_mib).map_err(SpawnFailure::no_child)?;
        #[cfg(all(windows, target_pointer_width = "64"))]
        if cap_mib != 0 {
            return windows::launch(command, cap_mib);
        }
        Ok(Self {
            child: command.spawn().map_err(SpawnFailure::no_child)?,
            #[cfg(all(windows, target_pointer_width = "64"))]
            job: None,
        })
    }

    pub fn poll(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    pub fn resources(&self) -> io::Result<Resources> {
        #[cfg(all(windows, target_pointer_width = "64"))]
        return windows::sample(self);
        #[cfg(target_os = "linux")]
        {
            let root = format!("/proc/{}", self.child.id());
            let resident_bytes = std::fs::read_to_string(format!("{root}/status"))
                .ok()
                .and_then(|s| {
                    s.lines().find_map(|l| {
                        l.strip_prefix("VmRSS:")?
                            .split_whitespace()
                            .next()?
                            .parse::<u64>()
                            .ok()?
                            .checked_mul(1024)
                    })
                });
            let stat = std::fs::read_to_string(format!("{root}/stat"))?;
            let mut fields = stat
                .rsplit_once(") ")
                .ok_or(io::ErrorKind::InvalidData)?
                .1
                .split_whitespace();
            let ticks = fields
                .nth(11)
                .and_then(|v| v.parse::<u64>().ok())
                .zip(fields.next().and_then(|v| v.parse::<u64>().ok()));
            // SAFETY: sysconf takes only the POSIX clock selector.
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            let cpu_nanos = ticks.and_then(|(u, s)| {
                (hz > 0).then(|| ((u as u128 + s as u128) * 1_000_000_000 / hz as u128) as u64)
            });
            Ok(Resources {
                pid: self.child.id(),
                cap_mib: None,
                resident_bytes,
                private_bytes: None,
                cpu_nanos,
            })
        }
        #[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
        Ok(Resources {
            cpu_nanos: None,
            pid: self.child.id(),
            cap_mib: None,
            resident_bytes: None,
            private_bytes: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_limits_never_spawn() {
        for cap in [1, 511, 1_048_577] {
            assert_eq!(
                Process::spawn(&mut Command::new("missing"), cap)
                    .err()
                    .unwrap()
                    .error
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        #[cfg(not(all(windows, target_pointer_width = "64")))]
        assert_eq!(
            Process::spawn(&mut Command::new("missing"), 512)
                .err()
                .unwrap()
                .error
                .kind(),
            io::ErrorKind::Unsupported
        );
    }
}
