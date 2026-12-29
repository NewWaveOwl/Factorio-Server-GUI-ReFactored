// A normal inspection build has no browser toolchain dependency.
fn main() {
    println!("cargo:rerun-if-env-changed=WORKSHOP_UI");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for name in [
        "index.html",
        "workshop.js",
        "workshop_bg.wasm",
        "workshop.css",
    ] {
        let bytes = if let Some(dir) = std::env::var_os("WORKSHOP_UI") {
            let path = std::path::PathBuf::from(dir).join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            std::fs::read(path).expect("build the workshop browser bundle first")
        } else {
            Vec::new()
        };
        std::fs::write(out.join(name), bytes).unwrap();
    }
}
