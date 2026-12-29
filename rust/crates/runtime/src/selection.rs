//! Resolve a stopped game's selection once. Never recursively search recovery stages.
use crate::{instance::Instance, publication::regular};
use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    Latest,
    Named(String),
}

pub fn allowed(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.starts_with("Load Latest")
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

impl Instance {
    pub(crate) fn resolve(&self, selection: &Selection) -> io::Result<PathBuf> {
        self.check_directories()?;
        let dir = self.root.join("saves");
        match selection {
            Selection::Named(name) => {
                if !allowed(name) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                let path = dir.join(name);
                regular(&path)?;
                Ok(path)
            }
            Selection::Latest => {
                let mut latest = None;
                for file in fs::read_dir(&dir)? {
                    let file = file?;
                    let Ok(name) = file.file_name().into_string() else {
                        continue;
                    };
                    if !file.file_type()?.is_file() || !allowed(&name) {
                        continue;
                    }
                    // Match Go's ListSavesInDir: newest first, then ascending UTF-8 name.
                    let candidate = (Reverse(file.metadata()?.modified()?), name);
                    if latest.as_ref().is_none_or(|old| &candidate < old) {
                        latest = Some(candidate);
                    }
                }
                latest
                    .map(|(_, name)| dir.join(name))
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no saves available"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visible_leaf_archives_are_selectable() {
        for invalid in [
            "",
            "../other.zip",
            "..\\other.zip",
            "c:drive.zip",
            "/x.zip",
            "one.zip:ads.zip",
            ".fsm-save-X.zip",
            "Load Latest.zip",
            "bad\n.zip",
        ] {
            assert!(!allowed(invalid));
        }
        assert!(allowed("Factory 2.ZIP"));
    }
}
