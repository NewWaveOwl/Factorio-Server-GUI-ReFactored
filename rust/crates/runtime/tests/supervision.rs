use server_runtime::{State, game::Game, instance::Instance};
use std::{fs, io::Write, path::Path, time::Duration};

fn archive(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut zip = rawzip::ZipArchiveWriter::new(&mut out);
    for (name, data) in [
        ("level-init.dat", &b"init"[..]),
        ("level.datmetadata", b"metadata"),
        ("level.dat0", value),
    ] {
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

fn setup(dir: &Path, cap: u32) -> (Instance, Game) {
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
    instance.generate().unwrap();
    let mut game = Game::start(&instance).unwrap();
    game.wait_ready(Duration::from_secs(8)).unwrap();
    assert!(Game::start(&instance).is_err());
    (instance, game)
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
