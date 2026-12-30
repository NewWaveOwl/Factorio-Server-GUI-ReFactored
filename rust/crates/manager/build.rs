use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-env-changed=REFACTORED_REVISION");
    workshop();
    if env::var_os("CARGO_FEATURE_DASHBOARD").is_none() {
        return;
    }
    let dist = Path::new("../web/dist");
    println!("cargo:rerun-if-changed=../web/dist");
    let mut files = vec![
        "index.html".to_owned(),
        "refactored_web.js".into(),
        "refactored_web_bg.wasm".into(),
    ];
    // Only bundle files tracked by the web source layout. Ignore stale dist files.
    for dir in ["../web", "../web/assets"] {
        for file in fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            if matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("css" | "png" | "svg" | "woff2" | "txt")
            ) {
                files.push(
                    path.strip_prefix("../web")
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    files.sort();
    let mut code = String::from("match path {\n");
    for name in files {
        let mime = match name.rsplit('.').next().unwrap() {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript",
            "css" => "text/css",
            "wasm" => "application/wasm",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "woff2" => "font/woff2",
            _ => "text/plain",
        };
        let path = dist
            .join(&name)
            .canonicalize()
            .expect("Run python bundle.py in rust/crates/web first");
        code.push_str(&format!(
            "{name:?} => Some(({mime:?},include_bytes!({path:?}).as_slice())),\n"
        ));
    }
    code.push_str("_ => None }");
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("assets.rs"),
        code,
    )
    .unwrap();
}

// A normal inspection build has no browser toolchain dependency.
fn workshop() {
    println!("cargo:rerun-if-env-changed=WORKSHOP_UI");
    let out = std::path::PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in [
        "index.html",
        "workshop.js",
        "workshop_bg.wasm",
        "workshop.css",
    ] {
        let bytes = if let Some(dir) = env::var_os("WORKSHOP_UI") {
            let path = std::path::PathBuf::from(dir).join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            fs::read(path).expect("build the workshop browser bundle first")
        } else {
            Vec::new()
        };
        fs::write(out.join(name), bytes).unwrap();
    }
}
