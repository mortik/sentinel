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
    /// Material sent along with the first prompt, e.g. an inbox item and its
    /// discussion; kept apart so the request stays readable.
    #[serde(default)]
    pub context: Option<String>,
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
    GithubComment {
        comment_url: String,
        author: String,
    },
    Telegram {
        chat_id: i64,
    },
    Schedule {
        schedule_id: String,
        name: String,
        /// None runs read-only.
        permission_mode: Option<String>,
        telegram: bool,
        notify: bool,
    },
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
    /// The source's own status, e.g. `open` or `resolved`.
    #[serde(default)]
    pub source_state: Option<String>,
    /// Whether the source reports the item as finished; None when it cannot say.
    #[serde(default)]
    pub source_done: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    New,
    /// Seen before, but its revision changed or the source reopened it:
    /// updated and unread again.
    Resurfaced,
    /// The source reports it finished: stored as read and done, silently.
    Closed,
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
    /// URL of the epic it belongs to.
    #[serde(default)]
    pub epic: Option<String>,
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

const INBOX_COLUMNS: &str = "id, input_id, kind, channel, title, body, url, author, created_at, received_at, read, done, revision, source_state, source_done";

fn inbox_row(r: &rusqlite::Row) -> rusqlite::Result<InboxItem> {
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
        source_state: r.get(13)?,
        source_done: r.get(14)?,
    })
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
             CREATE INDEX IF NOT EXISTS inbox_created ON inbox (created_at DESC);
             CREATE TABLE IF NOT EXISTS todos (
               id TEXT PRIMARY KEY, text TEXT NOT NULL, notes TEXT NOT NULL DEFAULT '',
               target_id TEXT, link TEXT, done INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL, done_at TEXT);",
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
        let has_updated_at: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('runs') WHERE name = 'updated_at'")?
            .exists([])?;
        if !has_updated_at {
            conn.execute("ALTER TABLE runs ADD COLUMN updated_at TEXT", [])?;
        }
        let has_context: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('runs') WHERE name = 'context'")?
            .exists([])?;
        if !has_context {
            conn.execute("ALTER TABLE runs ADD COLUMN context TEXT", [])?;
        }
        let has_source_done: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('inbox') WHERE name = 'source_done'")?
            .exists([])?;
        if !has_source_done {
            conn.execute("ALTER TABLE inbox ADD COLUMN source_done INTEGER", [])?;
        }
        let has_source_state: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('inbox') WHERE name = 'source_state'")?
            .exists([])?;
        if !has_source_state {
            conn.execute("ALTER TABLE inbox ADD COLUMN source_state TEXT", [])?;
        }
        let has_epic: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('todos') WHERE name = 'epic'")?
            .exists([])?;
        if !has_epic {
            conn.execute("ALTER TABLE todos ADD COLUMN epic TEXT", [])?;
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
               session_id, result, cost_usd, created_at, finished_at, context)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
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
                run.finished_at,
                run.context
            ],
        )?;
        Ok(())
    }

    pub fn update_run(&self, run: &Run) -> Result<()> {
        self.0.lock().unwrap().execute(
            "UPDATE runs SET status = ?2, worktree = ?3, branch = ?4, session_id = ?5, result = ?6,
               cost_usd = ?7, finished_at = ?8, prompt = ?9, denials = ?10, source = ?11,
               updated_at = ?12 WHERE id = ?1",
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
                serde_json::to_string(&run.denials)?,
                serde_json::to_string(&run.source)?,
                chrono::Utc::now().to_rfc3339()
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
            context: row.get(15)?,
        })
    }

    const RUN_COLUMNS: &'static str = "id, target_id, repo, number, prompt, source, status, worktree, branch, session_id, result, cost_usd, created_at, finished_at, denials, context";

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
                     ORDER BY COALESCE(updated_at, created_at) DESC LIMIT 1",
                    Self::RUN_COLUMNS
                ),
                params![repo, number],
                Self::row_to_run,
            )
            .optional()?)
    }

    /// A sector's runs started since `since` (RFC 3339), for its stats.
    pub fn runs_since(&self, target_id: &str, since: &str) -> Result<Vec<crate::stats::RunStat>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT created_at, status, cost_usd FROM runs WHERE target_id = ?1 AND created_at >= ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![target_id, since], |row| {
            Ok(crate::stats::RunStat {
                created_at: row.get(0)?,
                status: row.get(1)?,
                cost_usd: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn list_runs(&self, limit: i64) -> Result<Vec<Run>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM runs ORDER BY COALESCE(updated_at, created_at) DESC LIMIT ?1",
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
        context: None,
    }
}

impl Db {
    pub fn store_inbox(&self, item: &InboxItem) -> Result<Stored> {
        let conn = self.0.lock().unwrap();
        let existing: Option<(Option<String>, Option<bool>)> = conn
            .query_row(
                "SELECT revision, source_done FROM inbox WHERE id = ?1",
                [&item.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let closed = item.source_done == Some(true);
        if existing.is_some() {
            conn.execute(
                "UPDATE inbox SET source_state = ?2 WHERE id = ?1",
                params![item.id, item.source_state],
            )?;
        }
        match existing {
            None => {
                conn.execute(
                    "INSERT INTO inbox (id, input_id, kind, channel, title, body, url, author, created_at, received_at, read, done, revision, source_done, source_state)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        item.id, item.input_id, item.kind, item.channel, item.title, item.body, item.url, item.author,
                        item.created_at, item.received_at, item.read || closed, item.done || closed, item.revision,
                        item.source_done, item.source_state
                    ],
                )?;
                Ok(if closed { Stored::Closed } else { Stored::New })
            }
            Some((old, _)) if item.revision.is_some() && old != item.revision && !closed => {
                conn.execute(
                    "UPDATE inbox SET title = ?2, body = ?3, url = ?4, author = ?5, created_at = ?6, received_at = ?7,
                       revision = ?8, source_done = ?9, read = 0, done = 0 WHERE id = ?1",
                    params![
                        item.id, item.title, item.body, item.url, item.author, item.created_at, item.received_at,
                        item.revision, item.source_done
                    ],
                )?;
                Ok(Stored::Resurfaced)
            }
            // Only a change at the source moves the item, so marking it done
            // here sticks while the source still has it open.
            Some((_, was)) if item.source_done.is_some() && item.source_done != was => {
                let reopened = was == Some(true);
                conn.execute(
                    "UPDATE inbox SET source_done = ?2, revision = ?3,
                       read = CASE WHEN ?4 THEN 1 WHEN ?5 THEN 0 ELSE read END,
                       done = CASE WHEN ?4 THEN 1 WHEN ?5 THEN 0 ELSE done END
                     WHERE id = ?1",
                    params![item.id, item.source_done, item.revision, closed, reopened],
                )?;
                Ok(if closed {
                    Stored::Closed
                } else if reopened {
                    Stored::Resurfaced
                } else {
                    Stored::Unchanged
                })
            }
            Some(_) => Ok(Stored::Unchanged),
        }
    }

    pub fn list_inbox(&self, include_done: bool, limit: i64) -> Result<Vec<InboxItem>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {INBOX_COLUMNS} FROM inbox WHERE (?1 OR done = 0) ORDER BY created_at DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![include_done, limit], inbox_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_inbox(&self, id: &str) -> Result<Option<InboxItem>> {
        let conn = self.0.lock().unwrap();
        Ok(conn
            .query_row(
                &format!("SELECT {INBOX_COLUMNS} FROM inbox WHERE id = ?1"),
                [id],
                inbox_row,
            )
            .optional()?)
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

impl Db {
    pub fn add_todo(
        &self,
        text: &str,
        notes: &str,
        target_id: Option<&str>,
        link: Option<&str>,
        epic: Option<&str>,
    ) -> Result<Todo> {
        let todo = Todo {
            id: uuid::Uuid::new_v4().simple().to_string()[..8].to_string(),
            text: text.trim().to_string(),
            notes: notes.trim().to_string(),
            target_id: target_id.map(String::from),
            link: link.map(String::from),
            epic: epic.map(String::from),
            done: false,
            created_at: now(),
            done_at: None,
        };
        self.0.lock().unwrap().execute(
            "INSERT INTO todos (id, text, notes, target_id, link, done, created_at, epic) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
            params![todo.id, todo.text, todo.notes, todo.target_id, todo.link, todo.created_at, todo.epic],
        )?;
        Ok(todo)
    }

    /// Open todos first (oldest first), then done ones (most recent first).
    pub fn list_todos(&self, include_done: bool) -> Result<Vec<Todo>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, text, notes, target_id, link, done, created_at, done_at, epic FROM todos
             WHERE (?1 OR done = 0)
             ORDER BY done, CASE WHEN done = 0 THEN created_at END, done_at DESC",
        )?;
        let rows = stmt.query_map([include_done], |r| {
            Ok(Todo {
                id: r.get(0)?,
                text: r.get(1)?,
                notes: r.get(2)?,
                target_id: r.get(3)?,
                link: r.get(4)?,
                done: r.get(5)?,
                created_at: r.get(6)?,
                done_at: r.get(7)?,
                epic: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_todo(&self, todo: &Todo) -> Result<Todo> {
        let mut todo = todo.clone();
        todo.done_at = match (todo.done, todo.done_at.take()) {
            (true, Some(at)) => Some(at),
            (true, None) => Some(now()),
            (false, _) => None,
        };
        self.0.lock().unwrap().execute(
            "UPDATE todos SET text = ?2, notes = ?3, target_id = ?4, link = ?5, done = ?6, done_at = ?7, epic = ?8 WHERE id = ?1",
            params![todo.id, todo.text.trim(), todo.notes.trim(), todo.target_id, todo.link, todo.done, todo.done_at, todo.epic],
        )?;
        Ok(todo)
    }

    pub fn find_todo(&self, prefix: &str) -> Result<Option<Todo>> {
        Ok(self
            .list_todos(true)?
            .into_iter()
            .find(|t| t.id.starts_with(prefix.trim())))
    }

    pub fn delete_todo(&self, id: &str) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute("DELETE FROM todos WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_order_and_done_timestamps() {
        let path =
            std::env::temp_dir().join(format!("sentinel-db-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Db::open(&path).unwrap();
        let a = db.add_todo("first", "", None, None, None).unwrap();
        let b = db
            .add_todo("second", "notes", Some("t1"), None, Some("epic-url"))
            .unwrap();

        let mut done = a.clone();
        done.done = true;
        let done = db.update_todo(&done).unwrap();
        assert!(done.done_at.is_some());

        let open: Vec<String> = db
            .list_todos(false)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(open, vec![b.id.clone()]);
        let all: Vec<String> = db
            .list_todos(true)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(all, vec![b.id.clone(), a.id.clone()]);

        let listed = db.find_todo(&b.id).unwrap().unwrap();
        assert_eq!(listed.epic.as_deref(), Some("epic-url"));
        assert_eq!(
            db.update_todo(&listed).unwrap().epic.as_deref(),
            Some("epic-url")
        );

        let mut reopened = done;
        reopened.done = false;
        assert!(db.update_todo(&reopened).unwrap().done_at.is_none());
        assert_eq!(
            db.find_todo(&b.id[..4]).unwrap().map(|t| t.text),
            Some("second".into())
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn inbox_items_follow_the_source_done_state() {
        let path =
            std::env::temp_dir().join(format!("sentinel-db-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Db::open(&path).unwrap();
        let mut item = InboxItem {
            id: "fb:1".into(),
            input_id: "fb".into(),
            kind: "feed".into(),
            channel: None,
            title: Some("Hangar".into()),
            body: "broken".into(),
            url: None,
            author: None,
            created_at: now(),
            received_at: now(),
            read: false,
            done: false,
            revision: None,
            source_state: None,
            source_done: None,
        };
        let state = |db: &Db| {
            let all = db.list_inbox(true, 10).unwrap();
            (all[0].read, all[0].done)
        };

        assert_eq!(db.store_inbox(&item).unwrap(), Stored::New);
        item.source_done = Some(false);
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Unchanged);
        assert_eq!(state(&db), (false, false));

        db.set_inbox_state(&[item.id.clone()], Some(true), Some(true))
            .unwrap();
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Unchanged);
        assert_eq!(
            state(&db),
            (true, true),
            "done here sticks while the source is open"
        );
        db.set_inbox_state(&[item.id.clone()], Some(false), Some(false))
            .unwrap();

        item.source_done = Some(true);
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Closed);
        assert_eq!(state(&db), (true, true));
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Unchanged);

        item.source_done = Some(false);
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Resurfaced);
        assert_eq!(state(&db), (false, false));

        let mut fresh = item.clone();
        fresh.id = "fb:2".into();
        fresh.source_done = Some(true);
        fresh.source_state = Some("resolved".into());
        assert_eq!(db.store_inbox(&fresh).unwrap(), Stored::Closed);
        let stored = db.list_inbox(true, 10).unwrap();
        let state = stored.iter().find(|i| i.id == "fb:2").unwrap();
        assert_eq!(state.source_state.as_deref(), Some("resolved"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn inbox_items_resurface_when_their_revision_changes() {
        let path =
            std::env::temp_dir().join(format!("sentinel-db-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Db::open(&path).unwrap();
        let mut item = InboxItem {
            id: "in:1".into(),
            input_id: "in".into(),
            kind: "feed".into(),
            channel: None,
            title: Some("NoMethodError".into()),
            body: "3× in web".into(),
            url: None,
            author: None,
            created_at: now(),
            received_at: now(),
            read: false,
            done: false,
            revision: Some("3".into()),
            source_state: None,
            source_done: None,
        };
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::New);
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Unchanged);
        db.set_inbox_state(&[item.id.clone()], Some(true), Some(true))
            .unwrap();

        item.revision = Some("5".into());
        item.body = "5× in web".into();
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Resurfaced);
        let stored = db.list_inbox(false, 10).unwrap();
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].read && !stored[0].done);
        assert_eq!(stored[0].body, "5× in web");

        item.revision = None;
        assert_eq!(db.store_inbox(&item).unwrap(), Stored::Unchanged);
        let _ = std::fs::remove_file(path);
    }
}
