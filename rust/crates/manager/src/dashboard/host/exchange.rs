//! Use the installed game's codec. The helper runs on an unpublished save only.
use super::*;

pub(super) fn validate(code: &str) -> Result<()> {
    if code.len() > 24000
        || !code
            .strip_prefix(">>>")
            .and_then(|s| s.strip_suffix("<<<"))
            .is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
            })
    {
        return Err(Error::invalid("Invalid map exchange string"));
    }
    Ok(())
}

pub(super) fn export(instance: &Instance, run: &Path, version: &str) -> Result<Value> {
    read(instance, run, version)?;
    Ok(json!({"exchange":code(run)?}))
}

pub(super) fn read(instance: &Instance, run: &Path, version: &str) -> Result<()> {
    let mut list: Value = files::json(run, "mods/mod-list.json", INVALID)?;
    let mods = list["mods"].as_array_mut().ok_or(Error::invalid(INVALID))?;
    let name = "fsm-export-exchange";
    if mods.iter().any(|row| row["name"] == name) {
        return Err(Error::invalid(INVALID));
    }
    mods.push(json!({"name":name,"enabled":true}));
    let root = files::directory(run, "mods")?;
    let dir = root.join(name);
    fs::create_dir(&dir)?;
    let series = version.rsplit_once('.').ok_or(Error::invalid(INVALID))?.0;
    fs::write(dir.join("info.json"),json!({"name":name,"title":"Offline map exchange","author":"Server ReFactored","version":"1.0.0","factorio_version":series}).to_string())?;
    fs::write(
        dir.join("control.lua"),
        r#"script.on_init(function()
        local code = game.get_map_exchange_string()
        helpers.write_file("exchange.txt",code)
        helpers.write_file("seed.txt",tostring(helpers.parse_map_exchange_string(code).map_gen_settings.seed))
    end)"#,
    )?;
    fs::write(
        files::file(&root, "mod-list.json", INVALID)?,
        serde_json::to_vec(&list)?,
    )?;
    instance
        .sample_save()
        .map_err(|_| Error::invalid("Map exchange export failed"))
}

pub(super) fn code(run: &Path) -> Result<String> {
    let code = String::from_utf8(files::json_bytes(
        run,
        "script-output/exchange.txt",
        INVALID,
    )?)
    .map_err(|_| Error::invalid(INVALID))?;
    let code = code.split_whitespace().collect::<String>();
    validate(&code)?;
    Ok(code)
}
