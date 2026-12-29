use crate::{
    inspect::{Check, Config, files},
    tree,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, path::Path};

const INVALID: &str = "invalid or ambiguous rehearsal configuration";
fn object(root: &Path, name: &str) -> Check<Value> {
    let value: Value = files::json(root, name, INVALID)?;
    if !value.is_object() {
        return Err(INVALID);
    }
    Ok(value)
}

fn take(value: &mut Value, fields: &[&str]) -> Check<Value> {
    let mut original = json!({});
    let map = value.as_object_mut().ok_or(INVALID)?;
    for field in fields {
        if let Some(old) = map.remove(*field) {
            original[*field] = old
        }
    }
    Ok(original)
}

fn next_port(used: &mut HashSet<u16>) -> Check<u16> {
    (40000..=65535)
        .find(|n| used.insert(*n))
        .ok_or("no available rehearsal ports")
}

// INI paths point to the final snapshot, including while it is still staged.
// Keep the binding inside the fingerprinted tree and host paths out of the receipt.
fn location_key(published: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(published.as_os_str().as_encoded_bytes())
    )
}

pub(crate) fn verify_location(published: &Path) -> Check<()> {
    let intent = object(published, "rehearsal-intent.json")?;
    if intent["published_path_sha256"] != location_key(published) {
        return Err("candidate location mismatch; import into a fresh destination");
    }
    Ok(())
}

pub(crate) fn isolate(root: &Path, published: &Path, config: &Config) -> Check<Vec<String>> {
    let mut conf = object(root, "conf.json")?;
    let catalog_path = format!("{}/servers.json", config.servers_root);
    let mut catalog = object(root, &catalog_path)?;
    let next = catalog["next_id"].as_u64().ok_or(INVALID)?;
    let servers = catalog["servers"].as_array_mut().ok_or(INVALID)?;
    if next == 0 {
        return Err("invalid next server ID");
    }
    let mut used = HashSet::new();
    for server in servers.iter() {
        for field in ["port", "rcon_port"] {
            used.insert(server[field].as_u64().ok_or(INVALID)? as u16);
        }
    }
    if let Some(port) = conf["server_port"].as_str() {
        used.insert(port.parse().map_err(|_| INVALID)?);
    }
    if let Some(port) = conf["rcon_port"].as_u64() {
        used.insert(u16::try_from(port).map_err(|_| INVALID)?);
    }
    if let Some(credentials) = conf["factorio_credentials_file"].as_str()
        && !credentials.is_empty()
        && files::resolve(root, credentials)?.is_some()
    {
        return Err("remove local credentials from snapshot");
    }
    let mut intent = json!({"published_path_sha256":location_key(published)});
    manager(root, config, &mut conf, &mut intent, &mut used)?;
    let mut ids = Vec::new();
    for server in servers {
        let id = server["id"].as_str().ok_or(INVALID)?.to_owned();
        if id.parse::<u64>().is_ok_and(|n| n >= next) {
            return Err("invalid next server ID");
        }
        intent["servers"][&id] = instance(root, published, config, &id, server, &mut used)?;
        ids.push(id);
    }
    tree::write(&root.join(catalog_path), &catalog)?;
    if files::resolve(root, "rehearsal-intent.json")?.is_some() {
        return Err(INVALID);
    }
    tree::write(&root.join("rehearsal-intent.json"), &intent)?;
    Ok(ids)
}

fn manager(
    root: &Path,
    config: &Config,
    conf: &mut Value,
    intent: &mut Value,
    used: &mut HashSet<u16>,
) -> Check<()> {
    intent["manager"] = take(
        conf,
        &[
            "server_ip",
            "server_port",
            "autostart_server",
            "factorio_ip",
            "rcon_port",
        ],
    )?;
    take(
        conf,
        &[
            "cookie_encryption_key",
            "rcon_pass",
            "factorio_credentials_file",
            "database_file",
        ],
    )?;
    for field in [
        "saves_dir",
        "basemod_dir",
        "mods_dir",
        "mod_pack_dir",
        "locales_dir",
        "config_file",
        "config_directory",
        "logfile",
        "factorio_binary",
        "factorio_admin_file",
        "server_admin_file",
        "settings_file",
        "log_file",
        "chat_log_file",
        "console_log_file",
    ] {
        if let Some(path) = conf.get(field) {
            let path = path.as_str().ok_or(INVALID)?;
            if !path.is_empty() {
                files::resolve(root, path)?;
            }
        }
    }
    conf["server_ip"] = json!("127.0.0.1");
    conf["factorio_ip"] = json!("127.0.0.1");
    conf["server_port"] = json!(next_port(used)?.to_string());
    conf["autostart_server"] = json!(false);
    tree::write(&root.join("conf.json"), &conf)?;
    for name in [
        "factorio.auth",
        "admin-credentials.txt",
        &format!("{}/admin-credentials.txt", config.fsm_data_dir),
    ] {
        if files::resolve(root, name)?.is_some() {
            return Err("remove local credentials from snapshot");
        }
    }
    let vpn = format!("{}/vpn-access.json", config.fsm_data_dir);
    if files::resolve(root, &vpn)?.is_some() {
        let mut policy = object(root, &vpn)?;
        if !matches!(
            policy["mode"].as_str(),
            Some("private" | "admins" | "everyone")
        ) {
            return Err(INVALID);
        }
        intent["vpn_mode"] = policy["mode"].take();
        policy["mode"] = json!("private");
        tree::write(&root.join(&vpn), &policy)?;
    }
    Ok(())
}

