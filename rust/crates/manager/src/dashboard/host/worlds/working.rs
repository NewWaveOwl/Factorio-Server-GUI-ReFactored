//! One private engine copy per host, transferred under the generator mutex.
//! Never retain saves, output, failed jobs or the exchange export helper.
use super::*;

pub(super) fn retain(host: &Host, run: &Path) -> Option<slot::Slot> {
    slot::Slot::store(host, slot::ENGINE, &files::directory(run, "mods").ok()?)
}

// Factorio rewrites these files even for a preview. Replace (never truncate)
// them and verify the entire directory before allowing another invocation.
pub(super) fn reset(dir: &slot::Slot, source: &Path) -> Result<String> {
    let mods = dir.directory().ok_or(MOD_CONFLICT)?;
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
