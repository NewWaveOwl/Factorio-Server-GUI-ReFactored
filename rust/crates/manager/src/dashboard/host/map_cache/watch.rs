//! Track changes only while this process owns the full-content baseline.
use std::path::Path;

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
        Storage::FileSystem::*,
        System::Threading::WaitForSingleObject,
    };

    pub struct Watch {
        directory: same_file::Handle,
        notification: isize,
    }

    // Windows blocks moving a directory while a handle is open inside it.
    // Watch the installation itself for both subtrees. The recursive watch
    // also catches a replacement of bin or data within that installation.
    fn root(path: &Path) -> &Path {
        match path.file_name().and_then(|n| n.to_str()) {
            Some("bin" | "data") => path.parent().unwrap_or(path),
            _ => path,
        }
    }

    impl Watch {
        pub fn start(path: &Path) -> Option<Self> {
            let path = root(path);
            let directory = same_file::Handle::from_path(path).ok()?;
            let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            let changes = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_ATTRIBUTES
                | FILE_NOTIFY_CHANGE_CREATION;
            // SAFETY: name is NUL-terminated. The owned handle is closed by Drop.
            let handle = unsafe { FindFirstChangeNotificationW(name.as_ptr(), 1, changes) };
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            Some(Self {
                directory,
                notification: handle as isize,
            })
        }

        pub fn unchanged(&self, path: &Path) -> bool {
            // A watcher follows a renamed directory. Check the current identity
            // too, and discard the baseline permanently on any signal or error.
            let same = same_file::Handle::from_path(root(path)).is_ok_and(|h| h == self.directory);
            // SAFETY: the watch owns the notification throughout this poll.
            same && unsafe { WaitForSingleObject(self.notification as _, 0) } == WAIT_TIMEOUT
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: this is the sole owner of a valid notification handle.
            unsafe {
                FindCloseChangeNotification(self.notification as _);
            }
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{collections::BTreeMap, fs, os::unix::fs::MetadataExt, path::PathBuf};

    // ctime changes even when a replaced file has its original mtime and size.
    type Stamp = (u64, u64, i64, i64, u64);

    #[derive(Default, PartialEq)]
    pub struct Watch(BTreeMap<PathBuf, Stamp>);

    impl Watch {
        fn scan(&mut self, path: &Path) -> Option<()> {
            let m = fs::symlink_metadata(path).ok()?;
            self.0.insert(
                path.into(),
                (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()),
            );
            if m.is_dir() {
                for entry in fs::read_dir(path).ok()? {
                    self.scan(&entry.ok()?.path())?;
                }
            } else if !m.is_file() {
                return None;
            }
            Some(())
        }

        pub fn start(path: &Path) -> Option<Self> {
            let mut watch = Self::default();
            watch.scan(path)?;
            Some(watch)
        }

        pub fn unchanged(&self, path: &Path) -> bool {
            Self::start(path).as_ref() == Some(self)
        }
    }
}
pub(in crate::dashboard::host) use platform::Watch;
