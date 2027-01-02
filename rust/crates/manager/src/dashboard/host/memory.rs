//! Per-process limits for new servers. Existing receipts retain their original cap.
use super::{Error, Result};
use server_runtime::process::{MAX_CAP_MIB, MIN_CAP_MIB, SUPPORTS_CAP};

#[derive(serde::Serialize)]
pub(super) struct Limits {
    supported: bool,
    total_mib: u64,
    min_mib: u32,
    max_mib: u32,
}

impl Limits {
    pub fn current() -> Self {
        #[cfg(all(windows, target_pointer_width = "64"))]
        {
            use windows_sys::Win32::System::SystemInformation::{
                GlobalMemoryStatusEx, MEMORYSTATUSEX,
            };
            let mut status = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            // SAFETY: status is writable, initialized and carries the required ABI size.
            if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
                return Self::for_host(true, status.ullTotalPhys >> 20);
            }
        }
        Self::for_host(SUPPORTS_CAP, 0)
    }

    fn for_host(supported: bool, total_mib: u64) -> Self {
        // Free RAM fluctuates during previews. Base the ceiling on usable
        // physical RAM, leaving 2 GiB (half on small machines) for the OS.
        let budget = total_mib - (total_mib / 2).min(2048);
        Self {
            supported,
            total_mib,
            min_mib: MIN_CAP_MIB,
            max_mib: budget.min(u64::from(MAX_CAP_MIB)) as u32,
        }
    }

    pub fn resolve(&self, requested: u32) -> Result<u32> {
        if !self.supported && requested == 0 {
            return Ok(0);
        }
        // Legacy clients send zero by default. Do not let that bypass the host ceiling.
        let cap = if requested == 0 {
            self.max_mib
        } else {
            requested
        };
        if !self.supported || !(self.min_mib..=self.max_mib).contains(&cap) {
            return Err(Error::invalid(
                "Memory limit unavailable or outside host range",
            ));
        }
        Ok(cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_servers_cannot_exceed_the_host_budget() {
        let limits = Limits::for_host(true, 8075);
        assert_eq!(limits.resolve(0).unwrap(), 6027);
        assert_eq!(limits.resolve(6027).unwrap(), 6027);
        assert_eq!(limits.resolve(3137).unwrap(), 3137);
        assert_eq!(limits.resolve(512).unwrap(), 512);
        for cap in [511, 6028, u32::MAX] {
            assert!(limits.resolve(cap).is_err());
        }
        assert_eq!(Limits::for_host(true, 2048).max_mib, 1024);
        assert_eq!(Limits::for_host(true, u64::MAX).max_mib, MAX_CAP_MIB);
        assert!(Limits::for_host(true, 0).resolve(0).is_err());
        let unsupported = Limits::for_host(false, 0);
        assert_eq!(unsupported.resolve(0).unwrap(), 0);
        assert!(unsupported.resolve(512).is_err());
    }
}
