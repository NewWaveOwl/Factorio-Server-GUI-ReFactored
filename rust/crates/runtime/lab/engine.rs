//! Test-only Factorio stand-in. One loopback client at a time. Only accepts
//! the generated lab command set and writes predefined fixture bytes.
use std::{
    env, fs,
    io::{self, Read, Write},
    net::{SocketAddrV4, TcpListener, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

fn argument(key: &str) -> String {
    env::args().skip_while(|a| a != key).nth(1).unwrap()
}

fn preview(source: &Path) -> io::Result<()> {
    let dest = argument("--generate-map-preview");
    if env::args().any(|arg| arg == "--map-gen-seed-max") {
        let first: u32 = argument("--map-gen-seed").parse().unwrap();
        let last: u32 = argument("--map-gen-seed-max").parse().unwrap();
        assert_eq!(first.checked_add(6), Some(last));
        for seed in (first..=last).step_by(2) {
            fs::copy(source, Path::new(&dest).join(format!("{seed}.png")))?;
            if seed == first && Path::new("mods/slow-batch").is_file() {
                std::thread::sleep(Duration::from_millis(750));
            }
        }
    } else {
        fs::copy(source, dest)?;
    }
    Ok(())
}

fn receive(s: &mut TcpStream) -> io::Result<(i32, i32, String)> {
    let mut buf = [0; 4];
    s.read_exact(&mut buf)?;
    let n = u32::from_le_bytes(buf) as usize;
    if !(10..=4096).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; n];
    s.read_exact(&mut data)?;
    Ok((
        i32::from_le_bytes(data[..4].try_into().unwrap()),
        i32::from_le_bytes(data[4..8].try_into().unwrap()),
        String::from_utf8_lossy(&data[8..n - 2]).into_owned(),
    ))
}

fn respond(s: &mut TcpStream, id: i32, kind: i32, msg: &str) -> io::Result<()> {
    for n in [msg.len() as i32 + 10, id, kind] {
        s.write_all(&n.to_le_bytes())?;
    }
    s.write_all(msg.as_bytes())?;
    s.write_all(&[0, 0])
}

fn wait_for_peer() -> io::Result<()> {
    fs::write("waiting", [])?;
    let until = Instant::now() + Duration::from_secs(4);
    while !Path::new("proceed").exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn serve(mut s: TcpStream) -> io::Result<bool> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_nodelay(true)?;
    let (id, kind, pass) = receive(&mut s)?;
    if kind != 3 || pass != argument("--rcon-password") {
        return Ok(false);
    }
    respond(&mut s, id, 0, "")?;
    respond(&mut s, id, 2, "")?;
    let mut change_on_probe = false;
    while let Ok((id, 2, cmd)) = receive(&mut s) {
        if cmd == "/players online count" {
            let mode = fs::read_to_string("mode").unwrap_or_default();
            match mode.as_str() {
                "offline" => return Ok(false),
                "hold-probe" => wait_for_peer()?,
                _ => {}
            }
            if change_on_probe || mode == "change-during-players" {
                println!("4.3 Loading map Other.zip: 100 bytes.");
                io::stdout().flush()?;
                // Hold the reply while the independent stdout reader receives the event.
                std::thread::sleep(Duration::from_millis(100));
            }
            respond(&mut s, id, 0, "Online players (0):")?;
        } else if let Some(message) = cmd.strip_prefix("/shout ") {
            println!("[SHOUT] {message}");
            io::stdout().flush()?;
            respond(&mut s, id, 0, "Broadcast sent")?;
        } else if cmd == "/time" {
            respond(&mut s, id, 0, "Local time 12:00")?;
        } else if cmd == "/seed" {
            respond(&mut s, id, 0, &argument("--rcon-password"))?;
        } else if cmd == "/quit" {
            // Simulate an exporter heartbeat from the outgoing process after
            // restart was requested, before the next process acquires its lease.
            if let Ok(frame) = fs::read("final-heartbeat") {
                fs::write("script-output/fsm-telemetry.json", frame)?;
            }
            fs::write("quit", [])?;
            return Ok(true);
        } else if let Some(name) = cmd.strip_prefix("/server-save ") {
            let token = name
                .strip_prefix(".fsm-save-")
                .and_then(|n| n.strip_suffix("/World.zip"))
                .unwrap();
            assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()));
            let path = env::current_dir()?.join("saves").join(name);
            let mode = fs::read_to_string("mode").unwrap_or_default();
            change_on_probe = mode == "change-on-probe";
            if mode == "change-world" {
                println!("3.9 Loading map Other.zip: 100 bytes.");
                io::stdout().flush()?;
                respond(&mut s, id, 0, "Saving the map")?;
                continue;
            }
            respond(&mut s, id + 1, 0, "Saving the map")?;
            if mode == "wait-for-peer" {
                wait_for_peer()?;
                respond(&mut s, id, 0, "Failed to save")?;
                continue;
            }
            if mode == "reject" {
                respond(&mut s, id, 0, "Failed to save")?;
                continue;
            }
            if mode == "early" {
                respond(&mut s, id, 0, "Saving the map")?;
            }
            println!(
                "4.0 Info AppManager.cpp:12: Saving game as {}",
                path.display()
            );
            fs::copy("next.zip", &path)?;
            println!("4.1 Info AppManagerStates.cpp:6: Saving finished");
            if mode == "late-failure" {
                println!("4.2 Error ParallelScenarioSaver.cpp:158: Saving scenario failed");
            }
            io::stdout().flush()?;
            if mode == "disconnect" {
                return Ok(false);
            }
            if mode != "early" {
                respond(&mut s, id, 0, "Saving the map")?;
            }
            if mode == "lost-before-publish" {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

fn main() -> io::Result<()> {
    if env::args().any(|a| a == "--version") {
        println!("Version: 2.1.28 (scripted engine)");
        return Ok(());
    }
    // Vanilla jobs intentionally create a clean mod directory. Their test
    // data lives with the installation, just as the base game's data does.
    if !Path::new("mods/lab-fixture").is_file() && Path::new("mods/mod-list.json").is_file() {
        let exe = env::current_exe()?;
        let base = exe.ancestors().nth(3).unwrap().join("data/lab-vanilla");
        if base.join("lab-fixture").is_file() {
            if env::args().any(|a| a == "--dump-data") {
                fs::create_dir("script-output")?;
                fs::copy(
                    base.join("catalog.json"),
                    "script-output/data-raw-dump.json",
                )?;
                return Ok(());
            }
            if env::args().any(|a| a == "--generate-map-preview") {
                preview(&base.join("preview.png"))?;
                return Ok(());
            }
        }
    }
    if Path::new("mods/lab-fixture").is_file() {
        if env::args().any(|a| a == "--scenario2map") {
            let id = argument("--scenario2map");
            let dest = Path::new("saves").join(format!("{id}.zip"));
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy("mods/world.bin", dest)?;
            return Ok(());
        }
        if env::args().any(|a| a == "--benchmark") {
            assert!(Path::new(&argument("--benchmark")).is_file());
            assert_eq!(argument("--benchmark-ticks"), "1");
            if Path::new("mods/fsm-export-exchange/control.lua").is_file() {
                if Path::new("mods/hold-reader").is_file() {
                    fs::write("reader-started", b"")?;
                    for _ in 0..1200 {
                        if Path::new("finish-reader").exists() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
                fs::create_dir_all("script-output")?;
                fs::write("script-output/seed.txt", "314159")?;
                fs::write("script-output/exchange.txt", ">>>Zml4dHVyZQ==<<<")?;
                return Ok(());
            }
            if !Path::new("mods/fsm-save-reader_0.1.0/control.lua").is_file() {
                return Ok(());
            }
            fs::create_dir_all("script-output")?;
            fs::copy(
                "mods/fsm-telemetry.json",
                "script-output/fsm-save-report.json",
            )?;
            return Ok(());
        }
        if env::args().any(|a| a == "--dump-data") {
            fs::create_dir("script-output")?;
            if Path::new("mods/settings.json").is_file() {
                fs::copy("mods/settings.json", "script-output/mod-settings-dump.json")?;
            }
            fs::copy("mods/catalog.json", "script-output/data-raw-dump.json")?;
            return Ok(());
        }
        if env::args().any(|a| a == "--generate-map-preview") {
            if env::args().any(|a| a == "--exchange-string") {
                assert_eq!(argument("--exchange-string"), ">>>Zml4dHVyZQ==<<<");
            } else {
                assert!(Path::new(&argument("--map-gen-settings")).is_file());
            }
            if Path::new("mods/hold-preview").is_file() {
                fs::write("preview-started", b"")?;
                for _ in 0..1200 {
                    if Path::new("finish-preview").exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            preview(Path::new("mods/preview.png"))?;
            return Ok(());
        }
        if env::args().any(|a| a == "--exchange-string") {
            assert_eq!(argument("--exchange-string"), ">>>Zml4dHVyZQ==<<<");
            assert!(!Path::new("mods/fsm-export-exchange").exists());
            if env::args().any(|a| a == "--map-gen-seed") {
                let seed = argument("--map-gen-seed").parse::<u32>().unwrap();
                assert_ne!(seed, 314159);
            }
        }
        fs::copy("mods/world.bin", "seed.zip")?;
        fs::copy("mods/world.bin", "next.zip")?;
    } else {
        assert!(Path::new("lab-fixture").is_file());
    }
    if env::args().any(|a| a == "--create") {
        fs::copy("seed.zip", argument("--create"))?;
        return Ok(());
    }
    let addr = argument("--rcon-bind").parse::<SocketAddrV4>().unwrap();
    assert!(addr.ip().is_loopback() && argument("--bind") == "127.0.0.1");
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    println!("--rcon-password {}", argument("--rcon-password"));
    println!("1.2 Loading map {}: 42 bytes.", argument("--start-server"));
    println!("Lab ready");
    io::stdout().flush()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if Path::new("exit-fixture").exists() {
            return Ok(());
        }
        if fs::remove_file("autosave-request").is_ok() {
            println!("3.1 Info AppManager.cpp:313: Saving to _autosave1 (blocking).");
            fs::copy("next.zip", "saves/_autosave1.zip")?;
            println!("3.2 Info AppManagerStates.cpp:2146: Saving finished");
            io::stdout().flush()?;
        }
        if fs::remove_file("last-player-left").is_ok() {
            let world = argument("--start-server");
            println!("4.0 Info ServerMultiplayerManager.cpp:1230: Auto saving map as {world}");
            println!("4.1 Info AppManager.cpp:437: Saving game as {world}");
            fs::copy("next.zip", "disconnect.tmp")?;
            fs::rename("disconnect.tmp", world)?;
            println!("4.2 Info AppManagerStates.cpp:2146: Saving finished");
            io::stdout().flush()?;
        }
        if fs::remove_file("reload-request").is_ok() {
            println!("4.4 Loading map Replacement.zip: 123 bytes.");
            println!("New world contents");
            io::stdout().flush()?;
        }
        match listener.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                if serve(s).unwrap_or(false) {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
