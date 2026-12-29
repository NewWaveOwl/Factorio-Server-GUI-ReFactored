//! Run only a trusted lab copy. A working directory is not a security sandbox.
use crate::inspect::{Check, files};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const FAILED: &str = "game discovery failed";
pub(crate) fn check_version(work: &Path, binary: &Path, version: &str) -> Check<()> {
    let output = work.join("version.txt");
    let mut command = isolated(work, binary);
    command
        .arg("--version")
        .stdout(fs::File::create_new(&output).map_err(|_| FAILED)?);
    run(command, 15)?;
    let text = fs::read_to_string(output).map_err(|_| FAILED)?;
    if text.split_whitespace().take(2).ne(["Version:", version]) {
        return Err("pinned executable version mismatch");
    }
    Ok(())
}

pub(super) fn dump(work: &Path, binary: &Path, version: &str) -> Check<usize> {
    let config = work.join("config.ini");
    let data = work.join("game/data");
    fs::write(
        &config,
        format!(
            "[path]\nread-data={}\nwrite-data={}\n",
            data.display(),
            work.display()
        ),
    )
    .map_err(|_| FAILED)?;
    check_version(work, binary, version)?;
    let mut command = isolated(work, binary);
    command
        .arg("--config")
        .arg(config)
        .arg("--mod-directory")
        .arg(work.join("mods"))
        .arg("--dump-data");
    run(command, 180)?;
    let dump = files::file(work, "script-output/data-raw-dump.json", FAILED)?;
    if dump.metadata().map_err(|_| FAILED)?.len() > 256 * 1024 * 1024 {
        return Err("prototype dump exceeds size limit");
    }
    // Preserve the complete raw dump for future controls and localization.
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(dump).map_err(|_| FAILED)?).map_err(|_| FAILED)?;
    let mut count = 0;
    for (kind, group) in value.as_object().ok_or(FAILED)? {
        for (name, item) in group.as_object().ok_or(FAILED)? {
            if kind.is_empty() || name.is_empty() || !item.is_object() {
                return Err(FAILED);
            }
            count += 1;
        }
    }
    if count == 0 {
        return Err(FAILED);
    }
    Ok(count)
}

fn isolated(work: &Path, binary: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.env_clear();
    for name in ["SystemRoot", "WINDIR", "PATH", "LANG", "LD_LIBRARY_PATH"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for name in [
        "APPDATA",
        "LOCALAPPDATA",
        "HOME",
        "USERPROFILE",
        "TMP",
        "TEMP",
        "TMPDIR",
    ] {
        command.env(name, work);
    }
    command
}

fn run(mut command: Command, seconds: u64) -> Check<()> {
    let mut child = command.spawn().map_err(|_| FAILED)?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success().then_some(()).ok_or(FAILED),
            Ok(None) if start.elapsed() < Duration::from_secs(seconds) => {
                thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(FAILED);
            }
        }
    }
}
