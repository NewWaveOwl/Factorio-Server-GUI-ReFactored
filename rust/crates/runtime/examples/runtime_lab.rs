//! Opt-in rehearsal using only newly generated worlds and loopback ports.
#[path = "runtime_lab/control.rs"]
mod control;
use server_runtime::{State, game::Game, instance::Instance};
use std::{
    io::{self, Write},
    path::Path,
    time::Duration,
};

// Rehearsal diagnostics are best effort. A closed pipe must never abandon
// a running game or prevent the second game from completing its shutdown.
fn launch(instance: &Instance) -> io::Result<Game> {
    let mut game = Game::start(instance)?;
    let _ = writeln!(io::stdout(), "Started {:?}", game.resources()?);
    game.wait_ready(Duration::from_secs(180))?;
    let _ = writeln!(io::stdout(), "RCON ready {:?}", game.resources()?);
    Ok(game)
}

fn shutdown(mut game: Game) -> io::Result<()> {
    game.stop()?;
    game.wait_stopped(Duration::from_secs(30))?;
    let _ = writeln!(io::stdout(), "Confirmed exit after publication");
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [flag, rest @ ..] = args.as_slice() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let (control, rest) = match rest {
        [mode, config, rest @ ..] if mode == "--control" => (Some(config), rest),
        _ => (None, rest),
    };
    let [install, root, mib, mods, others @ ..] = rest else {
        return Err(io::Error::other(
            "expected --trust-game [--control CONFIG] INSTALL NEW_ROOT MIB MODS [SECOND_MODS]",
        ));
    };
    if flag != "--trust-game" || others.len() > 1 {
        return Err(io::Error::other(
            "expected explicit trust and one or two mod directories",
        ));
    }
    let cap = mib.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
    let root = Path::new(root);
    std::fs::create_dir(root)?;
    let prepare = |name: &str, pack: &str| -> io::Result<Instance> {
        let instance =
            Instance::create(Path::new(install), Path::new(pack), &root.join(name), cap)?;
        instance.generate()?;
        writeln!(io::stdout(), "Generated and validated {name}")?;
        Ok(instance)
    };
    let one = prepare("one", mods)?;
    let two = others.first().map(|m| prepare("two", m)).transpose()?;
    if let Some(config) = control {
        return control::run(config, one, two, io::BufReader::new(io::stdin()));
    }
    let mut game = launch(&one)?;
    let mut peer = two.as_ref().map(launch).transpose()?;
    game.save()?;
    let _ = writeln!(io::stdout(), "Published manual save");
    shutdown(game)?;
    if let Some(second) = peer.as_mut() {
        if second.poll()? != State::Running || second.players()?.is_empty() {
            return Err(io::Error::other("second instance lost"));
        }
        let _ = writeln!(
            io::stdout(),
            "Peer still responding {:?}",
            second.resources()?
        );
    }
    shutdown(launch(&one)?)?;
    if let (Some(second), Some(instance)) = (peer, two) {
        shutdown(second)?;
        shutdown(launch(&instance)?)?;
    }
    Ok(())
}
