use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use projectx_configuration::{
    AiDecision, ObservedPosition, ScreenSnapshot, SystemError, TradeRecord, UserTask, WinLossStats,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};
use uuid::Uuid;

pub struct MemoryEngine {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
}

impl MemoryEngine {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn =
            Connection::open(&path).with_context(|| format!("open sqlite {}", path.display()))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            PRAGMA foreign_keys=ON;
            ",
        )?;
        let engine = Self {
            conn: Arc::new(Mutex::new(conn)),
            path,
        };
        engine.migrate()?;
        info!(path = %engine.path.display(), "memory engine ready");
        Ok(engine)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS user_tasks (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                language TEXT NOT NULL,
                text TEXT NOT NULL,
                progress TEXT NOT NULL,
                active INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS instructions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                text TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS actions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                action_type TEXT NOT NULL,
                payload TEXT NOT NULL,
                result TEXT NOT NULL,
                verified INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS planned_actions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                payload TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS market_observations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                observed_at TEXT NOT NULL,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ai_analyses (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                expires_at TEXT NOT NULL,
                payload TEXT NOT NULL,
                stale INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS trades (
                id TEXT PRIMARY KEY,
                opened_at TEXT NOT NULL,
                closed_at TEXT,
                side TEXT NOT NULL,
                instrument TEXT NOT NULL,
                size REAL NOT NULL,
                entry REAL,
                exit REAL,
                pnl REAL,
                mode TEXT NOT NULL,
                initiated_by TEXT NOT NULL,
                notes TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS positions_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                updated_at TEXT NOT NULL,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS errors (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                at TEXT NOT NULL,
                code TEXT NOT NULL,
                message TEXT NOT NULL,
                recoverable INTEGER NOT NULL,
                resolved INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS user_corrections (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                text TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS executed_action_keys (
                action_key TEXT PRIMARY KEY,
                created_at TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    pub fn save_task(&self, task: &UserTask) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO user_tasks (id, created_at, language, text, progress, active)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               progress=excluded.progress,
               active=excluded.active,
               text=excluded.text",
            params![
                task.id.to_string(),
                task.created_at.to_rfc3339(),
                task.language,
                task.text,
                task.progress,
                task.active as i32
            ],
        )?;
        Ok(())
    }

    pub fn active_task(&self) -> Result<Option<UserTask>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT id, created_at, language, text, progress, active
             FROM user_tasks WHERE active = 1
             ORDER BY created_at DESC LIMIT 1",
            [],
            |row| {
                Ok(UserTask {
                    id: Uuid::parse_str(row.get::<_, String>(0)?.as_str())
                        .unwrap_or_else(|_| Uuid::nil()),
                    created_at: parse_dt(&row.get::<_, String>(1)?),
                    language: row.get(2)?,
                    text: row.get(3)?,
                    progress: row.get(4)?,
                    active: row.get::<_, i32>(5)? != 0,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn deactivate_all_tasks(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("UPDATE user_tasks SET active = 0", [])?;
        Ok(())
    }

    pub fn add_instruction(&self, text: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO instructions (created_at, text) VALUES (?1, ?2)",
            params![Utc::now().to_rfc3339(), text],
        )?;
        Ok(())
    }

    pub fn recent_instructions(&self, limit: usize) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT text FROM instructions ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map([limit as i64], |row| row.get(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        out.reverse();
        Ok(out)
    }

    pub fn record_action(
        &self,
        action_type: &str,
        payload: &Value,
        result: &str,
        verified: bool,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO actions (created_at, action_type, payload, result, verified)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                Utc::now().to_rfc3339(),
                action_type,
                payload.to_string(),
                result,
                verified as i32
            ],
        )?;
        Ok(())
    }

    pub fn recent_actions(&self, limit: usize) -> Result<Vec<(String, String, String, bool)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT action_type, payload, result, verified FROM actions
             ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get::<_, i32>(3)? != 0,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn plan_action(&self, payload: &Value) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO planned_actions (created_at, payload, done) VALUES (?1, ?2, 0)",
            params![Utc::now().to_rfc3339(), payload.to_string()],
        )?;
        Ok(())
    }

    pub fn next_planned_actions(&self, limit: usize) -> Result<Vec<(i64, Value)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, payload FROM planned_actions WHERE done = 0 ORDER BY id ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            let id: i64 = row.get(0)?;
            let raw: String = row.get(1)?;
            Ok((id, raw))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            match serde_json::from_str(&raw) {
                Ok(v) => out.push((id, v)),
                Err(e) => warn!(error = %e, "skip corrupt planned action"),
            }
        }
        Ok(out)
    }

    pub fn mark_planned_done(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE planned_actions SET done = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn save_observation(&self, snap: &ScreenSnapshot) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO market_observations (observed_at, payload) VALUES (?1, ?2)",
            params![snap.captured_at.to_rfc3339(), serde_json::to_string(snap)?],
        )?;
        // Keep table bounded.
        conn.execute(
            "DELETE FROM market_observations WHERE id NOT IN (
                SELECT id FROM market_observations ORDER BY id DESC LIMIT 500
             )",
            [],
        )?;
        Ok(())
    }

    pub fn save_ai_decision(&self, decision: &AiDecision) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO ai_analyses (id, created_at, expires_at, payload, stale)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET stale=excluded.stale, payload=excluded.payload",
            params![
                decision.id.to_string(),
                decision.created_at.to_rfc3339(),
                decision.expires_at.to_rfc3339(),
                serde_json::to_string(decision)?,
                decision.stale as i32
            ],
        )?;
        Ok(())
    }

    pub fn latest_ai_decision(&self) -> Result<Option<AiDecision>> {
        let conn = self.conn.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload FROM ai_analyses ORDER BY created_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match raw {
            Some(s) => Some(serde_json::from_str(&s)?),
            None => None,
        })
    }

    pub fn mark_ai_stale_before(&self, before: DateTime<Utc>) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE ai_analyses SET stale = 1 WHERE created_at < ?1",
            params![before.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn save_trade(&self, trade: &TradeRecord) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO trades (id, opened_at, closed_at, side, instrument, size, entry, exit, pnl, mode, initiated_by, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
               closed_at=excluded.closed_at,
               exit=excluded.exit,
               pnl=excluded.pnl,
               notes=excluded.notes",
            params![
                trade.id.to_string(),
                trade.opened_at.to_rfc3339(),
                trade.closed_at.map(|t| t.to_rfc3339()),
                serde_json::to_string(&trade.side)?.trim_matches('"').to_string(),
                trade.instrument,
                trade.size,
                trade.entry,
                trade.exit,
                trade.pnl,
                serde_json::to_string(&trade.mode)?.trim_matches('"').to_string(),
                trade.initiated_by,
                trade.notes
            ],
        )?;
        Ok(())
    }

    pub fn win_loss_stats(&self) -> Result<WinLossStats> {
        let conn = self.conn.lock();
        let mut stats = WinLossStats::default();
        let mut stmt = conn.prepare(
            "SELECT pnl, closed_at FROM trades WHERE closed_at IS NOT NULL AND pnl IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, f64>(0)?, row.get::<_, String>(1)?))
        })?;
        let cutoff = Utc::now() - chrono::Duration::hours(24);
        for r in rows {
            let (pnl, closed_at) = r?;
            let closed = parse_dt(&closed_at);
            if pnl > 0.0 {
                stats.wins += 1;
            } else if pnl < 0.0 {
                stats.losses += 1;
            }
            if closed >= cutoff {
                if pnl > 0.0 {
                    stats.last_24h_wins += 1;
                } else if pnl < 0.0 {
                    stats.last_24h_losses += 1;
                }
                stats.last_24h_pnl += pnl;
            }
        }
        Ok(stats)
    }

    pub fn save_positions(&self, positions: &[ObservedPosition]) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO positions_state (id, updated_at, payload) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET updated_at=excluded.updated_at, payload=excluded.payload",
            params![Utc::now().to_rfc3339(), serde_json::to_string(positions)?],
        )?;
        Ok(())
    }

    pub fn load_positions(&self) -> Result<Vec<ObservedPosition>> {
        let conn = self.conn.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload FROM positions_state WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match raw {
            Some(s) => serde_json::from_str(&s)?,
            None => Vec::new(),
        })
    }

    pub fn record_error(&self, err: &SystemError) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO errors (at, code, message, recoverable, resolved)
             VALUES (?1, ?2, ?3, ?4, 0)",
            params![
                err.at.to_rfc3339(),
                err.code,
                err.message,
                err.recoverable as i32
            ],
        )?;
        Ok(())
    }

    pub fn add_correction(&self, text: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO user_corrections (created_at, text) VALUES (?1, ?2)",
            params![Utc::now().to_rfc3339(), text],
        )?;
        Ok(())
    }

    /// Prevent automatic replay of a completed trade action after restart.
    pub fn try_claim_action_key(&self, action_key: &str) -> Result<bool> {
        let conn = self.conn.lock();
        let existing: Option<String> = conn
            .query_row(
                "SELECT action_key FROM executed_action_keys WHERE action_key = ?1",
                params![action_key],
                |row| row.get(0),
            )
            .optional()?;
        if existing.is_some() {
            return Ok(false);
        }
        conn.execute(
            "INSERT INTO executed_action_keys (action_key, created_at) VALUES (?1, ?2)",
            params![action_key, Utc::now().to_rfc3339()],
        )?;
        Ok(true)
    }

    /// Build the compact task context Rust CORE injects before every AI request.
    pub fn build_ai_context(&self) -> Result<Value> {
        let task = self.active_task()?;
        let instructions = self.recent_instructions(20)?;
        let actions = self.recent_actions(20)?;
        let decision = self.latest_ai_decision()?;
        let positions = self.load_positions()?;
        Ok(serde_json::json!({
            "active_task": task,
            "instructions": instructions,
            "recent_actions": actions,
            "latest_ai_decision": decision,
            "positions": positions,
            "note": "Do not invent missing prices. Prefer structured vision/OCR fields. Stale AI decisions must not be treated as current."
        }))
    }
}

