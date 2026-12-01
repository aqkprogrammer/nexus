//! Undo. Puts a trashed item back only if it is provably the same item and nothing has
//! taken its place, using an exclusive rename so an existing file can never be overwritten.

use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::error::{NexusError, Result};
use crate::safety::{protection_reason, resolve_parent, SafetyContext};

/// Device is left out: it can change when a volume is remounted.
pub fn identity(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some(format!("{}:{}", meta.ino(), meta.is_dir()))
}

fn in_a_trash(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == ".Trash" || c.as_os_str() == ".Trashes")
}

pub fn restore(original: &Path, trashed: &Path, expected: &str, ctx: &SafetyContext) -> Result<()> {
    if !in_a_trash(trashed) || !trashed.is_absolute() || !original.is_absolute() {
        return Err(NexusError::Safety("That item is not in the Trash.".into()));
    }
    let found = identity(trashed)
        .ok_or_else(|| NexusError::NotFound("No longer in the Trash.".into()))?;
    if found != expected {
        return Err(NexusError::Safety("The Trash now holds a different item with this name.".into()));
    }
    let target = resolve_parent(original)
        .map_err(|_| NexusError::NotFound("Its original folder no longer exists.".into()))?;
    if target != original {
        return Err(NexusError::Safety("Its original folder now points somewhere else.".into()));
    }
    if let Some(reason) = protection_reason(&target, ctx) {
        return Err(NexusError::Safety(reason));
    }
    let from = CString::new(trashed.as_os_str().as_bytes()).map_err(|_| NexusError::Invalid("bad path".into()))?;
    let to = CString::new(target.as_os_str().as_bytes()).map_err(|_| NexusError::Invalid("bad path".into()))?;
    // SAFETY: both are valid C strings. RENAME_EXCL fails instead of replacing anything.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        let error = std::io::Error::last_os_error();
        return Err(match error.raw_os_error() {
            Some(libc::EEXIST) => NexusError::Safety("Something else is already at its original location.".into()),
            Some(libc::EPERM | libc::EACCES) => NexusError::Permission(
                "macOS denied access to the Trash. Allow Full Disk Access, or use Put Back in Finder.".into(),
            ),
            _ => error.into(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tempfile::{tempdir, TempDir};

    fn fixture() -> (TempDir, PathBuf, PathBuf, SafetyContext) {
        let dir = tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap().join("home");
        fs::create_dir_all(home.join(".Trash")).unwrap();
        fs::create_dir_all(home.join("Documents")).unwrap();
        let ctx = SafetyContext {
            home: home.clone(),
            approved_roots: vec![home.clone()],
            cleanup_roots: Vec::new(),
            cleanup_items: Vec::new(),
            nexus_data: None,
        };
        (dir, home.join("Documents/a.txt"), home.join(".Trash/a.txt"), ctx)
    }

    #[test]
    fn puts_the_same_item_back() {
        let (_d, original, trashed, ctx) = fixture();
        fs::write(&trashed, "mine").unwrap();
        restore(&original, &trashed, &identity(&trashed).unwrap(), &ctx).unwrap();
        assert_eq!(fs::read_to_string(original).unwrap(), "mine");
        assert!(!trashed.exists());
    }

    #[test]
    fn never_overwrites_what_is_there_now() {
        let (_d, original, trashed, ctx) = fixture();
        fs::write(&trashed, "old").unwrap();
        fs::write(&original, "new").unwrap();
        assert!(restore(&original, &trashed, &identity(&trashed).unwrap(), &ctx).is_err());
        assert_eq!(fs::read_to_string(original).unwrap(), "new");
        assert!(trashed.exists());
    }

    #[test]
    fn refuses_an_impostor_with_the_same_name() {
        let (_d, original, trashed, ctx) = fixture();
        fs::write(&trashed, "impostor").unwrap();
        let error = restore(&original, &trashed, "1:false", &ctx).unwrap_err();
        assert!(matches!(error, NexusError::Safety(_)));
    }

    #[test]
    fn refuses_sources_outside_the_trash() {
        let (_d, original, _, ctx) = fixture();
        let elsewhere = original.with_file_name("b.txt");
        fs::write(&elsewhere, "x").unwrap();
        assert!(restore(&original, &elsewhere, &identity(&elsewhere).unwrap(), &ctx).is_err());
    }

    #[test]
    fn refuses_a_parent_that_became_a_symlink() {
        let (_d, original, trashed, ctx) = fixture();
        fs::write(&trashed, "x").unwrap();
        let parent = original.parent().unwrap();
        let other = parent.with_file_name("Other");
        fs::rename(parent, &other).unwrap();
        std::os::unix::fs::symlink(&other, parent).unwrap();
        assert!(restore(&original, &trashed, &identity(&trashed).unwrap(), &ctx).is_err());
    }

    #[test]
    fn says_so_when_the_trash_was_emptied() {
        let (_d, original, trashed, ctx) = fixture();
        assert!(matches!(restore(&original, &trashed, "1:false", &ctx), Err(NexusError::NotFound(_))));
    }
}
