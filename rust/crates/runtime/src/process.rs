//! One spawn path for both generation and server processes.
use std::{
    io,
    process::{Child, Command},
};

#[cfg(all(windows, target_pointer_width = "64"))]
mod windows;

#[derive(Clone, Copy, Debug)]
pub struct Resources {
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

pub(crate) fn check_cap(cap_mib: u32) -> io::Result<()> {
    if cap_mib == 0 {
        return Ok(());
    }
    if !(512..=1_048_576).contains(&cap_mib) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected 512–1048576 MiB or zero",
        ));
    }
    if !cfg!(all(windows, target_pointer_width = "64")) {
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
        #[cfg(not(all(windows, target_pointer_width = "64")))]
        Ok(Resources {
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
