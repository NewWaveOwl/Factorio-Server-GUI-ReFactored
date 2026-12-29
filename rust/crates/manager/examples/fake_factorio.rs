//! Scripted child for process tests. No RCON, file access or actual game required.
use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "3.00 Loading map saves/Factory.zip: 12345 bytes.")?;
    out.flush()?;
    for command in io::stdin().lock().lines() {
        let line = command?;
        let (verb, path) = line.split_once(' ').unwrap_or((&line, "saves/Factory.zip"));
        match verb {
            "start" => writeln!(out, "4.21 Info AppManager.cpp:437: Saving game as {path}")?,
            "finish" => writeln!(out, "4.22 Info AppManagerStates.cpp:2146: Saving finished")?,
            "fail" => writeln!(
                out,
                "4.22 Error ParallelScenarioSaver.cpp:158: Saving scenario failed"
            )?,
            "ack" => writeln!(out, "Saving the map")?,
            "interrupt" => std::process::exit(1),
            "quit" => break,
            _ => return Err(io::Error::other("unknown fixture event")),
        }
        out.flush()?;
    }
    Ok(())
}
