//! Trusted stand-in for --version and --dump-data, used only in offline tests.
use serde_json::{Value, json};
use std::{fs, path::Path};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--version" {
        let version =
            fs::read_to_string("game/version.fixture").unwrap_or_else(|_| "2.1.28".into());
        println!("Version: {version} (fixture)");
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
    let declarations = json!({"int-setting":{"limit":{"name":"limit","type":"int-setting",
        "setting_type":"startup","minimum_value":1,"maximum_value":5,"default_value":3}},
        "bool-setting":{"alerts":{"name":"alerts","type":"bool-setting",
        "setting_type":"runtime-global","default_value":true}}});
    fs::write(
        "script-output/mod-settings-dump.json",
        declarations.to_string(),
    )
    .unwrap();
    fs::write("script-output/data-raw-dump.json", catalog.to_string()).unwrap();
}
