//! Trusted, local stdin only. Never expose this dispatcher as a network API.
use serde::Deserialize;
use server_runtime::{
    Selection,
    fleet::{Action, Fleet, Outcome, Policy},
    instance::Instance,
    logs::LogCursor,
};
use std::collections::BTreeMap;
use std::{
    fs,
    io::{self, BufRead, Write},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Config {
    autostart: bool,
    dashboard_instance: Option<String>,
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
    )?;
    if let Some(key) = config.dashboard_instance {
        fleet.enable_dashboard(id, key)?;
    }
    Ok(())
}

fn print_batch(id: &str, logs: &mut LogCursor) -> io::Result<bool> {
    let batch = logs.read();
    let mut out = io::stdout().lock();
    if batch.missed > 0 {
        writeln!(out, "[{id}] {} lines missed", batch.missed)?;
    }
    for line in batch.lines {
        writeln!(out, "[{id}] {line}")?;
    }
    out.flush()?;
    Ok(batch.closed)
}

// A failed log write must wake the operator loop even when stdin is idle.
type Event = io::Result<Option<String>>;

fn follow(
    id: String,
    mut logs: LogCursor,
    events: mpsc::SyncSender<Event>,
) -> io::Result<mpsc::Sender<()>> {
    let (stop, rx) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        loop {
            match print_batch(&id, &mut logs) {
                Ok(true) => break,
                Err(e) => {
                    let _ = events.send(Err(e));
                    break;
                }
                Ok(false) => {}
            }
            if !matches!(
                rx.recv_timeout(Duration::from_millis(150)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
    })?;
    Ok(stop)
}

fn batch(fleet: &mut Fleet, action: Action, output: &mut io::Result<()>) -> Vec<String> {
    let mut failed = Vec::new();
    let report = |id: &str, result: io::Result<Outcome>| {
        // Always consume every result, even if the first report broke the pipe.
        if result.is_err() {
            failed.push(id.to_owned());
        }
        if output.is_ok() {
            *output = match result {
                Ok(outcome) => writeln!(io::stdout(), "{id} {outcome:?}"),
                Err(e) => writeln!(io::stderr(), "{id} {e}"),
            };
        }
    };
    if action == Action::Stop {
        fleet.shutdown(report);
    } else {
        fleet.bulk(action, report);
    }
    failed
}

fn all(fleet: &mut Fleet, action: Action) -> io::Result<()> {
    let mut output = Ok(());
    batch(fleet, action, &mut output);
    output
}

// Command failures are recoverable. Only terminal or worker failures end the session.
fn dispatch(
    fleet: &mut Fleet,
    line: &str,
    stream: &mut Option<mpsc::Sender<()>>,
    events: &mpsc::SyncSender<Event>,
) -> io::Result<()> {
    let Some((id, cmd)) = line.split_once(' ') else {
        return writeln!(io::stderr(), "Expected an instance and command");
    };
    let result = match cmd {
        "status" => fleet.status(id).map(|s| format!("{s:?}")),
        "logs" | "follow" => match fleet.logs(id, if cmd == "logs" { 25 } else { 10 }) {
            Ok(mut logs) => {
                if cmd == "logs" {
                    print_batch(id, &mut logs)?;
                } else {
                    *stream = Some(follow(id.into(), logs, events.clone())?);
                }
                return Ok(());
            }
            Err(e) => Err(e),
        },
        cmd if cmd.starts_with('/') => fleet.console(id, cmd).map(|reply| {
            if reply.is_empty() {
                "Command returned no text".into()
            } else {
                reply
            }
        }),
        cmd if cmd.starts_with("select ") => fleet
            .select(id, selection(&cmd[7..]))
            .map(|()| "Selected".into()),
        _ => {
            let action = match cmd {
                "start" => Action::Start,
                "save" => Action::Save,
                "stop" => Action::Stop,
                "restart" => Action::Restart,
                _ => return writeln!(io::stderr(), "Unknown command"),
            };
            if id == "all" {
                return all(fleet, action);
            }
            fleet
                .execute(id, action)
                .map(|outcome| format!("{outcome:?}"))
        }
    };
    match result {
        Ok(reply) => writeln!(io::stdout(), "{id} {reply}"),
        Err(e) => writeln!(io::stderr(), "Command failed: {e}"),
    }
}

pub fn run(
    config: &str,
    one: Instance,
    two: Option<Instance>,
    input: impl BufRead + Send + 'static,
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
    session(&mut fleet, input)
}

fn start(fleet: &mut Fleet) -> io::Result<()> {
    all(fleet, Action::Autostart)?;
    writeln!(
        io::stdout(),
        "Use one or two with status, start, save, stop, restart, select NAME, logs, follow or /players. Use all for lifecycle actions. exit saves and stops all."
    )
}

fn session(fleet: &mut Fleet, input: impl BufRead + Send + 'static) -> io::Result<()> {
    let (events, rx) = mpsc::sync_channel(0);
    let tx = events.clone();
    thread::Builder::new().spawn(move || {
        for line in input.lines() {
            let failed = line.is_err();
            if tx.send(line.map(Some)).is_err() || failed {
                return;
            }
        }
        let _ = tx.send(Ok(None));
    })?;
    let mut stream = None;
    let mut terminal = start(fleet);
    loop {
        // Keep all fallible terminal work inside this loop. A read, write or
        // live-log error must still pass through the same shutdown as EOF.
        fleet.publish_dashboard();
        let event = match terminal {
            Err(error) => Err(error),
            Ok(()) => match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(error) => Err(io::Error::other(error)),
            },
        };
        match event {
            Ok(Some(line)) if line == "unfollow" => {
                stream = None;
                terminal = Ok(());
            }
            Ok(Some(line)) if line != "exit" && line != "all stop" => {
                terminal = dispatch(fleet, &line, &mut stream, &events);
            }
            end => {
                let interactive = matches!(end, Ok(Some(_)));
                let stop_only = matches!(&end, Ok(Some(line)) if line == "all stop");
                terminal = end.map(|_| ());
                let unresolved = batch(fleet, Action::Stop, &mut terminal);
                fleet.publish_dashboard();
                if stop_only && terminal.is_ok() {
                    continue;
                }
                if unresolved.is_empty() {
                    return terminal;
                }
                if !interactive || terminal.is_err() {
                    return Err(io::Error::other(format!(
                        "console closed with unresolved games {}. Inspect ownership markers",
                        unresolved.join(", ")
                    )));
                }
                writeln!(
                    io::stderr(),
                    "Shutdown incomplete. Check status before retrying."
                )?;
            }
        }
    }
}
