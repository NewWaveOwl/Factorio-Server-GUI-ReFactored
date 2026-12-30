use server_runtime::control;
mod controls;
use server_runtime::{State, game::Game, instance::Instance};
use std::{fs, io::Write, path::Path, time::Duration};

fn segment(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn archive(value: &[u8]) -> Vec<u8> {
    split_archive(value.len() as u64, &[segment(value)])
}

// Repacking computes a valid outer ZIP CRC even when the inner zlib data is damaged.
fn split_archive(expected: u64, parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut zip = rawzip::ZipArchiveWriter::new(&mut out);
    let metadata = expected.to_le_bytes();
    let files = parts
        .iter()
        .enumerate()
        .rev()
        .map(|(i, data)| (format!("level.dat{i}"), data.as_slice()))
        .chain([
            ("level-init.dat".into(), &b"init"[..]),
            ("level.datmetadata".into(), metadata.as_slice()),
        ]);
    for (name, data) in files {
        let (mut file, config) = zip
            .new_file(format!("World/{name}"))
            .compression_method(rawzip::CompressionMethod::STORE)
            .start()
            .unwrap();
        let mut store = config.wrap(&mut file);
        store.write_all(data).unwrap();
        let (_, descriptor) = store.finish().unwrap();
        file.finish(descriptor).unwrap();
    }
    zip.finish().unwrap();
    out
}

fn prepare(dir: &Path, cap: u32) -> Instance {
    let root = dir.join("work");
    for folder in ["bin/x64", "data/base", "pack"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for path in [
        "data/base/info.json",
        "data/server-settings.example.json",
        "pack/mod-list.json",
    ] {
        fs::write(dir.join(path), "{}").unwrap();
    }
    fs::copy(
        env!("CARGO_BIN_EXE_lab-engine"),
        dir.join(format!("bin/x64/factorio{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let instance = Instance::create(dir, &dir.join("pack"), &root, cap).unwrap();
    assert!(Instance::create(dir, &dir.join("pack"), &root, cap).is_err());
    fs::write(root.join("lab-fixture"), []).unwrap();
    fs::write(root.join("seed.zip"), archive(b"original")).unwrap();
    fs::write(root.join("next.zip"), archive(b"replacement")).unwrap();
    instance
}

fn setup(dir: &Path, cap: u32) -> (Instance, Game) {
    let instance = prepare(dir, cap);
    instance.generate().unwrap();
    let mut game = Game::start(&instance).unwrap();
    game.wait_ready(Duration::from_secs(8)).unwrap();
    assert!(Game::start(&instance).is_err());
    (instance, game)
}

#[test]
fn disconnect_save_cannot_authorize_a_later_replacement_or_corrupt_archive() {
    for corrupt in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let (instance, mut game) = setup(tmp.path(), 0);
        let mut logs = game.logs(0);
        if corrupt {
            fs::write(dir.join("next.zip"), b"invalid").unwrap();
        }
        fs::write(dir.join("last-player-left"), []).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !logs
            .read()
            .lines
            .iter()
            .any(|line| line.ends_with("Saving finished"))
        {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        // The first poll is deliberately later than the external replacement.
        if !corrupt {
            fs::rename(dir.join("seed.zip"), instance.world()).unwrap();
        }
        fs::write(dir.join("next.zip"), archive(b"new progress")).unwrap();
        let before = fs::read(instance.world()).unwrap();
        assert!(game.save().is_err());
        assert!(game.stop().is_err());
        assert_eq!(fs::read(instance.world()).unwrap(), before);
        assert!(!dir.join("quit").exists());
        fs::write(dir.join("exit-fixture"), []).unwrap();
        wait_for_state(&mut game, State::Failed);
    }
}

#[test]
fn two_games_save_independently_and_report_effective_caps() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let cap = if cfg!(all(windows, target_pointer_width = "64")) {
        512
    } else {
        0
    };
    let (one, mut first) = setup(a.path(), cap);
    let (two, mut second) = setup(b.path(), 0);
    let sample = first.resources().unwrap();
    assert_eq!(sample.cap_mib, (cap != 0).then_some(cap));
    if cap != 0 {
        assert!(sample.private_bytes.unwrap() > 0 && sample.resident_bytes.unwrap() > 0);
    }
    assert_eq!(second.resources().unwrap().cap_mib, None);
    fs::write(a.path().join("work/mode"), "early").unwrap();
    first.save().unwrap();
    assert_eq!(first.poll().unwrap(), State::Running);
    assert_ne!(
        fs::read(one.world()).unwrap(),
        fs::read(two.world()).unwrap()
    );
    first.stop().unwrap();
    first.wait_stopped(Duration::from_secs(5)).unwrap();
    assert!(second.players().unwrap().contains("(0)"));
    second.stop().unwrap();
    second.wait_stopped(Duration::from_secs(5)).unwrap();
}

#[test]
fn rejected_disconnected_or_corrupt_saves_never_quit_or_replace_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let (instance, mut game) = setup(tmp.path(), 0);
    let original = fs::read(instance.world()).unwrap();
    let valid = archive(b"replacement");
    let mut corrupt = valid.clone();
    let offset = corrupt
        .windows(11)
        .position(|b| b == b"replacement")
        .unwrap();
    corrupt[offset] ^= 1;
    for (mode, data) in [
        ("reject", valid.clone()),
        ("disconnect", valid.clone()),
        ("lost-before-publish", valid.clone()),
        ("", corrupt),
        ("", archive(&[])),
        ("", valid[..32].to_vec()),
    ] {
        fs::write(dir.join("mode"), mode).unwrap();
        fs::write(dir.join("next.zip"), data).unwrap();
        assert!(game.stop().is_err());
        assert_eq!(game.poll().unwrap(), State::Running);
        assert_eq!(fs::read(instance.world()).unwrap(), original);
        assert!(!dir.join("quit").exists());
    }
    fs::write(dir.join("next.zip"), valid).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(instance.world())
            .unwrap();
        assert!(game.stop().is_err());
        assert_eq!(fs::read(instance.world()).unwrap(), original);
        assert!(!dir.join("quit").exists());
    }
    game.stop().unwrap();
    game.wait_stopped(Duration::from_secs(5)).unwrap();
    assert!(dir.join("quit").exists());
    assert!(
        fs::read_dir(dir.join("saves"))
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with(".fsm-save-"))
            .count()
            >= 6
    );
}

fn rejected_attempt(mode: &str, data: Vec<u8>, lost: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let (instance, mut game) = setup(tmp.path(), 0);
    let original = fs::read(instance.world()).unwrap();
    fs::write(dir.join("mode"), mode).unwrap();
    fs::write(dir.join("next.zip"), data).unwrap();
    let first = game.stop();
    let state = game.poll().unwrap();
    fs::write(dir.join("mode"), "").unwrap();
    fs::write(dir.join("next.zip"), archive(b"valid retry")).unwrap();
    let retry = lost.then(|| game.stop());
    if lost {
        assert!(dir.join(".runtime-owner").exists());
        assert!(Game::start(&instance).is_err());
        assert!(game.save().is_err());
    }
    // Let the fixture exit independently. An unknown world cannot be stopped by the manager.
    fs::write(dir.join("exit-fixture"), []).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !matches!(game.poll().unwrap(), State::Stopped | State::Failed) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!dir.join(".runtime-owner").exists());
    assert!(first.is_err(), "accepted {mode}");
    if let Some(result) = retry {
        assert!(result.is_err(), "retry forgot world loss");
        assert_eq!(state, State::Unknown);
    } else {
        assert_eq!(state, State::Running);
    }
    assert_eq!(fs::read(instance.world()).unwrap(), original);
    assert!(!dir.join("quit").exists());
}