fn parse_dt(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use projectx_configuration::WorkMode;
    use tempfile::tempdir;

    #[test]
    fn persists_task_and_prevents_duplicate_action_keys() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mem = MemoryEngine::open(&db).unwrap();
        let task = UserTask {
            id: Uuid::new_v4(),
            created_at: Utc::now(),
            language: "lv".into(),
            text: "analizē US100".into(),
            progress: "started".into(),
            active: true,
        };
        mem.save_task(&task).unwrap();
        let loaded = mem.active_task().unwrap().unwrap();
        assert_eq!(loaded.text, "analizē US100");
        assert!(mem.try_claim_action_key("open-buy-1").unwrap());
        assert!(!mem.try_claim_action_key("open-buy-1").unwrap());
        let trade = TradeRecord {
            id: Uuid::new_v4(),
            opened_at: Utc::now(),
            closed_at: Some(Utc::now()),
            side: projectx_configuration::TradeSide::Buy,
            instrument: "US100".into(),
            size: 0.1,
            entry: Some(1.0),
            exit: Some(2.0),
            pnl: Some(5.0),
            mode: WorkMode::Demo,
            initiated_by: "test".into(),
            notes: "".into(),
        };
        mem.save_trade(&trade).unwrap();
        let stats = mem.win_loss_stats().unwrap();
        assert_eq!(stats.wins, 1);
    }
}
