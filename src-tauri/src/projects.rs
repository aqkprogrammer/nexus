//! Developer view: rebuildable folders grouped by the project they belong to, with when the
//! project itself was last touched. Build output is ignored for that, since it changes on its own.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::storage::classify::HogKind;
use crate::storage::scanner::{HogItem, Node};
use crate::util::path_string;

const MARKERS: &[&str] = &[".git", "package.json", "Cargo.toml", "pyproject.toml", "go.mod", "Podfile", "build.gradle", "Package.swift"];
const LOCKFILES: &[&str] = &["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "bun.lockb", "bun.lock", "Cargo.lock", "Podfile.lock", "poetry.lock", "uv.lock", "go.sum", "gradle.lockfile"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub path: String,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub path: String,
    pub name: String,
    pub last_used: i64,
    pub has_lockfile: bool,
    pub total: u64,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulator {
    pub path: String,
    pub name: String,
    pub runtime: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeveloperReport {
    pub projects: Vec<Project>,
    pub shared: Vec<HogItem>,
    pub simulators: Vec<Simulator>,
}

fn mtime(path: &Path) -> i64 {
    fs::symlink_metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// The outermost enclosing folder of the same repository, or the folder holding the artifact.
fn project_root(artifact: &Path, home: &Path) -> Option<PathBuf> {
    let parent = artifact.parent()?;
    let mut best = None;
    for folder in parent.ancestors().take(6) {
        if folder == home || home.starts_with(folder) {
            break;
        }
        if MARKERS.iter().any(|m| folder.join(m).exists()) {
            best = Some(folder.to_path_buf());
        }
        if folder.join(".git").exists() {
            break;
        }
    }
    Some(best.unwrap_or_else(|| parent.to_path_buf()))
}

fn last_used(root: &Path, artifacts: &[Artifact]) -> i64 {
    let mut newest = [".git/index", ".git/HEAD", ".git/FETCH_HEAD"].iter().map(|p| mtime(&root.join(p))).max().unwrap_or(0);
    let is_artifact = |p: &Path| artifacts.iter().any(|a| Path::new(&a.path) == p);
    let mut look = |dir: &Path, depth_dirs: &mut Vec<PathBuf>| {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten().take(400) {
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if hidden || is_artifact(&path) {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => depth_dirs.push(path),
                Ok(t) if t.is_file() => newest = newest.max(mtime(&path)),
                _ => {}
            }
        }
    };
    let mut level = vec![root.to_path_buf()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for dir in level.iter().take(120) {
            look(dir, &mut next);
        }
        level = next;
    }
    newest
}

fn simulators(home: &Path, tree: Option<&Node>) -> Vec<Simulator> {
    let root = home.join("Library/Developer/CoreSimulator/Devices");
    let mut found: Vec<Simulator> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let info = plist::Value::from_file(path.join("device.plist")).ok()?.into_dictionary()?;
            let text = |key: &str| info.get(key).and_then(|v| v.as_string()).unwrap_or_default().to_owned();
            let runtime = text("runtime").rsplit('.').next().unwrap_or_default().replacen('-', " ", 1).replace('-', ".");
            Some(Simulator { size: tree.and_then(|t| t.find(&path)).map_or(0, |n| n.size), path: path_string(&path), name: text("name"), runtime })
        })
        .filter(|s| s.size > 0)
        .collect();
    found.sort_by_key(|s| std::cmp::Reverse(s.size));
    found
}

pub fn build(hogs: &[HogItem], tree: Option<&Node>, home: &Path) -> DeveloperReport {
    let mut grouped: HashMap<PathBuf, Vec<Artifact>> = HashMap::new();
    let mut shared = Vec::new();
    for hog in hogs {
        match hog.kind {
            HogKind::NodeModules | HogKind::BuildArtifact => {
                let path = Path::new(&hog.path);
                // Tool internals under Library or dot folders are not the user's projects.
                let relative = path.strip_prefix(home).unwrap_or(path);
                let internal = relative.starts_with("Library")
                    || relative.components().rev().skip(1).any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
                    || path.starts_with("/Applications");
                if internal || !path.exists() {
                    continue;
                }
                if let Some(root) = project_root(path, home) {
                    grouped.entry(root).or_default().push(Artifact { path: hog.path.clone(), name: hog.name.clone(), size: hog.size });
                }
            }
            HogKind::XcodeDerivedData | HogKind::Docker | HogKind::AiModels | HogKind::VirtualMachine => shared.push(hog.clone()),
            _ => {}
        }
    }
    let mut projects: Vec<Project> = grouped
        .into_iter()
        .map(|(root, mut artifacts)| {
            artifacts.sort_by_key(|a| std::cmp::Reverse(a.size));
            let locked = |dir: &Path| LOCKFILES.iter().any(|l| dir.join(l).exists());
            Project {
                name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                last_used: last_used(&root, &artifacts),
                has_lockfile: artifacts.iter().all(|a| locked(&root) || Path::new(&a.path).parent().is_some_and(locked)),
                total: artifacts.iter().map(|a| a.size).sum(),
                path: path_string(&root),
                artifacts,
            }
        })
        .collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.total));
    DeveloperReport { projects, shared, simulators: simulators(home, tree) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }

    fn hog(path: &Path, size: u64) -> HogItem {
        HogItem { path: path_string(path), name: path.file_name().unwrap().to_string_lossy().into(), kind: HogKind::NodeModules, size, files: 1, modified: 0, accessed: 0, is_dir: true }
    }

    fn age(path: &Path, secs: i64) {
        let time = std::time::SystemTime::now() - std::time::Duration::from_secs(secs as u64);
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn a_monorepos_artifacts_are_one_project() {
        let home = tempdir().unwrap();
        let repo = home.path().join("code/mono");
        touch(&repo.join(".git/HEAD"));
        touch(&repo.join("pnpm-lock.yaml"));
        for pkg in ["a", "b"] {
            touch(&repo.join("packages").join(pkg).join("package.json"));
            touch(&repo.join("packages").join(pkg).join("node_modules/x.js"));
        }
        let hogs = ["a", "b"].map(|p| hog(&repo.join("packages").join(p).join("node_modules"), 50));
        let report = build(&hogs, None, home.path());
        assert_eq!(report.projects.len(), 1);
        assert_eq!(report.projects[0].total, 100);
        assert!(report.projects[0].has_lockfile);
    }

    #[test]
    fn fresh_build_output_does_not_make_an_old_project_look_active() {
        let home = tempdir().unwrap();
        let repo = home.path().join("old");
        touch(&repo.join("package.json"));
        age(&repo.join("package.json"), 200 * 86_400);
        touch(&repo.join("node_modules/new.js"));
        let report = build(&[hog(&repo.join("node_modules"), 50)], None, home.path());
        let now = crate::util::now_ms() / 1000;
        assert!(now - report.projects[0].last_used > 190 * 86_400);
    }

    #[test]
    fn an_edit_in_source_counts_as_use() {
        let home = tempdir().unwrap();
        let repo = home.path().join("live");
        touch(&repo.join("package.json"));
        age(&repo.join("package.json"), 200 * 86_400);
        touch(&repo.join("src/deep/edit.ts"));
        touch(&repo.join("node_modules/x.js"));
        let report = build(&[hog(&repo.join("node_modules"), 50)], None, home.path());
        assert!(crate::util::now_ms() / 1000 - report.projects[0].last_used < 60);
    }

    #[test]
    fn missing_lockfiles_are_flagged() {
        let home = tempdir().unwrap();
        touch(&home.path().join("p/package.json"));
        touch(&home.path().join("p/node_modules/x.js"));
        let report = build(&[hog(&home.path().join("p/node_modules"), 50)], None, home.path());
        assert!(!report.projects[0].has_lockfile);
    }

    #[test]
    fn tool_internals_are_not_projects() {
        let home = tempdir().unwrap();
        for path in ["Library/App/node_modules/x.js", ".nvm/lib/node_modules/x.js"] {
            touch(&home.path().join(path));
        }
        let hogs = [hog(&home.path().join("Library/App/node_modules"), 50), hog(&home.path().join(".nvm/lib/node_modules"), 50)];
        assert!(build(&hogs, None, home.path()).projects.is_empty());
    }
}
