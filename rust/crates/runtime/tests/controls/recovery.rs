use super::{add, archive, prepare, wait_health};
use crate::control;
use server_runtime::{
    Selection, State,
    fleet::{Action, Fleet, Health, Outcome, Policy},
};
use std::{fs, io, path::Path, time::Duration};

fn enable_watchdog(fleet: &Fleet) {
    fleet
        .configure(
            "a",
            Policy {
                autostart: true,
                watchdog: Some(Duration::from_millis(150)),
            },
        )
        .unwrap();
}

fn interrupted(dir: &Path) -> (Fleet, String) {
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", dir, true);
    let work = dir.join("work");
    fs::write(work.join("mode"), "offline").unwrap();
    assert!(fleet.execute("a", Action::Autostart).is_err());
    assert_eq!(fleet.status("a").unwrap().state, State::Starting);
    let marker = fs::read_to_string(work.join(".runtime-owner")).unwrap();
    fs::write(work.join("mode"), "").unwrap();
    (fleet, marker)
}

#[test]
fn watchdog_recovers_the_original_starting_process() {
    let tmp = tempfile::tempdir().unwrap();
    let (fleet, marker) = interrupted(tmp.path());
    let dir = tmp.path().join("work");
    enable_watchdog(&fleet);
    wait_health(&fleet, Health::Healthy);
    fleet.configure("a", Policy::default()).unwrap();
    let startup = marker.lines().last().unwrap();
    let pid = startup.strip_suffix(" starting").unwrap();
    assert_eq!(
        fs::read_to_string(dir.join(".runtime-owner")).unwrap(),
        format!("{marker}{pid} running\n")
    );
    fleet.execute("a", Action::Stop).unwrap();
    assert!(dir.join("quit").exists());
    assert!(!dir.join(".runtime-owner").exists());
}

#[test]
fn start_retries_readiness_without_reselecting_latest() {
    let tmp = tempfile::tempdir().unwrap();
    let (fleet, marker) = interrupted(tmp.path());
    let dir = tmp.path().join("work");
    fs::write(dir.join("saves/Another.zip"), archive(b"other")).unwrap();
    assert_eq!(fleet.execute("a", Action::Start).unwrap(), Outcome::Started);
    assert!(
        fs::read_to_string(dir.join(".runtime-owner"))
            .unwrap()
            .starts_with(&marker)
    );
    assert_eq!(
        fleet.status("a").unwrap().selection,
        Selection::Named("World.zip".into())
    );
    fleet.execute("a", Action::Stop).unwrap();
    assert_eq!(
        fs::read(dir.join("saves/Another.zip")).unwrap(),
        archive(b"other")
    );
}

#[test]
fn bulk_stop_recovers_readiness_before_publication() {
    let tmp = tempfile::tempdir().unwrap();
    let (fleet, _) = interrupted(tmp.path());
    let dir = tmp.path().join("work");
    fleet.bulk(Action::Stop, |_, result| {
        assert_eq!(result.unwrap(), Outcome::Stopped);
    });
    assert_eq!(
        fs::read(dir.join("saves/World.zip")).unwrap(),
        archive(b"replacement")
    );
    assert!(dir.join("quit").exists());
    assert!(!dir.join(".runtime-owner").exists());
}

#[test]
fn failed_recovery_preserves_the_marker_and_original_world() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut fleet, marker) = interrupted(tmp.path());
    let dir = tmp.path().join("work");
    fs::write(dir.join("mode"), "offline").unwrap();
    fleet.shutdown(|_, result| assert!(result.is_err()));
    let status = fleet.status("a").unwrap();
    assert_eq!(status.state, State::Starting);
    assert_eq!(status.health, Health::Unreachable);
    assert_eq!(
        fs::read_to_string(dir.join(".runtime-owner")).unwrap(),
        marker
    );
    assert_eq!(
        fs::read(dir.join("saves/World.zip")).unwrap(),
        archive(b"original")
    );
    assert!(!dir.join("quit").exists());
    fs::write(dir.join("mode"), "").unwrap();
    fleet.shutdown(|_, result| assert_eq!(result.unwrap(), Outcome::Stopped));
    assert!(!dir.join(".runtime-owner").exists());
}

#[test]
fn console_shutdown_waits_for_a_probe_while_the_peer_exits() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", a.path(), true);
    add(&mut fleet, "b", b.path(), true);
    fleet.bulk(Action::Start, |_, r| {
        assert_eq!(r.unwrap(), Outcome::Started)
    });
    let dir = a.path().join("work");
    fs::write(dir.join("mode"), "hold-probe").unwrap();
    enable_watchdog(&fleet);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !dir.join("waiting").exists() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fleet.status("a").unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let mut stopped = Vec::new();
    fleet.shutdown(|id, result| {
        assert_eq!(result.unwrap(), Outcome::Stopped);
        stopped.push(id.to_owned());
        if id == "b" {
            fs::write(dir.join("proceed"), []).unwrap();
        }
    });
    assert_eq!(stopped, ["b", "a"]);
    assert!(!dir.join(".runtime-owner").exists());
}

#[test]
fn malformed_console_input_still_publishes_and_confirms_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let instance = prepare(tmp.path(), 0);
    instance.generate().unwrap();
    let dir = tmp.path().join("work");
    let result = control::run("-", instance, None, &b"one start\n\xff\n"[..]);
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert!(dir.join("quit").exists());
    assert!(!dir.join(".runtime-owner").exists());
    assert_eq!(
        fs::read(dir.join("saves/World.zip")).unwrap(),
        archive(b"replacement")
    );
}

#[test]
fn latest_breaks_equal_timestamps_by_ascending_filename() {
    let tmp = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::default();
    add(&mut fleet, "a", tmp.path(), false);
    let dir = tmp.path().join("work/saves");
    let time = fs::metadata(dir.join("World.zip"))
        .unwrap()
        .modified()
        .unwrap()
        + Duration::from_secs(10);
    for name in ["Z.zip", "A.zip"] {
        let path = dir.join(name);
        fs::write(&path, archive(name.as_bytes())).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    fleet.execute("a", Action::Start).unwrap();
    let selected = fleet.status("a").unwrap().selection;
    fleet.execute("a", Action::Stop).unwrap();
    assert_eq!(selected, Selection::Named("A.zip".into()));
}
