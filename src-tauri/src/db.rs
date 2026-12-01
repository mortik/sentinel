use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;

pub struct Db(Mutex<Connection>);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub target_id: String,
    pub repo: String,
    pub number: Option<i64>,
    pub prompt: String,
    pub source: Source,
    pub status: String,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub session_id: Option<String>,
    pub result: Option<String>,
    pub cost_usd: Option<f64>,
    pub created_at: String,
    pub finished_at: Option<String>,
    /// Tool calls the headless session was not allowed to make.
    pub denials: Vec<Denial>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Denial {
    pub tool: String,
    pub detail: String,
    /// Suggested `--allowedTools` rule that would permit the call.
    pub rule: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    Dashboard,
    GithubComment { comment_url: String, author: String },
    Telegram { chat_id: i64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    /// `<input id>:<id at the source>`
    pub id: String,
    pub input_id: String,
    pub kind: String,
    pub channel: Option<String>,
    pub title: Option<String>,
    pub body: String,
    pub url: Option<String>,
    pub author: Option<String>,
    pub created_at: String,
    pub received_at: String,
    pub read: bool,
    pub done: bool,
    #[serde(default)]
    pub revision: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    New,
    /// Seen before, but its revision changed: updated and unread again.
    Resurfaced,
    Unchanged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub text: String,
    pub notes: String,
    pub target_id: Option<String>,
    /// Where the todo went: a promoted issue, or the source it was saved from.
    pub link: Option<String>,
    pub done: bool,
    pub created_at: String,
    pub done_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub run_id: String,
    pub seq: i64,
    pub ts: String,
    pub kind: String,
    pub text: String,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS runs (
               id TEXT PRIMARY KEY, target_id TEXT NOT NULL, repo TEXT NOT NULL,
               number INTEGER, prompt TEXT NOT NULL, source TEXT NOT NULL,
               status TEXT NOT NULL, worktree TEXT, branch TEXT, session_id TEXT,
               result TEXT, cost_usd REAL, created_at TEXT NOT NULL, finished_at TEXT);
             CREATE TABLE IF NOT EXISTS run_events (
               run_id TEXT NOT NULL, seq INTEGER NOT NULL, ts TEXT NOT NULL,
               kind TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY (run_id, seq));
             CREATE TABLE IF NOT EXISTS processed (key TEXT PRIMARY KEY, at TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS inbox (
               id TEXT PRIMARY KEY, input_id TEXT NOT NULL, kind TEXT NOT NULL,
               channel TEXT, title TEXT, body TEXT NOT NULL, url TEXT, author TEXT,
               created_at TEXT NOT NULL, received_at TEXT NOT NULL,
               read INTEGER NOT NULL DEFAULT 0, done INTEGER NOT NULL DEFAULT 0);
             CREATE INDEX IF NOT EXISTS inbox_created ON inbox (created_at DESC);",
        )?;
        let has_denials: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('runs') WHERE name = 'denials'")?
            .exists([])?;
        if !has_denials {
            conn.execute("ALTER TABLE runs ADD COLUMN denials TEXT", [])?;
        }
        let has_revision: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('inbox') WHERE name = 'revision'")?
            .exists([])?;
        if !has_revision {
            conn.execute("ALTER TABLE inbox ADD COLUMN revision TEXT", [])?;
        }
        // A crash or quit leaves runs marked running; their processes are gone.
        conn.execute(
            "UPDATE runs SET status = 'interrupted' WHERE status IN ('running', 'queued')",
            [],
        )?;
        Ok(Self(Mutex::new(conn)))
    }

    pub fn insert_run(&self, run: &Run) -> Result<()> {
        self.0.lock().unwrap().execute(
            "INSERT INTO runs (id, target_id, repo, number, prompt, source, status, worktree, branch,
               session_id, result, cost_usd, created_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                run.id,
                run.target_id,
                run.repo,
                run.number,
                run.prompt,
                serde_json::to_string(&run.source)?,
                run.status,
                run.worktree,
                run.branch,
                run.session_id,
                run.result,
                run.cost_usd,
                run.created_at,
                run.finished_at
            ],
        )?;
        Ok(())
    }

    pub fn update_run(&self, run: &Run) -> Result<()> {
        self.0.lock().unwrap().execute(
            "UPDATE runs SET status = ?2, worktree = ?3, branch = ?4, session_id = ?5, result = ?6,
               cost_usd = ?7, finished_at = ?8, prompt = ?9, denials = ?10 WHERE id = ?1",
            params![
                run.id,
                run.status,
                run.worktree,
                run.branch,
                run.session_id,
                run.result,
                run.cost_usd,
                run.finished_at,
                run.prompt,
                serde_json::to_string(&run.denials)?
            ],
        )?;
        Ok(())
    }

    fn row_to_run(row: &rusqlite::Row) -> rusqlite::Result<Run> {
        let source: String = row.get(5)?;
        Ok(Run {
            id: row.get(0)?,
            target_id: row.get(1)?,
            repo: row.get(2)?,
            number: row.get(3)?,
            prompt: row.get(4)?,
            source: serde_json::from_str(&source).unwrap_or(Source::Dashboard),
            status: row.get(6)?,
            worktree: row.get(7)?,
            branch: row.get(8)?,
            session_id: row.get(9)?,
            result: row.get(10)?,
            cost_usd: row.get(11)?,
            created_at: row.get(12)?,
            finished_at: row.get(13)?,
            denials: row
                .get::<_, Option<String>>(14)?
                .and_then(|d| serde_json::from_str(&d).ok())
                .unwrap_or_default(),
        })
    }

    const RUN_COLUMNS: &'static str = "id, target_id, repo, number, prompt, source, status, worktree, branch, session_id, result, cost_usd, created_at, finished_at, denials";

    pub fn get_run(&self, id: &str) -> Result<Option<Run>> {
        let conn = self.0.lock().unwrap();
        Ok(conn
            .query_row(
                &format!("SELECT {} FROM runs WHERE id = ?1", Self::RUN_COLUMNS),
                [id],
                Self::row_to_run,
            )
            .optional()?)
    }

    pub fn find_run_prefix(&self, prefix: &str) -> Result<Option<Run>> {
        let conn = self.0.lock().unwrap();
        Ok(conn
            .query_row(
                &format!(
                    "SELECT {} FROM runs WHERE id LIKE ?1 || '%' ORDER BY created_at DESC LIMIT 1",
                    Self::RUN_COLUMNS
                ),
                [prefix],
                Self::row_to_run,
            )
            .optional()?)
    }

    pub fn latest_run_for(&self, repo: &str, number: i64) -> Result<Option<Run>> {
        let conn = self.0.lock().unwrap();
        Ok(conn
            .query_row(
                &format!(
                    "SELECT {} FROM runs WHERE repo = ?1 AND number = ?2 AND session_id IS NOT NULL
                     ORDER BY created_at DESC LIMIT 1",
                    Self::RUN_COLUMNS
                ),
                params![repo, number],
                Self::row_to_run,
            )
            .optional()?)
    }

    pub fn list_runs(&self, limit: i64) -> Result<Vec<Run>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM runs ORDER BY created_at DESC LIMIT ?1",
            Self::RUN_COLUMNS
        ))?;
        let rows = stmt.query_map([limit], Self::row_to_run)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_event(&self, run_id: &str, kind: &str, text: &str) -> Result<RunEvent> {
        let conn = self.0.lock().unwrap();
        let seq: i64 = conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
            [run_id],
            |r| r.get(0),
        )?;
        let ev = RunEvent {
            run_id: run_id.into(),
            seq,
            ts: now(),
            kind: kind.into(),
            text: text.into(),
        };
        conn.execute(
            "INSERT INTO run_events (run_id, seq, ts, kind, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![ev.run_id, ev.seq, ev.ts, ev.kind, ev.text],
        )?;
        Ok(ev)
    }

    pub fn events(&self, run_id: &str) -> Result<Vec<RunEvent>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT run_id, seq, ts, kind, text FROM run_events WHERE run_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([run_id], |r| {
            Ok(RunEvent {
                run_id: r.get(0)?,
                seq: r.get(1)?,
                ts: r.get(2)?,
                kind: r.get(3)?,
                text: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns true when the key was newly recorded.
    pub fn mark_processed(&self, key: &str) -> Result<bool> {
        let n = self.0.lock().unwrap().execute(
            "INSERT OR IGNORE INTO processed (key, at) VALUES (?1, ?2)",
            params![key, now()],
        )?;
        Ok(n == 1)
    }

    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        Ok(conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap().execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

pub fn new_run(
    target_id: &str,
    repo: &str,
    number: Option<i64>,
    prompt: &str,
    source: Source,
) -> Run {
    Run {
        id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(),
        target_id: target_id.into(),
        repo: repo.into(),
        number,
        prompt: prompt.into(),
        source,
        status: "queued".into(),
        worktree: None,
        branch: None,
        session_id: None,
        result: None,
        cost_usd: None,
        created_at: now(),
        finished_at: None,
        denials: Vec::new(),
    }
}

impl Db {
    pub fn store_inbox(&self, item: &InboxItem) -> Result<Stored> {
        let conn = self.0.lock().unwrap();
        let existing: Option<Option<String>> = conn
            .query_row(
                "SELECT revision FROM inbox WHERE id = ?1",
                [&item.id],
                |r| r.get(0),
            )
            .optional()?;
        match existing {
            None => {
                conn.execute(
                    "INSERT INTO inbox (id, input_id, kind, channel, title, body, url, author, created_at, received_at, read, done, revision)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        item.id, item.input_id, item.kind, item.channel, item.title, item.body, item.url, item.author,
                        item.created_at, item.received_at, item.read, item.done, item.revision
                    ],
                )?;
                Ok(Stored::New)
            }
            Some(old) if item.revision.is_some() && old != item.revision => {
                conn.execute(
                    "UPDATE inbox SET title = ?2, body = ?3, url = ?4, author = ?5, created_at = ?6, received_at = ?7,
                       revision = ?8, read = 0, done = 0 WHERE id = ?1",
                    params![item.id, item.title, item.body, item.url, item.author, item.created_at, item.received_at, item.revision],
                )?;
                Ok(Stored::Resurfaced)
            }
            Some(_) => Ok(Stored::Unchanged),
        }
    }

    pub fn list_inbox(&self, include_done: bool, limit: i64) -> Result<Vec<InboxItem>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, input_id, kind, channel, title, body, url, author, created_at, received_at, read, done, revision
             FROM inbox WHERE (?1 OR done = 0) ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![include_done, limit], |r| {
            Ok(InboxItem {
                id: r.get(0)?,
                input_id: r.get(1)?,
                kind: r.get(2)?,
                channel: r.get(3)?,
                title: r.get(4)?,
                body: r.get(5)?,
                url: r.get(6)?,
                author: r.get(7)?,
                created_at: r.get(8)?,
                received_at: r.get(9)?,
                read: r.get(10)?,
                done: r.get(11)?,
                revision: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_inbox_state(
        &self,
        ids: &[String],
        read: Option<bool>,
        done: Option<bool>,
    ) -> Result<()> {
        let conn = self.0.lock().unwrap();
        for id in ids {
            conn.execute(
                "UPDATE inbox SET read = COALESCE(?2, read), done = COALESCE(?3, done) WHERE id = ?1",
                params![id, read, done],
            )?;
        }
        Ok(())
    }
}
