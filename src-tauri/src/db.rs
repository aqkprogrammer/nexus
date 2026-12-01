use std::path::Path;

use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::alerts::Alert;
use crate::error::Result;

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_always_on.sql"),
];

pub struct Db {
    conn: Mutex<Connection>,
}

pub struct ScanRecord<'a> {
    pub kind: &'a str,
    pub started_at: i64,
    pub finished_at: i64,
    pub status: &'a str,
    pub roots: &'a [String],
    pub total_bytes: u64,
    pub files: u64,
    pub reclaimable: u64,
    pub inaccessible: u64,
    pub disk_used: Option<u64>,
    pub disk_total: Option<u64>,
    pub health_score: Option<f64>,
    pub summary: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanRow {
    pub id: i64,
    pub kind: String,
    pub started_at: i64,
    pub finished_at: i64,
    pub status: String,
    pub roots: Vec<String>,
    pub total_bytes: u64,
    pub files: u64,
    pub reclaimable: u64,
    pub inaccessible: u64,
    pub disk_used: Option<u64>,
    pub disk_total: Option<u64>,
    pub health_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupRunRow {
    pub id: i64,
    pub source: String,
    pub started_at: i64,
    pub finished_at: i64,
    pub dry_run: bool,
    pub mode: String,
    pub status: String,
    pub bytes_freed: u64,
    pub bytes_trashed: u64,
    pub items_ok: u64,
    pub items_failed: u64,
    pub items_skipped: u64,
    pub bytes_restored: u64,
    /// Items still recorded as in the Trash with enough detail to put them back.
    pub restorable: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupItemRow {
    pub id: i64,
    pub path: String,
    pub size: u64,
    pub action: String,
    pub outcome: String,
    pub detail: Option<String>,
    pub trashed_to: Option<String>,
    pub identity: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRow {
    pub id: i64,
    pub taken_at: i64,
    pub full: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricRow {
    pub ts: i64,
    pub cpu: f64,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    pub battery: Option<f64>,
    pub health: f64,
    pub storage_score: f64,
    pub memory_score: f64,
    pub cpu_score: f64,
    pub battery_score: Option<f64>,
    pub performance_score: f64,
}

#[derive(Clone)]
pub struct DirCacheEntry {
    pub mtime_ns: i64,
    pub direct_size: u64,
    pub direct_files: u64,
    pub subdirs: Vec<String>,
    /// JSON rollup of direct file bytes by storage category.
    pub categories: String,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::from_connection(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )?;
        migrate(&mut conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .lock()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn insert_scan(&self, scan: &ScanRecord<'_>) -> Result<i64> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO scans (kind, started_at, finished_at, status, roots, total_bytes, files,
                                reclaimable, inaccessible, disk_used, disk_total, health_score, summary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                scan.kind,
                scan.started_at,
                scan.finished_at,
                scan.status,
                serde_json::to_string(scan.roots)?,
                scan.total_bytes as i64,
                scan.files as i64,
                scan.reclaimable as i64,
                scan.inaccessible as i64,
                scan.disk_used.map(|v| v as i64),
                scan.disk_total.map(|v| v as i64),
                scan.health_score,
                scan.summary.to_string(),
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_scans(&self, kind: Option<&str>, limit: u32) -> Result<Vec<ScanRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, kind, started_at, finished_at, status, roots, total_bytes, files, reclaimable,
                    inaccessible, disk_used, disk_total, health_score
             FROM scans WHERE (?1 IS NULL OR kind = ?1) ORDER BY finished_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![kind, limit], |r| {
            let roots: String = r.get(5)?;
            Ok(ScanRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                started_at: r.get(2)?,
                finished_at: r.get(3)?,
                status: r.get(4)?,
                roots: serde_json::from_str(&roots).unwrap_or_default(),
                total_bytes: r.get::<_, i64>(6)? as u64,
                files: r.get::<_, i64>(7)? as u64,
                reclaimable: r.get::<_, i64>(8)? as u64,
                inaccessible: r.get::<_, i64>(9)? as u64,
                disk_used: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                disk_total: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
                health_score: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn save_tree(&self, scan_id: i64, tree: &[u8]) -> Result<()> {
        let conn = self.conn.lock();
        // Only the newest tree is kept: it is a convenience cache, not history.
        conn.execute("DELETE FROM scan_trees", [])?;
        conn.execute(
            "INSERT INTO scan_trees (scan_id, tree) VALUES (?1, ?2)",
            params![scan_id, tree],
        )?;
        Ok(())
    }

    pub fn latest_tree(&self) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .lock()
            .query_row("SELECT tree FROM scan_trees ORDER BY scan_id DESC LIMIT 1", [], |r| r.get(0))
            .optional()?)
    }

    pub fn load_dir_cache(&self) -> Result<std::collections::HashMap<String, DirCacheEntry>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare("SELECT path, mtime_ns, direct_size, direct_files, subdirs, categories FROM dir_cache")?;
        let rows = stmt.query_map([], |r| {
            let subdirs: String = r.get(4)?;
            Ok((
                r.get::<_, String>(0)?,
                DirCacheEntry {
                    mtime_ns: r.get(1)?,
                    direct_size: r.get::<_, i64>(2)? as u64,
                    direct_files: r.get::<_, i64>(3)? as u64,
                    subdirs: serde_json::from_str(&subdirs).unwrap_or_default(),
                    categories: r.get(5)?,
                },
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn replace_dir_cache(&self, entries: &[(String, DirCacheEntry)], now: i64) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM dir_cache", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO dir_cache (path, mtime_ns, direct_size, direct_files, subdirs, categories, seen_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (path, entry) in entries {
                stmt.execute(params![
                    path,
                    entry.mtime_ns,
                    entry.direct_size as i64,
                    entry.direct_files as i64,
                    serde_json::to_string(&entry.subdirs)?,
                    entry.categories,
                    now
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn insert_cleanup_run(
        &self,
        run: &CleanupRunRow,
        items: &[CleanupItemRow],
    ) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO cleanup_runs (source, started_at, finished_at, dry_run, mode, status,
                                       bytes_freed, bytes_trashed, items_ok, items_failed, items_skipped)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                run.source,
                run.started_at,
                run.finished_at,
                run.dry_run,
                run.mode,
                run.status,
                run.bytes_freed as i64,
                run.bytes_trashed as i64,
                run.items_ok as i64,
                run.items_failed as i64,
                run.items_skipped as i64
            ],
        )?;
        let run_id = tx.last_insert_rowid();
        {
            let mut stmt = tx.prepare(
                "INSERT INTO cleanup_items (run_id, path, size, action, outcome, detail, trashed_to, identity)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for item in items {
                stmt.execute(params![
                    run_id,
                    item.path,
                    item.size as i64,
                    item.action,
                    item.outcome,
                    item.detail,
                    item.trashed_to,
                    item.identity
                ])?;
            }
        }
        tx.commit()?;
        Ok(run_id)
    }

    pub fn list_cleanup_runs(&self, limit: u32) -> Result<Vec<CleanupRunRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, source, started_at, finished_at, dry_run, mode, status, bytes_freed,
                    bytes_trashed, items_ok, items_failed, items_skipped,
                    (SELECT COALESCE(SUM(size), 0) FROM cleanup_items i WHERE i.run_id = r.id AND i.outcome = 'restored'),
                    (SELECT COUNT(*) FROM cleanup_items i WHERE i.run_id = r.id AND i.outcome = 'trashed'
                        AND i.trashed_to IS NOT NULL AND i.identity IS NOT NULL)
             FROM cleanup_runs r ORDER BY finished_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |r| {
            Ok(CleanupRunRow {
                id: r.get(0)?,
                source: r.get(1)?,
                started_at: r.get(2)?,
                finished_at: r.get(3)?,
                dry_run: r.get(4)?,
                mode: r.get(5)?,
                status: r.get(6)?,
                bytes_freed: r.get::<_, i64>(7)? as u64,
                bytes_trashed: r.get::<_, i64>(8)? as u64,
                items_ok: r.get::<_, i64>(9)? as u64,
                items_failed: r.get::<_, i64>(10)? as u64,
                items_skipped: r.get::<_, i64>(11)? as u64,
                bytes_restored: r.get::<_, i64>(12)? as u64,
                restorable: r.get::<_, i64>(13)? as u64,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn cleanup_items(&self, run_id: i64) -> Result<Vec<CleanupItemRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, path, size, action, outcome, detail, trashed_to, identity
             FROM cleanup_items WHERE run_id = ?1 ORDER BY size DESC",
        )?;
        let rows = stmt.query_map([run_id], |r| {
            Ok(CleanupItemRow {
                id: r.get(0)?,
                path: r.get(1)?,
                size: r.get::<_, i64>(2)? as u64,
                action: r.get(3)?,
                outcome: r.get(4)?,
                detail: r.get(5)?,
                trashed_to: r.get(6)?,
                identity: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn set_item_outcome(&self, item_id: i64, outcome: &str) -> Result<()> {
        self.conn.lock().execute("UPDATE cleanup_items SET outcome = ?2 WHERE id = ?1", params![item_id, outcome])?;
        Ok(())
    }

    /// Bytes NEXUS itself removed between two moments, net of anything put back.
    pub fn cleaned_between(&self, from: i64, to: i64) -> Result<u64> {
        let sum: i64 = self.conn.lock().query_row(
            "SELECT COALESCE(SUM(i.size), 0) FROM cleanup_items i JOIN cleanup_runs r ON r.id = i.run_id
             WHERE r.finished_at > ?1 AND r.finished_at <= ?2 AND i.outcome IN ('trashed', 'deleted')",
            params![from, to],
            |r| r.get(0),
        )?;
        Ok(sum.max(0) as u64)
    }

    pub fn save_snapshot(&self, scan_id: i64, taken_at: i64, full: bool, data: &[u8]) -> Result<()> {
        self.conn.lock().execute(
            "INSERT OR REPLACE INTO snapshots (scan_id, taken_at, full, data) VALUES (?1, ?2, ?3, ?4)",
            params![scan_id, taken_at, full, data],
        )?;
        Ok(())
    }

    pub fn list_snapshots(&self) -> Result<Vec<SnapshotRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT scan_id, taken_at, full FROM snapshots ORDER BY taken_at DESC, scan_id DESC")?;
        let rows = stmt.query_map([], |r| Ok(SnapshotRow { id: r.get(0)?, taken_at: r.get(1)?, full: r.get(2)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn load_snapshot(&self, id: i64) -> Result<Option<(SnapshotRow, Vec<u8>)>> {
        Ok(self
            .conn
            .lock()
            .query_row("SELECT scan_id, taken_at, full, data FROM snapshots WHERE scan_id = ?1", [id], |r| {
                Ok((SnapshotRow { id: r.get(0)?, taken_at: r.get(1)?, full: r.get(2)? }, r.get(3)?))
            })
            .optional()?)
    }

    /// Keeps two weeks in full and one snapshot a week beyond that.
    pub fn thin_snapshots(&self, now: i64) -> Result<()> {
        const DAY: i64 = 86_400_000;
        self.conn.lock().execute(
            "DELETE FROM snapshots WHERE taken_at < ?1 AND scan_id NOT IN
               (SELECT MAX(scan_id) FROM snapshots WHERE taken_at < ?1 GROUP BY taken_at / ?2)",
            params![now - 14 * DAY, 7 * DAY],
        )?;
        Ok(())
    }

    pub fn insert_alert(&self, a: &Alert) -> Result<i64> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO alerts (ts, kind, title, detail, route) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![a.ts, a.kind, a.title, a.detail, a.route],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_alerts(&self, limit: u32) -> Result<Vec<Alert>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id, ts, kind, title, detail, route FROM alerts ORDER BY ts DESC LIMIT ?1")?;
        let rows = stmt.query_map([limit], |r| {
            Ok(Alert { id: r.get(0)?, ts: r.get(1)?, kind: r.get(2)?, title: r.get(3)?, detail: r.get(4)?, route: r.get(5)? })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn insert_metric(&self, row: &MetricRow) -> Result<()> {
        self.conn.lock().execute(
            "INSERT OR REPLACE INTO metric_samples
               (ts, cpu, memory_used, memory_total, disk_used, disk_total, battery, health,
                storage_score, memory_score, cpu_score, battery_score, performance_score)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                row.ts,
                row.cpu,
                row.memory_used as i64,
                row.memory_total as i64,
                row.disk_used as i64,
                row.disk_total as i64,
                row.battery,
                row.health,
                row.storage_score,
                row.memory_score,
                row.cpu_score,
                row.battery_score,
                row.performance_score
            ],
        )?;
        Ok(())
    }

    pub fn list_metrics(&self, since_ms: i64) -> Result<Vec<MetricRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT ts, cpu, memory_used, memory_total, disk_used, disk_total, battery, health,
                    storage_score, memory_score, cpu_score, battery_score, performance_score
             FROM metric_samples WHERE ts >= ?1 ORDER BY ts ASC",
        )?;
        let rows = stmt.query_map([since_ms], |r| {
            Ok(MetricRow {
                ts: r.get(0)?,
                cpu: r.get(1)?,
                memory_used: r.get::<_, i64>(2)? as u64,
                memory_total: r.get::<_, i64>(3)? as u64,
                disk_used: r.get::<_, i64>(4)? as u64,
                disk_total: r.get::<_, i64>(5)? as u64,
                battery: r.get(6)?,
                health: r.get(7)?,
                storage_score: r.get(8)?,
                memory_score: r.get(9)?,
                cpu_score: r.get(10)?,
                battery_score: r.get(11)?,
                performance_score: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Removes history older than the retention window. The audit log is kept with it.
    pub fn prune(&self, retention_days: u32) -> Result<()> {
        let cutoff = crate::util::now_ms() - i64::from(retention_days) * 86_400_000;
        let conn = self.conn.lock();
        conn.execute("DELETE FROM metric_samples WHERE ts < ?1", [cutoff])?;
        conn.execute("DELETE FROM scans WHERE finished_at < ?1", [cutoff])?;
        conn.execute("DELETE FROM cleanup_runs WHERE finished_at < ?1", [cutoff])?;
        conn.execute("DELETE FROM alerts WHERE ts < ?1", [cutoff])?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<()> {
        self.conn.lock().execute_batch(
            "DELETE FROM metric_samples; DELETE FROM scans; DELETE FROM cleanup_runs; DELETE FROM dir_cache; DELETE FROM alerts;",
        )?;
        Ok(())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, finished_at: i64) -> CleanupRunRow {
        CleanupRunRow {
            id: 0,
            source: source.into(),
            started_at: finished_at - 10,
            finished_at,
            dry_run: true,
            mode: "trash".into(),
            status: "completed".into(),
            bytes_freed: 0,
            bytes_trashed: 42,
            items_ok: 1,
            items_failed: 0,
            items_skipped: 0,
            bytes_restored: 0,
            restorable: 0,
        }
    }

    #[test]
    fn migrations_are_idempotent_and_versioned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nexus.db");
        drop(Db::open(&path).unwrap());
        let db = Db::open(&path).unwrap();
        let version: i64 =
            db.conn.lock().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
    }

    #[test]
    fn settings_round_trip_and_overwrite() {
        let db = Db::in_memory().unwrap();
        assert_eq!(db.get_setting("a").unwrap(), None);
        db.set_setting("a", "1").unwrap();
        db.set_setting("a", "2").unwrap();
        assert_eq!(db.get_setting("a").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn cleanup_runs_keep_item_audit_log() {
        let db = Db::in_memory().unwrap();
        let id = db
            .insert_cleanup_run(
                &run("cleaner", 1_000),
                &[CleanupItemRow {
                    path: "/tmp/x".into(),
                    size: 42,
                    action: "trash".into(),
                    outcome: "would-trash".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        assert_eq!(db.list_cleanup_runs(10).unwrap()[0].bytes_trashed, 42);
        assert_eq!(db.cleanup_items(id).unwrap()[0].outcome, "would-trash");
    }

    #[test]
    fn restorable_items_and_restored_bytes_follow_outcomes() {
        let db = Db::in_memory().unwrap();
        let item = |path: &str, to: Option<&str>| CleanupItemRow {
            path: path.into(), size: 10, action: "trash".into(), outcome: "trashed".into(),
            trashed_to: to.map(str::to_owned), identity: to.map(|_| "1:false".into()), ..Default::default()
        };
        let id = db.insert_cleanup_run(&CleanupRunRow { dry_run: false, ..run("x", 1_000) }, &[item("/a", Some("/t/a")), item("/b", None)]).unwrap();
        assert_eq!(db.list_cleanup_runs(1).unwrap()[0].restorable, 1);
        assert_eq!(db.cleaned_between(0, 2_000).unwrap(), 20);
        let row = db.cleanup_items(id).unwrap().into_iter().find(|i| i.path == "/a").unwrap();
        db.set_item_outcome(row.id, "restored").unwrap();
        let after = &db.list_cleanup_runs(1).unwrap()[0];
        assert_eq!((after.restorable, after.bytes_restored), (0, 10));
        assert_eq!(db.cleaned_between(0, 2_000).unwrap(), 10);
    }

    #[test]
    fn old_snapshots_thin_to_one_a_week_and_recent_ones_stay() {
        let db = Db::in_memory().unwrap();
        let day = 86_400_000;
        let now = 400 * day;
        for n in 0..60 {
            let id = db.insert_scan(&ScanRecord {
                kind: "storage", started_at: 0, finished_at: now, status: "completed", roots: &[], total_bytes: 0, files: 0,
                reclaimable: 0, inaccessible: 0, disk_used: None, disk_total: None, health_score: None, summary: serde_json::json!({}),
            }).unwrap();
            db.save_snapshot(id, now - (59 - n) * day, true, b"{}").unwrap();
        }
        db.thin_snapshots(now).unwrap();
        let left = db.list_snapshots().unwrap();
        assert_eq!(left.iter().filter(|s| s.taken_at >= now - 14 * day).count(), 15);
        assert!((6..=8).contains(&left.iter().filter(|s| s.taken_at < now - 14 * day).count()));
        db.clear_history().unwrap();
        assert!(db.list_snapshots().unwrap().is_empty());
    }

    #[test]
    fn a_version_one_database_upgrades_without_losing_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nexus.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;
            INSERT INTO cleanup_runs (id, source, started_at, finished_at, dry_run, mode, status) VALUES (1, 'cleaner', 1, 2, 0, 'trash', 'completed');
            INSERT INTO cleanup_items (run_id, path, size, action, outcome) VALUES (1, '/old', 5, 'trash', 'trashed');").unwrap();
        drop(conn);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.cleanup_items(1).unwrap()[0].path, "/old");
        assert_eq!(db.list_cleanup_runs(1).unwrap()[0].restorable, 0);
    }

    #[test]
    fn prune_drops_only_expired_history() {
        let db = Db::in_memory().unwrap();
        let now = crate::util::now_ms();
        db.insert_cleanup_run(&run("old", now - 40 * 86_400_000), &[]).unwrap();
        db.insert_cleanup_run(&run("new", now), &[]).unwrap();
        db.prune(30).unwrap();
        let runs = db.list_cleanup_runs(10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].source, "new");
    }
}