#[test]
fn missing_final_segment_cannot_publish() {
    rejected_attempt("", split_archive(6, &[segment(b"abc")]), false);
}

#[test]
fn truncated_inner_stream_with_valid_zip_crc_cannot_publish() {
    let mut tail = segment(b"def");
    tail.pop(); // Only the checksum is truncated. All six payload bytes still inflate.
    rejected_attempt("", split_archive(6, &[segment(b"abc"), tail]), false);
}

#[test]
fn failure_after_finish_cancels_publication() {
    rejected_attempt("late-failure", archive(b"valid"), false);
}

#[test]
fn world_change_blocks_retry() {
    rejected_attempt("change-world", archive(b"valid"), true);
}

#[test]
fn world_change_during_health_check_blocks_publication_and_retry() {
    rejected_attempt("change-on-probe", archive(b"valid"), true);
}

#[test]
fn missing_executable_releases_generator_and_server_reservations() {
    check_failed_launch(0);
    #[cfg(all(windows, target_pointer_width = "64"))]
    check_failed_launch(512);
}

fn check_failed_launch(cap: u32) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let instance = prepare(dir, cap);
    let exe = dir.join(format!("bin/x64/factorio{}", std::env::consts::EXE_SUFFIX));
    let backup = dir.join("offline");
    let marker = dir.join("work/.runtime-owner");
    fs::rename(&exe, &backup).unwrap();
    assert!(instance.generate().is_err());
    assert!(!marker.exists());
    fs::rename(&backup, &exe).unwrap();
    instance.generate().unwrap();
    fs::rename(&exe, &backup).unwrap();
    assert!(Game::start(&instance).is_err());
    assert!(!marker.exists());
    fs::rename(&backup, &exe).unwrap();
    let mut game = Game::start(&instance).unwrap();
    game.wait_ready(Duration::from_secs(8)).unwrap();
    game.stop().unwrap();
    game.wait_stopped(Duration::from_secs(5)).unwrap();
    assert!(!marker.exists());
}

