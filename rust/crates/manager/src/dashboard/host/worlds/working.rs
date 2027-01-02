//! One private engine copy per host, transferred under the generator mutex.
//! Never retain saves, output, failed jobs or the exchange export helper.
use super::*;

const SLOT: &str = ".preview-mods-v1";

pub(super) fn retain(host: &Host, run: &Path) -> Option<tempfile::TempDir> {
    let mods = files::directory(run, "mods").ok()?;
    // A terminated manager can leave a large pack behind. Only retire our
    // own marked slot and never adopt those files into a new process.
    if files::resolve(&host.root, SLOT).ok()?.is_some() {
        let stale = owned_slot(host)?;
        fs::rename(stale, run.join("retired")).ok()?;
    }
    let dir = tempfile::Builder::new()
        .prefix(SLOT)
        .rand_bytes(0)
        .tempdir_in(&host.root)
        .ok()?;
    let marker = crypto::seal(&host.maps.key, SLOT, host.id.as_bytes()).ok()?;
    fs::write(dir.path().join("owner"), marker).ok()?;
    fs::rename(mods, dir.path().join("mods")).ok()?;
    Some(dir)
}

fn owned_slot(host: &Host) -> Option<PathBuf> {
    let dir = files::directory(&host.root, SLOT).ok()?;
    let marker = files::json_bytes(&dir, "owner", INVALID).ok()?;
    let id = crypto::unseal(&host.maps.key, SLOT, std::str::from_utf8(&marker).ok()?).ok()?;
    (id == host.id.as_bytes()).then_some(dir)
}

// Factorio rewrites these files even for a preview. Replace (never truncate)
// them and verify the entire directory before allowing another invocation.
pub(super) fn reset(host: &Host, dir: &tempfile::TempDir, source: &Path) -> Result<String> {
    let root = owned_slot(host)
        .filter(|p| p == dir.path())
        .ok_or(MOD_CONFLICT)?;
    let mods = files::directory(&root, "mods")?;
    for name in ["mod-list.json", "mod-settings.dat"] {
        if let Some(file) = files::resolve(&mods, name)? {
            fs::remove_file(file)?;
        }
        if let Some(file) = files::resolve(source, name)? {
            let mut target = fs::File::create_new(mods.join(name))?;
            std::io::copy(&mut fs::File::open(file)?, &mut target)?;
        }
    }
    Ok(Tree::read(&mods)?.key())
}
