//! Trusted, local stdin only. Never expose this dispatcher as a network API.
use serde::Deserialize;
use server_runtime::{
    Selection,
    fleet::{Action, Fleet, Policy},
    instance::Instance,
    logs::LogCursor,
};
use std::collections::BTreeMap;
use std::{
    fs,
    io::{self, BufRead},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Config {
    autostart: bool,
    watchdog_seconds: u32,
    save: Option<String>,
}

fn selection(name: &str) -> Selection {
    if name == "Load Latest" {
        Selection::Latest
    } else {
        Selection::Named(name.into())
    }
}

fn register(fleet: &mut Fleet, id: &str, instance: Instance, config: Config) -> io::Result<()> {
    let interval = config.watchdog_seconds;
    fleet.register(
        id,
        instance,
        config.save.as_deref().map(selection).unwrap_or_default(),
        Policy {
            autostart: config.autostart,
            watchdog: (interval != 0).then_some(Duration::from_secs(interval.into())),
        },
    )
}

fn print_batch(id: &str, logs: &mut LogCursor) -> bool {
    let batch = logs.read();
    if batch.missed > 0 {
        println!("[{id}] {} lines missed", batch.missed);
    }
    for line in batch.lines {
        println!("[{id}] {line}");
    }
    batch.closed
}

fn follow(id: String, mut logs: LogCursor) -> mpsc::Sender<()> {
    let (stop, rx) = mpsc::channel();
    thread::spawn(move || {
        while !print_batch(&id, &mut logs) {
            if !matches!(
                rx.recv_timeout(Duration::from_millis(150)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
    });
    stop
}

fn all(fleet: &mut Fleet, action: Action) -> bool {
    let mut success = true;
    let report = |id: &str, result| match result {
        Ok(outcome) => println!("{id} {outcome:?}"),
        Err(e) => {
            success = false;
            eprintln!("{id} {e}");
        }
    };
    if action == Action::Stop {
        fleet.shutdown(report);
    } else {
        fleet.bulk(action, report);
    }
    success
}

fn dispatch(
    fleet: &mut Fleet,
    line: &str,
    stream: &mut Option<mpsc::Sender<()>>,
) -> io::Result<()> {
    let (id, cmd) = line.split_once(' ').ok_or(io::ErrorKind::InvalidInput)?;
    let action = match cmd {
        "start" => Action::Start,
        "save" => Action::Save,
        "stop" => Action::Stop,
        "restart" => Action::Restart,
        "status" => {
            println!("{id} {:?}", fleet.status(id)?);
            return Ok(());
        }
        "logs" => {
            print_batch(id, &mut fleet.logs(id, 25)?);
            return Ok(());
        }
        "follow" => {
            *stream = Some(follow(id.into(), fleet.logs(id, 10)?));
            return Ok(());
        }
        cmd if cmd.starts_with('/') => {
            let reply = fleet.console(id, cmd)?;
            if reply.is_empty() {
                println!("{id} Command returned no text");
            } else {
                println!("{id} {reply}");
            }
            return Ok(());
        }
        cmd if cmd.starts_with("select ") => return fleet.select(id, selection(&cmd[7..])),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    if id == "all" {
        all(fleet, action);
    } else {
        println!("{id} {:?}", fleet.execute(id, action)?);
    }
    Ok(())
}

pub fn run(
    config: &str,
    one: Instance,
    two: Option<Instance>,
    input: impl BufRead,
) -> io::Result<()> {
    let mut settings: BTreeMap<String, Config> = if config == "-" {
        BTreeMap::new()
    } else {
        serde_json::from_slice(&fs::read(config)?)?
    };
    let mut fleet = Fleet::default();
    register(
        &mut fleet,
        "one",
        one,
        settings.remove("one").unwrap_or_default(),
    )?;
    if let Some(instance) = two {
        register(
            &mut fleet,
            "two",
            instance,
            settings.remove("two").unwrap_or_default(),
        )?;
    }
    if !settings.is_empty() {
        return Err(io::Error::other("unknown instance in lab configuration"));
    }
    all(&mut fleet, Action::Autostart);
    println!(
        "Use one or two with status, start, save, stop, restart, select NAME, logs, follow or /players. Use all for lifecycle actions. exit saves and stops all."
    );
    session(&mut fleet, input)
}

fn session(fleet: &mut Fleet, input: impl BufRead) -> io::Result<()> {
    let mut stream = None;
    for input in input.lines() {
        let line = match input {
            Ok(line) => line,
            Err(error) => return close(fleet, Err(error)),
        };
        match line.as_str() {
            "unfollow" => stream = None,
            "exit" => {
                if all(fleet, Action::Stop) {
                    return Ok(());
                }
                eprintln!("Shutdown incomplete. Check status before retrying.");
            }
            _ => {
                if let Err(error) = dispatch(fleet, &line, &mut stream) {
                    eprintln!("Command failed: {error}");
                }
            }
        }
    }
    close(fleet, Ok(()))
}

// EOF and terminal errors both end this operator session.
fn close(fleet: &mut Fleet, input_result: io::Result<()>) -> io::Result<()> {
    if all(fleet, Action::Stop) {
        input_result
    } else {
        if let Err(error) = input_result {
            eprintln!("Console input failed: {error}");
        }
        Err(io::Error::other(
            "input closed with unresolved games. Inspect the ownership markers",
        ))
    }
}
