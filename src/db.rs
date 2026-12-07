use crate::accounts::{AccountRecord, AccountRole, SessionRecord, SessionScope};
use crate::state::AuditEvent;
use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SCHEMA_VERSION: i32 = 1;

pub struct Database {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
}

impl Database {
    /// Open a file-backed SQLite database, or an in-memory SQLite database when
    /// `path` is `None`, empty, or `":memory:"`.
    pub fn open(path: Option<&Path>) -> Result<Self> {
        let effective_path = path.and_then(|p| {
            let s = p.to_string_lossy();
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(":memory:") {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        });

        let conn = if let Some(ref db_path) = effective_path {
            if let Some(parent) = db_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).with_context(|| {
                        format!(
                            "Failed to create SQLite database directory {}",
                            parent.display()
                        )
                    })?;
                }
            }
            let c = Connection::open(db_path).with_context(|| {
                format!("Failed to open SQLite database {}", db_path.display())
            })?;
            c.execute_batch(
                "
                PRAGMA journal_mode = WAL;
                PRAGMA synchronous = NORMAL;
                PRAGMA foreign_keys = ON;
                PRAGMA busy_timeout = 5000;
                ",
            )
            .with_context(|| {
                format!(
                    "Failed to configure SQLite PRAGMAs for {}",
                    db_path.display()
                )
            })?;
            c
        } else {
            let c = Connection::open_in_memory()
                .context("Failed to open in-memory SQLite database")?;
            c.execute_batch("PRAGMA foreign_keys = ON;")
                .context("Failed to enable SQLite foreign keys")?;
            c
        };

        init_schema(&conn)?;

        Ok(Self {
            conn: Mutex::new(conn),
            path: effective_path,
        })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn display_path(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().into_owned(),
            None => ":memory:".to_string(),
        }
    }

    pub fn engine_label(&self) -> String {
        let mode = if self.path.is_some() { "WAL" } else { "Memory" };
        format!("SQLite {} ({})", rusqlite::version(), mode)
    }

    // ---- Accounts ----

    pub fn load_accounts(&self) -> Result<Vec<AccountRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, username, display_name, role, password_salt, password_hash,
                    password_iterations, enabled, created_at_ms, updated_at_ms, last_login_at_ms
             FROM accounts",
        )?;
        let rows = stmt.query_map([], |row| {
            let role_str: String = row.get(3)?;
            let role = match role_str.as_str() {
                "admin" => AccountRole::Admin,
                _ => AccountRole::Member,
            };
            let enabled_int: i64 = row.get(7)?;
            let iters: i64 = row.get(6)?;
            Ok(AccountRecord {
                id: row.get(0)?,
                username: row.get(1)?,
                display_name: row.get(2)?,
                role,
                password_salt: row.get(4)?,
                password_hash: row.get(5)?,
                password_iterations: iters.max(1) as u32,
                enabled: enabled_int != 0,
                created_at_ms: row.get(8)?,
                updated_at_ms: row.get(9)?,
                last_login_at_ms: row.get(10)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn insert_account(&self, acc: &AccountRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO accounts (
                id, username, display_name, role, password_salt, password_hash,
                password_iterations, enabled, created_at_ms, updated_at_ms, last_login_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                acc.id,
                acc.username,
                acc.display_name,
                role_to_str(acc.role),
                acc.password_salt,
                acc.password_hash,
                acc.password_iterations as i64,
                if acc.enabled { 1i64 } else { 0i64 },
                acc.created_at_ms,
                acc.updated_at_ms,
                acc.last_login_at_ms,
            ],
        )
        .context("Failed to insert account into SQLite")?;
        Ok(())
    }

    pub fn update_account(&self, acc: &AccountRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE accounts
             SET display_name = ?1,
                 password_salt = ?2,
                 password_hash = ?3,
                 password_iterations = ?4,
                 enabled = ?5,
                 updated_at_ms = ?6,
                 last_login_at_ms = ?7
             WHERE id = ?8",
            params![
                acc.display_name,
                acc.password_salt,
                acc.password_hash,
                acc.password_iterations as i64,
                if acc.enabled { 1i64 } else { 0i64 },
                acc.updated_at_ms,
                acc.last_login_at_ms,
                acc.id,
            ],
        )
        .context("Failed to update account in SQLite")?;
        Ok(())
    }

    pub fn update_account_last_login(&self, id: &str, last_login_at_ms: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE accounts SET last_login_at_ms = ?1 WHERE id = ?2",
            params![last_login_at_ms, id],
        )
        .context("Failed to update account last_login_at_ms in SQLite")?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM accounts WHERE id = ?1", params![id])
            .context("Failed to delete account from SQLite")?;
        Ok(())
    }

    /// Migrates legacy JSON accounts into SQLite inside a single transaction,
    /// only when the SQLite `accounts` table is currently empty.
    pub fn import_accounts_if_empty(&self, accounts: &[AccountRecord]) -> Result<usize> {
        if accounts.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let existing: i64 = conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))?;
        if existing > 0 {
            return Ok(0);
        }
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        for acc in accounts {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO accounts (
                    id, username, display_name, role, password_salt, password_hash,
                    password_iterations, enabled, created_at_ms, updated_at_ms, last_login_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    acc.id,
                    acc.username,
                    acc.display_name,
                    role_to_str(acc.role),
                    acc.password_salt,
                    acc.password_hash,
                    acc.password_iterations as i64,
                    if acc.enabled { 1i64 } else { 0i64 },
                    acc.created_at_ms,
                    acc.updated_at_ms,
                    acc.last_login_at_ms,
                ],
            )?;
            inserted += changed;
        }
        tx.commit()?;
        Ok(inserted)
    }

    // ---- Sessions ----

    pub fn load_active_sessions(&self, now_ms: i64) -> Result<Vec<SessionRecord>> {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "DELETE FROM sessions WHERE expires_at_ms <= ?1",
            params![now_ms],
        );
        let mut stmt = conn.prepare(
            "SELECT token, account_id, scope, created_at_ms, expires_at_ms
             FROM sessions
             WHERE expires_at_ms > ?1",
        )?;
        let rows = stmt.query_map(params![now_ms], |row| {
            let scope_str: String = row.get(2)?;
            let scope = match scope_str.as_str() {
                "web" => SessionScope::Web,
                _ => SessionScope::Client,
            };
            Ok(SessionRecord {
                token: row.get(0)?,
                account_id: row.get(1)?,
                scope,
                created_at_ms: row.get(3)?,
                expires_at_ms: row.get(4)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn insert_session(&self, session: &SessionRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO sessions (token, account_id, scope, created_at_ms, expires_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                session.token,
                session.account_id,
                scope_to_str(session.scope),
                session.created_at_ms,
                session.expires_at_ms,
            ],
        )
        .context("Failed to insert session into SQLite")?;
        Ok(())
    }

    pub fn delete_session(&self, token: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE token = ?1", params![token])
            .context("Failed to delete session from SQLite")?;
        Ok(())
    }

    pub fn delete_sessions_for_account(
        &self,
        account_id: &str,
        except_token: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        if let Some(keep) = except_token {
            conn.execute(
                "DELETE FROM sessions WHERE account_id = ?1 AND token != ?2",
                params![account_id, keep],
            )?;
        } else {
            conn.execute(
                "DELETE FROM sessions WHERE account_id = ?1",
                params![account_id],
            )?;
        }
        Ok(())
    }

    pub fn cleanup_expired_sessions(&self, now_ms: i64) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let removed = conn.execute(
            "DELETE FROM sessions WHERE expires_at_ms <= ?1",
            params![now_ms],
        )?;
        Ok(removed)
    }

    // ---- ACL Blocks ----

    pub fn load_acl_blocks(&self) -> Result<(Vec<String>, Vec<String>)> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT kind, value FROM acl_blocks")?;
        let rows = stmt.query_map([], |row| {
            let kind: String = row.get(0)?;
            let value: String = row.get(1)?;
            Ok((kind, value))
        })?;
        let mut devices = Vec::new();
        let mut ips = Vec::new();
        for item in rows {
            let (kind, value) = item?;
            match kind.as_str() {
                "device" => devices.push(value),
                "ip" => ips.push(value),
                _ => {}
            }
        }
        Ok((devices, ips))
    }

    pub fn insert_acl_block(&self, kind: &str, value: &str, created_at_ms: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO acl_blocks (kind, value, created_at_ms) VALUES (?1, ?2, ?3)",
            params![kind, value, created_at_ms],
        )
        .context("Failed to insert ACL block into SQLite")?;
        Ok(())
    }

    pub fn delete_acl_block(&self, kind: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM acl_blocks WHERE kind = ?1 AND value = ?2",
            params![kind, value],
        )
        .context("Failed to delete ACL block from SQLite")?;
        Ok(())
    }

    // ---- Audit Events ----

    pub fn load_recent_audit_events(&self, limit: usize) -> Result<Vec<AuditEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp_ms, level, category, message
             FROM audit_events
             ORDER BY id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let id: i64 = row.get(0)?;
            Ok(AuditEvent {
                id: id.max(0) as u64,
                timestamp_ms: row.get(1)?,
                level: row.get(2)?,
                category: row.get(3)?,
                message: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn insert_audit_event(
        &self,
        timestamp_ms: i64,
        level: &str,
        category: &str,
        message: &str,
    ) -> Result<AuditEvent> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO audit_events (timestamp_ms, level, category, message)
             VALUES (?1, ?2, ?3, ?4)",
            params![timestamp_ms, level, category, message],
        )
        .context("Failed to insert audit event into SQLite")?;
        let id = conn.last_insert_rowid().max(1) as u64;
        Ok(AuditEvent {
            id,
            timestamp_ms,
            level: level.to_string(),
            category: category.to_string(),
            message: message.to_string(),
        })
    }

    pub fn prune_audit_events(&self, keep_max: usize) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let removed = conn.execute(
            "DELETE FROM audit_events
             WHERE id NOT IN (
                 SELECT id FROM audit_events ORDER BY id DESC LIMIT ?1
             )",
            params![keep_max as i64],
        )?;
        Ok(removed)
    }
}

fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS accounts (
            id                  TEXT PRIMARY KEY,
            username            TEXT NOT NULL UNIQUE COLLATE NOCASE,
            display_name        TEXT NOT NULL,
            role                TEXT NOT NULL CHECK (role IN ('admin', 'member')),
            password_salt       TEXT NOT NULL,
            password_hash       TEXT NOT NULL,
            password_iterations INTEGER NOT NULL,
            enabled             INTEGER NOT NULL CHECK (enabled IN (0, 1)),
            created_at_ms       INTEGER NOT NULL,
            updated_at_ms       INTEGER NOT NULL,
            last_login_at_ms    INTEGER
        );

        CREATE TABLE IF NOT EXISTS sessions (
            token         TEXT PRIMARY KEY,
            account_id    TEXT NOT NULL,
            scope         TEXT NOT NULL CHECK (scope IN ('web', 'client')),
            created_at_ms INTEGER NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_sessions_account_id ON sessions(account_id);
        CREATE INDEX IF NOT EXISTS idx_sessions_expires_at ON sessions(expires_at_ms);

        CREATE TABLE IF NOT EXISTS acl_blocks (
            kind          TEXT NOT NULL CHECK (kind IN ('device', 'ip')),
            value         TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (kind, value)
        );

        CREATE TABLE IF NOT EXISTS audit_events (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_ms INTEGER NOT NULL,
            level        TEXT NOT NULL,
            category     TEXT NOT NULL,
            message      TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_audit_events_timestamp ON audit_events(timestamp_ms DESC);
        ",
    )
    .context("Failed to initialize SQLite database schema")?;

    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .context("Failed to update SQLite schema user_version")?;
    Ok(())
}

fn role_to_str(role: AccountRole) -> &'static str {
    match role {
        AccountRole::Admin => "admin",
        AccountRole::Member => "member",
    }
}

fn scope_to_str(scope: SessionScope) -> &'static str {
    match scope {
        SessionScope::Web => "web",
        SessionScope::Client => "client",
    }
}