fn instance(
    root: &Path,
    published: &Path,
    config: &Config,
    id: &str,
    server: &mut Value,
    used: &mut HashSet<u16>,
) -> Check<Value> {
    let mut previous = take(
        server,
        &[
            "port",
            "rcon_port",
            "bind_ip",
            "autostart",
            "watchdog_interval",
        ],
    )?;
    take(server, &["rcon_pass"])?;
    server["bind_ip"] = json!("127.0.0.1");
    server["port"] = json!(next_port(used)?);
    server["rcon_port"] = json!(next_port(used)?);
    server["autostart"] = json!(false);
    server["watchdog_interval"] = json!(0);
    let paths = &server["paths"];
    let instance = paths["root"].as_str().ok_or(INVALID)?;
    let version = paths["version_dir"].as_str().ok_or(INVALID)?;
    crate::mods::active(
        &root.join(version),
        &root.join(instance).join("mods"),
        server["version"].as_str().ok_or(INVALID)?,
    )?;
    let settings = paths["settings_file"].as_str().ok_or(INVALID)?;
    let mut game = object(root, settings)?;
    previous["visibility"] = game["visibility"].take();
    take(&mut game, &["token", "username", "password"])?;
    game["visibility"] = json!({"public":false,"lan":false,"steam":false});
    tree::write(&root.join(settings), &game)?;
    let schedule = format!("{}/backups/{id}/backup-schedule.json", config.fsm_data_dir);
    if files::resolve(root, &schedule)?.is_some() {
        let mut backup = object(root, &schedule)?;
        previous["backup_enabled"] = backup["enabled"].take();
        backup["enabled"] = json!(false);
        tree::write(&root.join(schedule), &backup)?;
    }
    let ini = format!("{instance}/config/config.ini");
    if let Some(path) = files::resolve(root, &ini)? {
        rebase_ini(
            &path,
            &published.join(instance),
            &published.join(version).join("data"),
        )?;
    }
    Ok(previous)
}

pub(crate) fn rebase_ini(path: &Path, instance: &Path, data: &Path) -> Check<()> {
    let original = fs::read_to_string(path).map_err(|_| INVALID)?;
    let data = data.to_str().ok_or(INVALID)?;
    let instance = instance.to_str().ok_or(INVALID)?;
    if data.contains(['\n', '\r']) || instance.contains(['\n', '\r']) {
        return Err(INVALID);
    }
    let newline = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let paths = format!("read-data={data}{newline}write-data={instance}{newline}");
    let mut output = String::new();
    let mut in_path = false;
    let mut found = false;
    for line in original.split_inclusive('\n') {
        let text = line.trim_start_matches('\u{feff}').trim();
        if let Some((section, _)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
            in_path = section.trim().eq_ignore_ascii_case("path");
            if in_path {
                if found {
                    return Err("duplicate INI path section");
                }
                found = true;
                output.push_str(line);
                if !line.ends_with('\n') {
                    output.push_str(newline);
                }
                output.push_str(&paths);
                continue;
            }
        }
        if in_path
            && text.split_once('=').is_some_and(|(key, _)| {
                key.trim().eq_ignore_ascii_case("read-data")
                    || key.trim().eq_ignore_ascii_case("write-data")
            })
        {
            continue;
        }
        output.push_str(line);
    }
    if !found {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push_str(newline);
        }
        output.push_str("[path]");
        output.push_str(newline);
        output.push_str(&paths);
    }
    fs::write(path, output).map_err(|_| INVALID)
}
