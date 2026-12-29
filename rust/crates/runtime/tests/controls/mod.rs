mod boundaries;
mod recovery;
use super::{archive, prepare};
use server_runtime::{
    Selection, State,
    fleet::{Action, Fleet, Health, Outcome, Policy},
};
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

fn add(fleet: &mut Fleet, id: &str, dir: &Path, autostart: bool) {
    let instance = prepare(dir, 0);
    instance.generate().unwrap();
    fleet
        .register(
            id,
            instance,
            Selection::Latest,
            Policy {
                autostart,
                watchdog: None,
            },
        )
        .unwrap();
}

#[test]
fn autostart_and_bulk_respect_local_choices_and_skip_running_games() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", a.path(), true);
    add(&mut fleet, "b", b.path(), false);
    let saves = a.path().join("work/saves");
    fs::write(saves.join("Extra.zip"), archive(b"extra")).unwrap();
    let chosen = Selection::Named("Extra.zip".into());
    fleet.select("a", chosen.clone()).unwrap();
    assert!(fleet.select("b", chosen.clone()).is_err());
    assert!(
        fleet
            .select("a", Selection::Named("../World.zip".into()))
            .is_err()
    );
    assert!(fleet.execute("unknown", Action::Start).is_err());
    fleet.bulk(Action::Autostart, |id, result| {
        assert_eq!(
            result.unwrap(),
            if id == "a" {
                Outcome::Started
            } else {
                Outcome::Skipped
            }
        );
    });
    assert_eq!(fleet.status("a").unwrap().selection, chosen);
    assert!(fleet.select("a", Selection::Latest).is_err());
    fs::write(saves.join("Later.zip"), archive(b"newer")).unwrap();
    fleet.bulk(Action::Start, |id, result| {
        assert_eq!(
            result.unwrap(),
            if id == "a" {
                Outcome::Skipped
            } else {
                Outcome::Started
            }
        );
    });
    assert_eq!(
        fleet.execute("a", Action::Restart).unwrap(),
        Outcome::Restarted
    );
    assert_eq!(fleet.status("a").unwrap().selection, chosen);
    assert_eq!(
        fs::read(saves.join("World.zip")).unwrap(),
        archive(b"original")
    );
    assert_eq!(
        fs::read(saves.join("Extra.zip")).unwrap(),
        archive(b"replacement")
    );
    fleet.bulk(Action::Stop, |_, result| {
        assert_eq!(result.unwrap(), Outcome::Stopped)
    });
}

#[test]
fn a_stalled_stop_does_not_block_a_peer_or_allow_overlapping_commands() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", a.path(), true);
    add(&mut fleet, "b", b.path(), true);
    fleet.bulk(Action::Autostart, |_, r| {
        assert_eq!(r.unwrap(), Outcome::Started)
    });
    let dir = a.path().join("work");
    fs::write(dir.join("mode"), "wait-for-peer").unwrap();
    let mut results = Vec::new();
    fleet.bulk(Action::Stop, |id, r| {
        results.push(id.to_string());
        if id == "b" {
            assert_eq!(r.unwrap(), Outcome::Stopped);
            let until = Instant::now() + Duration::from_secs(2);
            while !dir.join("waiting").exists() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                fleet.execute("a", Action::Stop).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            fs::write(dir.join("proceed"), []).unwrap();
        } else {
            assert!(r.is_err());
        }
    });
    assert_eq!(results, ["b", "a"]);
    assert_eq!(fleet.status("a").unwrap().state, State::Running);
    fs::write(dir.join("mode"), "").unwrap();
    fleet.execute("a", Action::Stop).unwrap();
}

fn wait_health(fleet: &Fleet, expected: Health) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(status) = fleet.status("a")
            && status.health == expected
        {
            assert_eq!(status.state, State::Running);
            return;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn watchdog_reauthenticates_without_restarting_or_quitting() {
    let tmp = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", tmp.path(), false);
    fleet.execute("a", Action::Start).unwrap();
    let dir = tmp.path().join("work");
    let lease = fs::read(dir.join(".runtime-owner")).unwrap();
    fs::write(dir.join("mode"), "offline").unwrap();
    fleet
        .configure(
            "a",
            Policy {
                autostart: false,
                watchdog: Some(Duration::from_millis(150)),
            },
        )
        .unwrap();
    wait_health(&fleet, Health::Unreachable);
    fs::write(dir.join("mode"), "").unwrap();
    wait_health(&fleet, Health::Healthy);
    fleet.configure("a", Policy::default()).unwrap();
    assert_eq!(lease, fs::read(dir.join(".runtime-owner")).unwrap());
    assert!(!dir.join("quit").exists());
    fleet.execute("a", Action::Stop).unwrap();
}

#[test]
fn console_is_scoped_and_cannot_bypass_publication() {
    let tmp = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", tmp.path(), false);
    fleet.execute("a", Action::Start).unwrap();
    assert_eq!(fleet.console("a", "/time").unwrap(), "Local time 12:00");
    assert_eq!(fleet.console("a", "/seed").unwrap(), "[redacted]");
    assert!(fleet.console("b", "/save").is_err());
    for command in [
        "/save ../other",
        "/server-save x",
        "/quit",
        "/load foo",
        "/shout hi\n/quit",
        "/c game.server_save()",
        "/ban other",
    ] {
        assert!(fleet.console("a", command).is_err(), "{command}");
    }
    let root = tmp.path().join("work");
    fs::write(root.join("mode"), "reject").unwrap();
    assert!(fleet.console("a", "/save").is_err());
    assert_eq!(
        fs::read(root.join("saves/World.zip")).unwrap(),
        archive(b"original")
    );
    fs::write(root.join("mode"), "").unwrap();
    for cmd in ["/save", "/server-save"] {
        assert_eq!(fleet.console("a", cmd).unwrap(), "Save published");
        assert_eq!(fleet.status("a").unwrap().state, State::Running);
    }
    assert!(!root.join("quit").exists());
    assert_eq!(
        fs::read(root.join("saves/World.zip")).unwrap(),
        archive(b"replacement")
    );
    fleet.execute("a", Action::Stop).unwrap();
}

#[test]
fn live_log_cursors_cannot_cross_instances_or_generations() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", a.path(), true);
    add(&mut fleet, "b", b.path(), true);
    fleet.bulk(Action::Autostart, |_, r| {
        assert_eq!(r.unwrap(), Outcome::Started)
    });
    let mut cursor = fleet.logs("a", 32).unwrap();
    let tail = cursor.read();
    assert!(tail.lines.iter().any(|s| s.as_ref() == "[redacted]"));
    assert!(
        !tail
            .lines
            .iter()
            .any(|s| s.contains("password") || s.contains("World.zip"))
    );
    fleet.console("b", "/shout other").unwrap();
    fleet.console("a", "/shout hello").unwrap();
    fleet.execute("a", Action::Restart).unwrap();
    fleet.console("a", "/shout next").unwrap();
    let mut lines = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let batch = cursor.read();
        lines.extend(batch.lines);
        if batch.closed {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(lines.iter().any(|s| s.contains("hello")));
    assert!(
        !lines
            .iter()
            .any(|s| s.contains("next") || s.contains("other"))
    );
    fleet.bulk(Action::Stop, |_, r| {
        assert_eq!(r.unwrap(), Outcome::Stopped)
    });
}
