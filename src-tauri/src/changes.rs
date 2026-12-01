//! "What changed": compares the folder sizes of two scans and reports the deepest folders
//! that explain the difference, rather than every parent above them.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::storage::classify::FileKind;
use crate::storage::scanner::{Node, ScanResult, MIB};

/// Files below this can be folded away by a cached scan, so they are never compared alone.
const MIN_FILE: u64 = 10 * MIB;
const MIN_DIR: u64 = 4 * MIB;
const MAX_ENTRIES: usize = 8000;
const MAX_DEPTH: usize = 9;
pub const MIN_CHANGE: u64 = 10 * MIB;
/// Reported whole: what is inside is an implementation detail of the folder.
const OPAQUE: &[&str] = &["node_modules", ".git", "DerivedData", "target", ".next", "Pods", ".venv"];
const OPAQUE_EXT: &[&str] = &["app", "photoslibrary", "utm", "xcodeproj", "framework"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub roots: Vec<String>,
    pub exclusions: Vec<String>,
    /// Entries smaller than this were not recorded, so a missing path may still exist.
    pub floor: u64,
    pub denied: Vec<String>,
    pub sizes: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub path: String,
    pub name: String,
    pub before: u64,
    pub after: u64,
    pub delta: i64,
    pub is_new: bool,
    pub is_gone: bool,
    /// The change is spread over items too small to list individually.
    pub scattered: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeReport {
    pub from: i64,
    pub to: i64,
    pub net: i64,
    pub grown: u64,
    pub shrunk: u64,
    pub changes: Vec<Change>,
    /// Folders left out because only one of the scans could see them.
    pub not_compared: Vec<String>,
    pub approximate: bool,
    pub cleaned_by_nexus: u64,
}

fn join(base: &str, name: &str) -> String {
    if base.ends_with('/') { format!("{base}{name}") } else { format!("{base}/{name}") }
}

fn opaque(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    OPAQUE.contains(&name)
        || Path::new(name).extension().is_some_and(|e| OPAQUE_EXT.iter().any(|o| e == *o))
}

impl Snapshot {
    pub fn capture(result: &ScanResult, exclusions: &[String]) -> Self {
        let mut all: Vec<(String, u64)> = Vec::new();
        let mut denied = Vec::new();
        for root in &result.tree.children {
            walk(root, root.name.clone(), 0, &mut all, &mut denied);
        }
        let mut floor = MIN_FILE;
        if all.len() > MAX_ENTRIES {
            all.sort_unstable_by_key(|e| std::cmp::Reverse(e.1));
            floor = floor.max(all[MAX_ENTRIES].1 + 1);
            all.truncate(MAX_ENTRIES);
        }
        // Roots anchor the comparison, so they are kept whatever their size.
        all.extend(result.tree.children.iter().map(|r| (r.name.clone(), r.size)));
        Self {
            roots: result.tree.children.iter().map(|r| r.name.clone()).collect(),
            exclusions: exclusions.to_vec(),
            floor,
            denied,
            sizes: all.into_iter().collect(),
        }
    }
}

fn walk(node: &Node, path: String, depth: usize, out: &mut Vec<(String, u64)>, denied: &mut Vec<String>) {
    if node.denied {
        denied.push(path);
        return;
    }
    let min = if node.kind == FileKind::Folder { MIN_DIR } else { MIN_FILE };
    if node.size < min {
        return;
    }
    if depth < MAX_DEPTH && !opaque(&path) {
        for child in node.children.iter().filter(|c| !c.aggregate) {
            walk(child, join(&path, &child.name), depth + 1, out, denied);
        }
    }
    out.push((path, node.size));
}

struct Diff<'a> {
    old: &'a Snapshot,
    new: &'a Snapshot,
    children: HashMap<String, Vec<String>>,
    out: Vec<Change>,
    skipped: Vec<String>,
}

