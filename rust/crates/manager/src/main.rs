use std::{env, path::Path, process::ExitCode};

#[cfg(feature = "dashboard")]
mod dashboard;
mod discovery;
mod inspect;
mod migration;
mod mods;
mod tree;
mod workshop;
mod worlds;

const USAGE: &str = "Usage: refactored inspect --source <snapshot> --dry-run
       refactored import --source <snapshot> --destination <new-lab>
       refactored verify-login --destination <lab>  (JSON on stdin)
       refactored discover --source <snapshot> --server <id> --cache <directory> --trust-game
       refactored workshop --source <snapshot> --lab <new-directory> --trust-game
       refactored workshop --lab <existing-directory> --trust-game
       refactored worlds --lab <private-directory> [--trust-game]  (JSON on stdin)
       refactored runtime --trust-game [--control CONFIG] INSTALL NEW_ROOT MIB MODS [SECOND_MODS]
       refactored worlds --lab <private-directory> --watch";

fn output(result: inspect::Check<impl serde::Serialize>) -> ExitCode {
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg_attr(feature = "dashboard", tokio::main)]
#[cfg_attr(
    not(feature = "dashboard"),
    tokio::main(flavor = "multi_thread", worker_threads = 2)
)]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, flag, source, dest, lab, trust]
            if cmd == "workshop"
                && flag == "--source"
                && dest == "--lab"
                && trust == "--trust-game"
                && !source.is_empty()
                && !lab.is_empty() =>
        {
            output(workshop::serve(Some(Path::new(source)), Path::new(lab)).await)
        }
        [cmd, dest, lab, trust]
            if cmd == "workshop"
                && dest == "--lab"
                && trust == "--trust-game"
                && !lab.is_empty() =>
        {
            output(workshop::serve(None, Path::new(lab)).await)
        }
        [cmd, flag, dir, watch]
            if cmd == "worlds" && flag == "--lab" && !dir.is_empty() && watch == "--watch" =>
        {
            output(worlds::watch(Path::new(dir)))
        }
        [cmd, flag, dir, rest @ ..]
            if cmd == "worlds"
                && flag == "--lab"
                && !dir.is_empty()
                && (rest.is_empty() || matches!(rest, [v] if v == "--trust-game")) =>
        {
            output(worlds::run(Path::new(dir), !rest.is_empty()))
        }
        [cmd, args @ ..] if cmd == "runtime" => {
            let Some(args) = args
                .iter()
                .map(|s| s.to_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
            else {
                return ExitCode::FAILURE;
            };
            match server_runtime::rehearsal::run(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Runtime rehearsal failed: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        [version] if version == "--version" => {
            println!(
                "refactored {} {}",
                env!("CARGO_PKG_VERSION"),
                option_env!("REFACTORED_REVISION").unwrap_or("development")
            );
            ExitCode::SUCCESS
        }
        [help] if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            #[cfg(feature = "dashboard")]
            println!("{}", dashboard::HELP);
            ExitCode::SUCCESS
        }
        #[cfg(feature = "dashboard")]
        [cmd, args @ ..] if cmd == "dashboard" => output(dashboard::run(args).await),
        [cmd, flag, path, mode]
            if cmd == "inspect"
                && flag == "--source"
                && !path.is_empty()
                && mode == "--dry-run" =>
        {
            let report = inspect::snapshot(Path::new(path)).await;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("serializable report")
            );
            if report.ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        [cmd, flag, src, dest, path]
            if cmd == "import"
                && flag == "--source"
                && dest == "--destination"
                && !src.is_empty()
                && !path.is_empty() =>
        {
            output(migration::import(Path::new(src), Path::new(path)).await)
        }
        [cmd, flag, path]
            if cmd == "verify-login" && flag == "--destination" && !path.is_empty() =>
        {
            output(migration::verify_login(Path::new(path)).await)
        }
        [cmd, flag, src, server, id, cache, dir, trust]
            if cmd == "discover"
                && flag == "--source"
                && !src.is_empty()
                && server == "--server"
                && !id.is_empty()
                && cache == "--cache"
                && !dir.is_empty()
                && trust == "--trust-game" =>
        {
            let Some(id) = id.to_str() else {
                return ExitCode::from(2);
            };
            output(discovery::discover(Path::new(src), id, Path::new(dir)).await)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
