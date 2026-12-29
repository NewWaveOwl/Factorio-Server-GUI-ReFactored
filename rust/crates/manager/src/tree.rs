//! Only walk quiescent, rebased trees. No links, devices or partial copies.
use crate::inspect::{Check, files};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
const IO: &str = "cannot read or copy offline files";

#[derive(PartialEq, Eq)]
pub struct Tree(BTreeMap<String, Option<String>>);

impl Tree {
    pub fn read(root: &Path) -> Check<Self> {
        let mut tree = Self(BTreeMap::new());
        tree.walk(root, "")?;
        Ok(tree)
    }
    fn walk(&mut self, root: &Path, prefix: &str) -> Check<()> {
        for item in fs::read_dir(root.join(prefix)).map_err(|_| IO)? {
            let item = item.map_err(|_| IO)?;
            let name = item.file_name().into_string().map_err(|_| IO)?;
            let relative = format!("{prefix}{name}");
            let path = files::resolve(root, &relative)?.ok_or(IO)?;
            if path.is_dir() {
                self.0.insert(relative.clone(), None);
                self.walk(root, &format!("{relative}/"))?;
            } else if path.is_file() {
                let mut input = fs::File::open(path).map_err(|_| IO)?;
                let mut hash = Sha256::new();
                io::copy(&mut input, &mut hash).map_err(|_| IO)?;
                self.0
                    .insert(relative, Some(format!("{:x}", hash.finalize())));
            } else {
                return Err("unsupported file type");
            }
        }
        Ok(())
    }
    pub fn key(&self) -> String {
        let bytes = serde_json::to_vec(&self.0).expect("string map");
        format!("{:x}", Sha256::digest(bytes))
    }
    pub fn copy(&self, from: &Path, to: &Path) -> Check<()> {
        fs::create_dir(to).map_err(|_| IO)?;
        for (relative, file) in &self.0 {
            let dest = to.join(relative);
            if file.is_some() {
                let source = files::file(from, relative, IO)?;
                fs::copy(&source, &dest).map_err(|_| IO)?;
                // "Load Latest" depends on mtime even for byte-identical ZIPs.
                let modified = fs::metadata(source)
                    .and_then(|m| m.modified())
                    .map_err(|_| IO)?;
                if fs::metadata(&dest)
                    .and_then(|m| m.modified())
                    .map_err(|_| IO)?
                    != modified
                {
                    fs::File::options()
                        .write(true)
                        .open(dest)
                        .and_then(|file| file.set_modified(modified))
                        .map_err(|_| IO)?;
                }
            } else {
                fs::create_dir(dest).map_err(|_| IO)?;
            }
        }
        if Self::read(to)? != *self {
            return Err("copy verification failed");
        }
        Ok(())
    }
}

pub fn source(path: &Path) -> Check<PathBuf> {
    let path = path.canonicalize().map_err(|_| IO)?;
    if !path.is_dir() {
        return Err(IO);
    }
    Ok(path)
}

// Require an existing parent, including when the destination is a relative name.
// Compare physical ancestry too, to catch case aliases and junction parents.
pub fn outside(root: &Path, output: &Path) -> Check<PathBuf> {
    let err = "destination must be outside snapshot";
    let name = output
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| files::portable(n))
        .ok_or(err)?;
    let parent = output.parent().ok_or(err)?;
    let parent = source(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    })?;
    for dir in parent.ancestors() {
        if same_file::is_same_file(root, dir).map_err(|_| err)? {
            return Err(err);
        }
    }
    if let Some(path) = files::resolve(&parent, name)?
        && same_file::is_same_file(root, path).map_err(|_| err)?
    {
        return Err(err);
    }
    Ok(parent.join(name))
}

pub fn write(path: &Path, data: &impl serde::Serialize) -> Check<()> {
    let bytes = serde_json::to_vec_pretty(data).map_err(|_| IO)?;
    fs::write(path, bytes).map_err(|_| IO)
}
