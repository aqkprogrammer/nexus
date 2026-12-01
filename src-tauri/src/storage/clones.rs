//! APFS clone facts. Copies made in Finder usually share storage, so deleting one frees
//! nothing. These attributes are how macOS reports that.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rayon::prelude::*;

use crate::jobs::CancelToken;
use crate::util::allocated_size;

const ATTR_CMNEXT_PRIVATESIZE: u32 = 0x8;
const ATTR_CMNEXT_CLONEID: u32 = 0x100;
const FSOPT_ATTR_CMN_EXTENDED: u32 = 0x20;

#[repr(C, packed(4))]
#[derive(Default)]
struct Reply {
    length: u32,
    private: i64,
    clone: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloneFacts {
    /// Bytes that would really be freed by deleting only this file.
    pub private: u64,
    /// Files with the same id share their storage.
    pub family: u64,
}

pub fn facts(path: &Path) -> Option<CloneFacts> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut list = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: ATTR_CMNEXT_PRIVATESIZE | ATTR_CMNEXT_CLONEID,
    };
    let mut reply = Reply::default();
    // SAFETY: the list and reply are valid for the call, and the size passed is the reply's.
    let rc = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&mut list as *mut libc::attrlist).cast(),
            (&mut reply as *mut Reply).cast(),
            std::mem::size_of::<Reply>(),
            FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW,
        )
    };
    let complete = reply.length as usize == std::mem::size_of::<Reply>();
    (rc == 0 && complete && reply.clone != 0)
        .then_some(CloneFacts { private: reply.private.max(0) as u64, family: reply.clone })
}

/// Bytes that removing this whole folder would free at least. Storage shared with copies
/// elsewhere stays in use, so it is left out. Copies sharing only with each other inside the
/// folder are left out too, which is why this is a floor rather than an exact figure.
pub fn freeable(path: &Path, token: &CancelToken) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        if token.is_cancelled() {
            break;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total += allocated_size(&meta);
            dirs.push(entry.path());
        } else if meta.nlink() <= 1 {
            let size = allocated_size(&meta);
            total += facts(&entry.path()).map_or(size, |c| c.private.min(size));
        }
    }
    total + dirs.par_iter().map(|d| freeable(d, token)).sum::<u64>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn tells_clones_from_real_copies() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
        let data: Vec<u8> = (0..2_000_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(&a, &data).unwrap();
        fs::write(&c, &data).unwrap();
        for f in [&a, &c] {
            fs::File::open(f).unwrap().sync_all().unwrap();
        }
        let ok = std::process::Command::new("/bin/cp").arg("-c").arg(&a).arg(&b).status().unwrap().success();
        assert!(ok);
        let (fa, fb, fc) = (facts(&a).unwrap(), facts(&b).unwrap(), facts(&c).unwrap());
        assert_eq!(fa.family, fb.family);
        assert_ne!(fa.family, fc.family);
        assert_eq!(fb.private, 0);
        assert!(fc.private >= 2_000_000);
    }

    #[test]
    fn freeable_leaves_out_storage_used_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let (inside, outside) = (dir.path().join("pkg/node_modules"), dir.path().join("store"));
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        for name in ["own", "cloned", "linked"] {
            let data: Vec<u8> = (0..1_000_000u32).map(|i| (i % 250) as u8 ^ name.len() as u8).collect();
            let place = if name == "own" { &inside } else { &outside };
            fs::write(place.join(name), data).unwrap();
            fs::File::open(place.join(name)).unwrap().sync_all().unwrap();
        }
        fs::hard_link(outside.join("linked"), inside.join("linked")).unwrap();
        assert!(std::process::Command::new("/bin/cp").arg("-c").arg(outside.join("cloned")).arg(inside.join("cloned")).status().unwrap().success());
        let free = freeable(&inside, &CancelToken::default());
        assert!((1_000_000..1_100_000).contains(&free), "{free}");
    }

    #[test]
    fn missing_files_have_no_facts() {
        assert!(facts(Path::new("/no/such/file")).is_none());
    }
}
