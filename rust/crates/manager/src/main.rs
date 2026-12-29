use std::{env, path::Path, process::ExitCode};

mod inspect;

const USAGE: &str = "Usage: refactored inspect --source <snapshot> --dry-run";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [help] if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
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
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