#[test]
fn publication_requires_exactly_one_complete_stream_per_segment() {
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("split.zip");
    let first = segment(&vec![42; 65000]);
    let last = segment(b"end");
    let check = |size, tail: Vec<u8>| {
        fs::write(&save, split_archive(size, &[first.clone(), tail])).unwrap();
        save_archive::validate_publication(&save).is_ok()
    };
    assert!(check(65003, last.clone()));
    assert!(!check(65004, last.clone()));
    assert!(!check(65002, last.clone()));
    assert!(!check(65003, [last.clone(), segment(b"extra")].concat()));
    let mut bad_checksum = last;
    *bad_checksum.last_mut().unwrap() ^= 1;
    assert!(!check(65003, bad_checksum));
}

fn wait_for_state(game: &mut Game, expected: State) {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while game.poll().unwrap() != expected {
        assert!(std::time::Instant::now() < until, "expected {expected:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn startup_probe_cannot_admit_a_reloaded_world() {
    let tmp = tempfile::tempdir().unwrap();
    let instance = prepare(tmp.path(), 0);
    instance.generate().unwrap();
    let dir = tmp.path().join("work");
    fs::write(dir.join("mode"), "change-during-players").unwrap();
    let mut game = Game::start(&instance).unwrap();
    let ready = game.wait_ready(Duration::from_secs(8));
    let state = game.poll().unwrap();
    fs::write(dir.join("exit-fixture"), []).unwrap();
    wait_for_state(&mut game, State::Failed);
    assert!(ready.is_err());
    assert_eq!(state, State::Unknown);
}

#[test]
fn player_reply_is_discarded_when_the_world_changes_during_rcon() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, mut game) = setup(tmp.path(), 0);
    let dir = tmp.path().join("work");
    fs::write(dir.join("mode"), "change-during-players").unwrap();
    let reply = game.players();
    let state = game.poll().unwrap();
    fs::write(dir.join("exit-fixture"), []).unwrap();
    wait_for_state(&mut game, State::Failed);
    assert!(reply.is_err());
    assert_eq!(state, State::Unknown);
}

#[test]
fn polling_detects_reload_without_a_save_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, mut game) = setup(tmp.path(), 0);
    let dir = tmp.path().join("work");
    let mut logs = game.logs(0);
    fs::write(dir.join("reload-request"), []).unwrap();
    wait_for_state(&mut game, State::Unknown);
    let tail = logs.read();
    assert!(tail.closed);
    assert!(!tail.lines.iter().any(|s| s.contains("New world contents")));
    assert!(game.players().is_err());
    assert!(game.wait_ready(Duration::from_secs(1)).is_err());
    fs::write(dir.join("exit-fixture"), []).unwrap();
    wait_for_state(&mut game, State::Failed);
}