impl Diff<'_> {
    fn size(&self, snapshot: &Snapshot, path: &str) -> u64 {
        snapshot.sizes.get(path).copied().unwrap_or(0)
    }

    /// Visible to one scan and not the other: any difference would be about access, not data.
    fn incomparable(&self, path: &str) -> bool {
        let hidden = |s: &Snapshot| s.denied.iter().chain(&s.exclusions).any(|p| p == path);
        hidden(self.old) || hidden(self.new)
    }

    /// Returns the part of this path's difference that cannot be compared.
    fn explain(&mut self, path: &str, is_root: bool) -> i64 {
        let (before, after) = (self.size(self.old, path), self.size(self.new, path));
        let delta = after as i64 - before as i64;
        if self.incomparable(path) {
            if delta != 0 {
                self.skipped.push(path.to_owned());
            }
            return delta;
        }
        let in_old = self.old.sizes.contains_key(path);
        let in_new = self.new.sizes.contains_key(path);
        if !is_root && ((!in_old && after < self.old.floor) || (!in_new && before < self.new.floor)) {
            return 0;
        }
        let mut ignored = 0;
        let mut explained = 0;
        let is_new = !in_old && before == 0;
        // A folder that appeared or vanished as a whole is one change, not one per child.
        if (in_old && in_new) || is_root {
            for child in self.children.get(path).cloned().unwrap_or_default() {
                let start = self.out.len();
                ignored += self.explain(&child, false);
                explained += self.out[start..].iter().map(|c| c.delta).sum::<i64>();
            }
        }
        let rest = delta - ignored - explained;
        if rest.unsigned_abs() >= MIN_CHANGE {
            self.out.push(Change {
                path: path.to_owned(),
                name: path.rsplit('/').next().unwrap_or(path).to_owned(),
                before,
                after,
                delta: rest,
                is_new: is_new && !is_root,
                is_gone: !in_new && !is_root,
                scattered: explained != 0,
            });
        }
        ignored
    }
}

pub fn compare(old: &Snapshot, new: &Snapshot) -> (Vec<Change>, i64, Vec<String>) {
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    let mut paths: Vec<&String> = old.sizes.keys().chain(new.sizes.keys()).collect();
    for hidden in old.denied.iter().chain(&new.denied).chain(&old.exclusions).chain(&new.exclusions) {
        paths.push(hidden);
    }
    paths.sort_unstable();
    paths.dedup();
    for path in paths {
        if let Some((parent, name)) = path.rsplit_once('/') {
            if !parent.is_empty() && !name.is_empty() {
                children.entry(parent.to_owned()).or_default().push(path.clone());
            }
        }
    }
    let mut diff = Diff { old, new, children, out: Vec::new(), skipped: Vec::new() };
    let mut net = 0;
    for root in &new.roots {
        if !old.roots.contains(root) {
            diff.skipped.push(root.clone());
            continue;
        }
        let total = diff.size(new, root) as i64 - diff.size(old, root) as i64;
        net += total - diff.explain(root, true);
    }
    diff.skipped.extend(old.roots.iter().filter(|r| !new.roots.contains(r)).cloned());
    let mut out = diff.out;
    out.sort_by_key(|c| std::cmp::Reverse(c.delta.unsigned_abs()));
    (out, net, diff.skipped)
}

