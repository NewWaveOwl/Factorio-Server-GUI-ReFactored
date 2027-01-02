//! Read the selected save offline and generate a fresh, unselected world.
//! Never reuse the exchange reader's helper mod in the generated save.
use super::*;

pub(super) fn create(plan: &prepare::Plan<'_>) -> Result<Job> {
    let host = plan.host;
    let data = plan.data;
    if data["new_server"] == true {
        return Err(Error::DENIED);
    }
    let selected = selection(&host.root)?;
    if data["previous"] != selected || host.activity.lock().unwrap().selected != selected {
        return Err(Error(409, "Selection changed"));
    }
    let name = data["name"]
        .as_str()
        .filter(|n| valid_name(n))
        .ok_or(Error::invalid("Invalid name"))?;
    let file = format!("Map-{name}.zip");
    if files::resolve(&host.root, &format!("game/saves/{file}"))?.is_some() {
        return Err(Error(409, "World already exists"));
    }
    let new_seed = match data["seed_mode"].as_str() {
        Some("same") => false,
        Some("new") => true,
        _ => return Err(Error::invalid("Choose a seed mode")),
    };
    let mods = files::directory(&host.root, "game/mods")?;
    let fingerprint = Fingerprint {
        data: plan.game.clone(),
        mods: plan.receipt["inputs"]["mods"]
            .as_str()
            .ok_or(Error::invalid(INVALID))?
            .into(),
    };
    // The signed job tracks both benchmark (check) and generation (run) leases.
    let (_job, tmp) = slot::reserve(host)?;
    let check = tmp.join("check");
    let reader = plan.engine(&mods, &check, &fingerprint, None)?;
    let (code, original) = read_settings(&reader, &check, plan.version, &host.root, &selected)?;
    drop(reader);
    let engine = plan.engine(&mods, &tmp.join("run"), &fingerprint, None)?;
    // A missing override preserves the seed in the original exchange string, including zero.
    let seed = if new_seed {
        different_seed(original)
    } else {
        original
    };
    engine
        .generate_exchange_with_seed(&code, None, new_seed.then_some(seed))
        .map_err(|_| Error::invalid("Factorio could not recreate this map"))?;
    if selection(&host.root)? != selected {
        return Err(Error(409, "Selection changed"));
    }
    plan.verify()?;
    host.publish_world(&engine, &file)?;
    Ok(Job::Done(json!({"created":file,"seed":seed})))
}

fn different_seed(original: u32) -> u32 {
    loop {
        let seed = u32::from_ne_bytes(crypto::random());
        if seed != original && seed != 0 {
            return seed;
        }
    }
}

fn read_settings(
    reader: &Instance,
    run: &Path,
    version: &str,
    root: &Path,
    selected: &str,
) -> Result<(String, u32)> {
    let source = files::file(root, &format!("game/saves/{selected}"), INVALID)?;
    fs::copy(&source, reader.world())?;
    if digest(&reader.world())? != digest(&source)? {
        return Err(Error(409, "Save changed during copy. Try again"));
    }
    exchange::read(reader, run, version)?;
    let seed = String::from_utf8(files::json_bytes(run, "script-output/seed.txt", INVALID)?)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .ok_or(Error::invalid("Unable to read the original map seed"))?;
    Ok((exchange::code(run)?, seed))
}
