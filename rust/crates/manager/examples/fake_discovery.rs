//! Trusted stand-in for --version and --dump-data, used only in offline tests.
use serde_json::{Value, json};
use std::{fs, path::Path};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--version" {
        println!("Version: 2.1.28 (fixture)");
        return;
    }
    assert_eq!(args[0], "--config");
    assert_eq!(args[2], "--mod-directory");
    assert_eq!(args[4], "--dump-data");
    let mods = Path::new(&args[3]);
    let list: Value =
        serde_json::from_slice(&fs::read(mods.join("mod-list.json")).unwrap()).unwrap();
    let startup = fs::read(mods.join("mod-settings.dat")).unwrap_or_default();
    if startup == b"fail" {
        std::process::exit(1)
    }
    let mut catalog = json!({});
    for entry in list["mods"].as_array().unwrap() {
        if entry["enabled"] == true {
            let name = entry["name"].as_str().unwrap();
            catalog["resource"][name] =
                json!({"type":"resource","name":name,"startup":startup,"unknown":{"flag":true}});
        }
    }
    fs::create_dir("script-output").unwrap();
    fs::write("script-output/data-raw-dump.json", catalog.to_string()).unwrap();
}