pub fn report(from: i64, to: i64, old: &Snapshot, new: &Snapshot, approximate: bool, cleaned: u64) -> ChangeReport {
    let (changes, net, not_compared) = compare(old, new);
    let sum = |positive: bool| -> u64 {
        changes.iter().filter(|c| (c.delta > 0) == positive).map(|c| c.delta.unsigned_abs()).sum()
    };
    ChangeReport {
        from,
        to,
        net,
        grown: sum(true),
        shrunk: sum(false),
        changes,
        not_compared,
        approximate,
        cleaned_by_nexus: cleaned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = MIB;

    fn snap(entries: &[(&str, u64)]) -> Snapshot {
        Snapshot {
            roots: vec!["/u".into()],
            exclusions: Vec::new(),
            floor: MIN_FILE,
            denied: Vec::new(),
            sizes: entries.iter().map(|(p, s)| ((*p).to_owned(), s * MB)).collect(),
        }
    }

    #[test]
    fn growth_is_attributed_to_the_deepest_folder_not_its_parents() {
        let old = snap(&[("/u", 500), ("/u/Library", 300), ("/u/Library/Developer", 200)]);
        let new = snap(&[("/u", 1500), ("/u/Library", 1300), ("/u/Library/Developer", 1200)]);
        let (changes, net, _) = compare(&old, &new);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "/u/Library/Developer");
        assert_eq!(changes[0].delta, (1000 * MB) as i64);
        assert_eq!(net, (1000 * MB) as i64);
    }

    #[test]
    fn reported_changes_never_count_the_same_bytes_twice() {
        let old = snap(&[("/u", 500), ("/u/a", 100), ("/u/b", 200)]);
        let new = snap(&[("/u", 900), ("/u/a", 300), ("/u/b", 150)]);
        let (changes, net, _) = compare(&old, &new);
        assert_eq!(changes.iter().map(|c| c.delta).sum::<i64>(), net);
        let rest = changes.iter().find(|c| c.path == "/u").unwrap();
        assert!(rest.scattered);
        assert_eq!(rest.delta, (250 * MB) as i64);
    }

    #[test]
    fn new_and_removed_folders_are_single_changes() {
        let old = snap(&[("/u", 400), ("/u/gone", 300), ("/u/gone/x", 200)]);
        let new = snap(&[("/u", 700), ("/u/fresh", 600), ("/u/fresh/y", 500)]);
        let (changes, ..) = compare(&old, &new);
        assert_eq!(changes.len(), 2);
        assert!(changes.iter().any(|c| c.path == "/u/fresh" && c.is_new));
        assert!(changes.iter().any(|c| c.path == "/u/gone" && c.is_gone));
    }

    #[test]
    fn gaining_access_to_a_folder_is_not_reported_as_growth() {
        let mut old = snap(&[("/u", 100)]);
        old.denied.push("/u/Mail".into());
        let new = snap(&[("/u", 900), ("/u/Mail", 800)]);
        let (changes, net, skipped) = compare(&old, &new);
        assert!(changes.is_empty());
        assert_eq!(net, 0);
        assert_eq!(skipped, vec!["/u/Mail"]);
    }

    #[test]
    fn a_newly_excluded_folder_is_not_reported_as_shrinkage() {
        let old = snap(&[("/u", 900), ("/u/Cloud", 800)]);
        let mut new = snap(&[("/u", 100)]);
        new.exclusions.push("/u/Cloud".into());
        let (changes, net, _) = compare(&old, &new);
        assert!(changes.is_empty());
        assert_eq!(net, 0);
    }

    #[test]
    fn a_newly_approved_root_is_listed_as_not_compared() {
        let old = snap(&[("/u", 100)]);
        let mut new = snap(&[("/u", 100), ("/Applications", 5000)]);
        new.roots.push("/Applications".into());
        let (changes, net, skipped) = compare(&old, &new);
        assert!(changes.is_empty() && net == 0);
        assert_eq!(skipped, vec!["/Applications"]);
    }

    #[test]
    fn entries_below_the_other_snapshots_floor_are_not_called_new() {
        let mut old = snap(&[("/u", 500)]);
        old.floor = 50 * MB;
        let new = snap(&[("/u", 500), ("/u/existing", 40)]);
        assert!(compare(&old, &new).0.is_empty());
    }

    #[test]
    fn small_noise_is_ignored() {
        let old = snap(&[("/u", 500), ("/u/a", 100)]);
        let new = snap(&[("/u", 505), ("/u/a", 105)]);
        assert!(compare(&old, &new).0.is_empty());
    }
}
