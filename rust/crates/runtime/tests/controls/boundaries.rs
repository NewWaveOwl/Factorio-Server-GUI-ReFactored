use super::{add, archive, prepare};
use crate::{control, setup};
use server_runtime::{
    Selection, State,
    fleet::{Action, Fleet, Policy},
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[test]
fn registration_rejects_an_owned_game_without_disturbing_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (instance, mut game) = setup(tmp.path(), 0);
    let marker = tmp.path().join("work/.runtime-owner");
    let original = fs::read(&marker).unwrap();
    let mut fleet = Fleet::default();
    let registration = fleet.register("a", instance, Selection::Latest, Policy::default());
    assert_eq!(fs::read(&marker).unwrap(), original);
    assert!(game.players().is_ok());
    game.stop().unwrap();
    game.wait_stopped(Duration::from_secs(5)).unwrap();
    assert_eq!(
        registration.unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(fleet.status("a").is_err());
}

#[test]
fn unexpected_marker_after_registration_blocks_stopped_and_skipped_reports() {
    let tmp = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", tmp.path(), false);
    let marker = tmp.path().join("work/.runtime-owner");
    fs::write(&marker, "unreconciled").unwrap();
    assert_eq!(fleet.status("a").unwrap().state, State::Unknown);
    assert!(fleet.execute("a", Action::Start).is_err());
    fleet.shutdown(|_, r| assert!(r.is_err()));
    assert_eq!(fs::read_to_string(marker).unwrap(), "unreconciled");
}

// Give the console real standard handles without closing the test runner's pipes.
fn console_child(root: &Path) -> ! {
    let game = |id: &str| {
        let instance = prepare(&root.join(id), 0);
        instance.generate().unwrap();
        instance
    };
    let config = root.join("controls.json");
    fs::write(
        &config,
        r#"{"one":{"autostart":true},"two":{"autostart":true}}"#,
    )
    .unwrap();
    let result = control::run(
        config.to_str().unwrap(),
        game("one"),
        Some(game("two")),
        BufReader::new(io::stdin()),
    );
    // Avoid the harness itself writing a test summary to the closed pipe.
    std::process::exit(if result.is_err() { 1 } else { 0 });
}

fn disconnect(command: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "controls::boundaries::broken_output_stops_both_games",
            "--nocapture",
        ])
        .env("RUNTIME_LAB_PIPE_TEST", tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("exit saves and stops all")));
    drop(lines);
    drop(child.stderr.take());
    writeln!(child.stdin.as_mut().unwrap(), "{command}").unwrap();
    // Keep stdin open. An output failure alone must trigger cleanup.
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let finished = child.try_wait().unwrap();
    child.stdin.take();
    child.wait().unwrap();
    for id in ["one", "two"] {
        let work = tmp.path().join(id).join("work");
        if !work.join("quit").exists() {
            fs::write(work.join("exit-fixture"), []).unwrap();
        }
    }
    assert_eq!(finished.unwrap().code(), Some(1), "{command}");
    for id in ["one", "two"] {
        let work = tmp.path().join(id).join("work");
        assert!(work.join("quit").exists(), "{id} {command}");
        assert!(!work.join(".runtime-owner").exists());
        assert_eq!(
            fs::read(work.join("saves/World.zip")).unwrap(),
            archive(b"replacement")
        );
    }
}

#[test]
fn broken_output_stops_both_games() {
    if let Some(root) = std::env::var_os("RUNTIME_LAB_PIPE_TEST") {
        console_child(Path::new(&root));
    }
    for command in ["one status", "one follow", "all save", "exit", "invalid"] {
        disconnect(command);
    }
}
