use crate::db::Database;
use anyhow::{Context, Result};
use chrono::Utc;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tracing::{info, warn};

const PBKDF2_ITERATIONS: u32 = 20_000;
const WEB_SESSION_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000; // 7 days
const CLIENT_SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000; // 30 days

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountRole {
    Admin,
    Member,
}

impl AccountRole {
    pub fn label_zh(&self) -> &'static str {
        match self {
            AccountRole::Admin => "管理员",
            AccountRole::Member => "普通成员",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionScope {
    Web,
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRecord {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: AccountRole,
    pub password_salt: String,
    pub password_hash: String,
    #[serde(default = "default_pbkdf2_iterations")]
    pub password_iterations: u32,
    pub enabled: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub last_login_at_ms: Option<i64>,
}

fn default_pbkdf2_iterations() -> u32 {
    PBKDF2_ITERATIONS
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountPublicInfo {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: AccountRole,
    pub enabled: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub last_login_at_ms: Option<i64>,
    pub online_device_count: usize,
}

impl AccountRecord {
    pub fn to_public(&self, online_device_count: usize) -> AccountPublicInfo {
        AccountPublicInfo {
            id: self.id.clone(),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            role: self.role,
            enabled: self.enabled,
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
            last_login_at_ms: self.last_login_at_ms,
            online_device_count,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountsSummary {
    pub admin_count: usize,
    pub member_total: usize,
    pub member_enabled: usize,
    pub member_disabled: usize,
}

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub token: String,
    pub account_id: String,
    pub scope: SessionScope,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct LegacyAccountsFilePayload {
    accounts: Vec<AccountRecord>,
}

#[derive(Debug, Clone)]
pub enum AccountError {
    Validation(String),
    Conflict(String),
    NotFound(String),
    Unauthorized(String),
    Forbidden(String),
    Storage(String),
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountError::Validation(m)
            | AccountError::Conflict(m)
            | AccountError::NotFound(m)
            | AccountError::Unauthorized(m)
            | AccountError::Forbidden(m)
            | AccountError::Storage(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AccountError {}

pub struct AccountStore {
    db: Arc<Database>,
    accounts: RwLock<HashMap<String, AccountRecord>>, // keyed by account id
    sessions: DashMap<String, SessionRecord>,         // keyed by session token
}

impl AccountStore {
    pub fn load_or_init(
        db: Arc<Database>,
        legacy_json_path: Option<PathBuf>,
        bootstrap_admin_username: &str,
        bootstrap_admin_password: &str,
    ) -> Result<Self> {
        // Optional one-time seamless migration from legacy nyan-accounts.json when SQLite has no accounts
        if let Some(ref json_path) = legacy_json_path {
            if json_path.exists() {
                let raw = std::fs::read_to_string(json_path).with_context(|| {
                    format!("Failed to read legacy accounts file {}", json_path.display())
                })?;
                if !raw.trim().is_empty() {
                    let parsed: LegacyAccountsFilePayload =
                        serde_json::from_str(&raw).with_context(|| {
                            format!(
                                "Failed to parse legacy accounts file {}",
                                json_path.display()
                            )
                        })?;
                    let migrated = db.import_accounts_if_empty(&parsed.accounts)?;
                    if migrated > 0 {
                        info!(
                            count = migrated,
                            source = %json_path.display(),
                            db = %db.display_path(),
                            "Migrated legacy JSON accounts into SQLite database"
                        );
                    }
                }
            }
        }

        let mut map = HashMap::new();
        for acc in db.load_accounts()? {
            map.insert(acc.id.clone(), acc);
        }

        let sessions = DashMap::new();
        let now_ms = Utc::now().timestamp_millis();
        for sess in db.load_active_sessions(now_ms)? {
            if let Some(acc) = map.get(&sess.account_id) {
                if acc.enabled {
                    sessions.insert(sess.token.clone(), sess);
                }
            }
        }

        let store = Self {
            db,
            accounts: RwLock::new(map),
            sessions,
        };

        let pass = bootstrap_admin_password.trim();
        if !pass.is_empty() && !store.has_admin() {
            let user = if bootstrap_admin_username.trim().is_empty() {
                "admin"
            } else {
                bootstrap_admin_username.trim()
            };
            store
                .bootstrap_admin(user, "系统管理员", pass)
                .map_err(|e| {
                    anyhow::anyhow!("Failed to initialize bootstrap admin account: {e}")
                })?;
        }

        Ok(store)
    }

    pub fn has_admin(&self) -> bool {
        self.accounts
            .read()
            .unwrap()
            .values()
            .any(|a| a.role == AccountRole::Admin && a.enabled)
    }

    pub fn account_count(&self) -> usize {
        self.accounts.read().unwrap().len()
    }

    pub fn summary(&self) -> AccountsSummary {
        let guard = self.accounts.read().unwrap();
        let mut admin_count = 0;
        let mut member_enabled = 0;
        let mut member_disabled = 0;
        for acc in guard.values() {
            match acc.role {
                AccountRole::Admin => admin_count += 1,
                AccountRole::Member => {
                    if acc.enabled {
                        member_enabled += 1;
                    } else {
                        member_disabled += 1;
                    }
                }
            }
        }
        AccountsSummary {
            admin_count,
            member_total: member_enabled + member_disabled,
            member_enabled,
            member_disabled,
        }
    }

    pub fn get_by_id(&self, id: &str) -> Option<AccountRecord> {
        self.accounts.read().unwrap().get(id).cloned()
    }

    pub fn list_accounts(&self) -> Vec<AccountRecord> {
        let mut out: Vec<AccountRecord> = self.accounts.read().unwrap().values().cloned().collect();
        out.sort_by(|a, b| {
            let ra = if a.role == AccountRole::Admin { 0 } else { 1 };
            let rb = if b.role == AccountRole::Admin { 0 } else { 1 };
            ra.cmp(&rb)
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
                .then_with(|| a.username.cmp(&b.username))
        });
        out
    }

    pub fn bootstrap_admin(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
    ) -> Result<AccountRecord, AccountError> {
        let username = validate_username(username)?;
        validate_password(password)?;
        let display_name = normalize_display_name(display_name, &username);

        let now = Utc::now().timestamp_millis();
        let salt = generate_hex(16);
        let hash = hash_password(password, &salt, PBKDF2_ITERATIONS);

        let rec = AccountRecord {
            id: format!("acc_{}", generate_hex(8)),
            username,
            display_name,
            role: AccountRole::Admin,
            password_salt: salt,
            password_hash: hash,
            password_iterations: PBKDF2_ITERATIONS,
            enabled: true,
            created_at_ms: now,
            updated_at_ms: now,
            last_login_at_ms: None,
        };

        let mut guard = self.accounts.write().unwrap();
        if guard.values().any(|a| a.role == AccountRole::Admin) {
            return Err(AccountError::Conflict(
                "系统已存在管理员账号，无需重复初始化".to_string(),
            ));
        }
        if guard
            .values()
            .any(|a| a.username.eq_ignore_ascii_case(&rec.username))
        {
            return Err(AccountError::Conflict(format!(
                "用户名 {} 已存在",
                rec.username
            )));
        }

        self.db
            .insert_account(&rec)
            .map_err(|e| AccountError::Storage(format!("写入 SQLite 管理员账号失败: {e}")))?;
        guard.insert(rec.id.clone(), rec.clone());
        Ok(rec)
    }

    pub fn create_member(
        &self,
        username: &str,
        display_name: Option<&str>,
        password: &str,
        enabled: bool,
    ) -> Result<AccountRecord, AccountError> {
        let username = validate_username(username)?;
        validate_password(password)?;
        let display_name = normalize_display_name(display_name.unwrap_or(""), &username);

        let now = Utc::now().timestamp_millis();
        let salt = generate_hex(16);
        let hash = hash_password(password, &salt, PBKDF2_ITERATIONS);

        let rec = AccountRecord {
            id: format!("acc_{}", generate_hex(8)),
            username,
            display_name,
            role: AccountRole::Member,
            password_salt: salt,
            password_hash: hash,
            password_iterations: PBKDF2_ITERATIONS,
            enabled,
            created_at_ms: now,
            updated_at_ms: now,
            last_login_at_ms: None,
        };

        let mut guard = self.accounts.write().unwrap();
        if guard
            .values()
            .any(|a| a.username.eq_ignore_ascii_case(&rec.username))
        {
            return Err(AccountError::Conflict(format!(
                "用户名「{}」已存在",
                rec.username
            )));
        }

        self.db
            .insert_account(&rec)
            .map_err(|e| AccountError::Storage(format!("写入 SQLite 成员账号失败: {e}")))?;
        guard.insert(rec.id.clone(), rec.clone());
        Ok(rec)
    }

    pub fn update_member(
        &self,
        id: &str,
        display_name: Option<String>,
        enabled: Option<bool>,
        new_password: Option<String>,
    ) -> Result<(AccountRecord, bool), AccountError> {
        if let Some(ref pwd) = new_password {
            if !pwd.is_empty() {
                validate_password(pwd)?;
            }
        }

        let mut revoke_sessions = false;
        let updated = {
            let mut guard = self.accounts.write().unwrap();
            let existing = guard
                .get(id)
                .ok_or_else(|| AccountError::NotFound("账号不存在".to_string()))?;

            if existing.role != AccountRole::Member {
                return Err(AccountError::Forbidden(
                    "管理员管理列表仅允许管理普通成员账号，修改自身资料请前往「个人账号」"
                        .to_string(),
                ));
            }

            let mut candidate = existing.clone();
            if let Some(dn) = display_name {
                candidate.display_name = normalize_display_name(&dn, &candidate.username);
            }
            if let Some(en) = enabled {
                if candidate.enabled && !en {
                    revoke_sessions = true;
                }
                candidate.enabled = en;
            }
            if let Some(pwd) = new_password {
                if !pwd.is_empty() {
                    let salt = generate_hex(16);
                    candidate.password_hash = hash_password(&pwd, &salt, PBKDF2_ITERATIONS);
                    candidate.password_salt = salt;
                    candidate.password_iterations = PBKDF2_ITERATIONS;
                    revoke_sessions = true;
                }
            }
            candidate.updated_at_ms = Utc::now().timestamp_millis();

            self.db
                .update_account(&candidate)
                .map_err(|e| AccountError::Storage(format!("更新 SQLite 账号失败: {e}")))?;
            guard.insert(candidate.id.clone(), candidate.clone());
            candidate
        };

        if revoke_sessions {
            self.revoke_all_for_account(&updated.id, None);
        }
        Ok((updated, revoke_sessions))
    }

    pub fn delete_member(&self, id: &str) -> Result<AccountRecord, AccountError> {
        let removed = {
            let mut guard = self.accounts.write().unwrap();
            let target = guard
                .get(id)
                .ok_or_else(|| AccountError::NotFound("账号不存在".to_string()))?;
            if target.role != AccountRole::Member {
                return Err(AccountError::Forbidden("不允许删除管理员账号".to_string()));
            }
            self.db
                .delete_account(id)
                .map_err(|e| AccountError::Storage(format!("删除 SQLite 账号失败: {e}")))?;
            guard.remove(id).unwrap()
        };

        self.revoke_all_for_account(&removed.id, None);
        Ok(removed)
    }

    pub fn update_self_profile(
        &self,
        id: &str,
        display_name: Option<String>,
        current_password: Option<String>,
        new_password: Option<String>,
        keep_web_token: Option<&str>,
    ) -> Result<(AccountRecord, bool), AccountError> {
        let changing_password = new_password
            .as_deref()
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if changing_password {
            let new_pwd = new_password.as_deref().unwrap_or("");
            validate_password(new_pwd)?;
        }

        let updated = {
            let mut guard = self.accounts.write().unwrap();
            let existing = guard
                .get(id)
                .ok_or_else(|| AccountError::NotFound("当前账号不存在".to_string()))?;

            let mut candidate = existing.clone();
            if changing_password {
                let cur = current_password.as_deref().unwrap_or("");
                if !verify_password(
                    cur,
                    &candidate.password_salt,
                    &candidate.password_hash,
                    candidate.password_iterations,
                ) {
                    return Err(AccountError::Unauthorized("当前密码不正确".to_string()));
                }
                let new_pwd = new_password.as_deref().unwrap();
                let salt = generate_hex(16);
                candidate.password_hash = hash_password(new_pwd, &salt, PBKDF2_ITERATIONS);
                candidate.password_salt = salt;
                candidate.password_iterations = PBKDF2_ITERATIONS;
            }

            if let Some(dn) = display_name {
                candidate.display_name = normalize_display_name(&dn, &candidate.username);
            }
            candidate.updated_at_ms = Utc::now().timestamp_millis();

            self.db
                .update_account(&candidate)
                .map_err(|e| AccountError::Storage(format!("更新 SQLite 个人资料失败: {e}")))?;
            guard.insert(candidate.id.clone(), candidate.clone());
            candidate
        };

        if changing_password {
            self.revoke_all_for_account(&updated.id, keep_web_token);
        }
        Ok((updated, changing_password))
    }

    pub fn issue_session(&self, account_id: &str, scope: SessionScope) -> String {
        let now = Utc::now().timestamp_millis();
        let ttl = match scope {
            SessionScope::Web => WEB_SESSION_TTL_MS,
            SessionScope::Client => CLIENT_SESSION_TTL_MS,
        };
        let token = generate_hex(32);
        let rec = SessionRecord {
            token: token.clone(),
            account_id: account_id.to_string(),
            scope,
            created_at_ms: now,
            expires_at_ms: now + ttl,
        };
        if let Err(err) = self.db.insert_session(&rec) {
            warn!(error = %err, "Failed to persist session to SQLite");
        }
        self.sessions.insert(token.clone(), rec);
        token
    }

    pub fn authenticate_web(
        &self,
        username: &str,
        password: &str,
    ) -> Result<(AccountRecord, String), AccountError> {
        let acc = self.verify_credentials(username, password)?;
        let token = self.issue_session(&acc.id, SessionScope::Web);
        let updated = self.mark_last_login(&acc.id).unwrap_or(acc);
        Ok((updated, token))
    }

    pub fn authenticate_client(
        &self,
        username: &str,
        password: &str,
    ) -> Result<(AccountRecord, String), AccountError> {
        let acc = self.verify_credentials(username, password)?;
        if acc.role == AccountRole::Admin {
            return Err(AccountError::Forbidden(
                "管理员账号仅限登录后台管理页面，不可登录客户端".to_string(),
            ));
        }
        let token = self.issue_session(&acc.id, SessionScope::Client);
        let updated = self.mark_last_login(&acc.id).unwrap_or(acc);
        Ok((updated, token))
    }

    fn verify_credentials(
        &self,
        username: &str,
        password: &str,
    ) -> Result<AccountRecord, AccountError> {
        let u = username.trim();
        if u.is_empty() || password.is_empty() {
            return Err(AccountError::Unauthorized("请输入用户名和密码".to_string()));
        }

        let found = {
            let guard = self.accounts.read().unwrap();
            guard
                .values()
                .find(|a| a.username.eq_ignore_ascii_case(u))
                .cloned()
        };

        let Some(acc) = found else {
            return Err(AccountError::Unauthorized("用户名或密码错误".to_string()));
        };

        if !verify_password(
            password,
            &acc.password_salt,
            &acc.password_hash,
            acc.password_iterations,
        ) {
            return Err(AccountError::Unauthorized("用户名或密码错误".to_string()));
        }

        if !acc.enabled {
            return Err(AccountError::Forbidden("该账号已被管理员禁用".to_string()));
        }

        Ok(acc)
    }

    fn mark_last_login(&self, account_id: &str) -> Option<AccountRecord> {
        let now = Utc::now().timestamp_millis();
        let updated = {
            let mut guard = self.accounts.write().unwrap();
            let acc = guard.get_mut(account_id)?;
            acc.last_login_at_ms = Some(now);
            acc.clone()
        };
        if let Err(err) = self.db.update_account_last_login(account_id, now) {
            warn!(error = %err, "Failed to update account last_login_at_ms in SQLite");
        }
        Some(updated)
    }

    pub fn verify_session(&self, token: &str, required_scope: SessionScope) -> Option<AccountRecord> {
        let clean = token.trim();
        if clean.is_empty() {
            return None;
        }
        let session = self.sessions.get(clean)?.clone();
        if session.scope != required_scope {
            return None;
        }
        if Utc::now().timestamp_millis() > session.expires_at_ms {
            self.sessions.remove(clean);
            let _ = self.db.delete_session(clean);
            return None;
        }
        let acc = self.accounts.read().unwrap().get(&session.account_id).cloned()?;
        if !acc.enabled {
            self.sessions.remove(clean);
            let _ = self.db.delete_session(clean);
            return None;
        }
        if required_scope == SessionScope::Client && acc.role != AccountRole::Member {
            self.sessions.remove(clean);
            let _ = self.db.delete_session(clean);
            return None;
        }
        Some(acc)
    }

    pub fn revoke_session(&self, token: &str) -> bool {
        let clean = token.trim();
        let removed = self.sessions.remove(clean).is_some();
        let _ = self.db.delete_session(clean);
        removed
    }

    pub fn revoke_all_for_account(&self, account_id: &str, except_token: Option<&str>) {
        let tokens: Vec<String> = self
            .sessions
            .iter()
            .filter(|entry| {
                entry.value().account_id == account_id
                    && except_token.map(|t| t != entry.key()).unwrap_or(true)
            })
            .map(|entry| entry.key().clone())
            .collect();
        for tok in tokens {
            self.sessions.remove(&tok);
        }
        if let Err(err) = self.db.delete_sessions_for_account(account_id, except_token) {
            warn!(error = %err, "Failed to revoke account sessions in SQLite");
        }
    }

    pub fn cleanup_expired_sessions(&self) {
        let now = Utc::now().timestamp_millis();
        let expired: Vec<String> = self
            .sessions
            .iter()
            .filter(|e| now > e.value().expires_at_ms)
            .map(|e| e.key().clone())
            .collect();
        for tok in expired {
            self.sessions.remove(&tok);
        }
        let _ = self.db.cleanup_expired_sessions(now);
    }
}

fn validate_username(raw: &str) -> Result<String, AccountError> {
    let u = raw.trim();
    if u.len() < 3 || u.len() > 32 {
        return Err(AccountError::Validation(
            "用户名长度需在 3 到 32 位之间".to_string(),
        ));
    }
    let bytes = u.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(AccountError::Validation(
            "用户名必须以英文字母或数字开头".to_string(),
        ));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(AccountError::Validation(
            "用户名仅支持英文字母、数字、下划线(_)、短横线(-)和点(.)".to_string(),
        ));
    }
    Ok(u.to_string())
}

fn validate_password(password: &str) -> Result<(), AccountError> {
    if password.len() < 6 || password.len() > 128 {
        return Err(AccountError::Validation(
            "密码长度需在 6 到 128 位之间".to_string(),
        ));
    }
    Ok(())
}

fn normalize_display_name(raw: &str, fallback_username: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback_username.to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn generate_hex(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::fill(&mut bytes[..]);
    hex::encode(bytes)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_block);
    let mut result = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for i in 0..32 {
            result[i] ^= u[i];
        }
    }
    result
}

fn hash_password(password: &str, salt_hex: &str, iterations: u32) -> String {
    let dk = pbkdf2_hmac_sha256(password.as_bytes(), salt_hex.as_bytes(), iterations);
    hex::encode(dk)
}

fn verify_password(password: &str, salt_hex: &str, expected_hash: &str, iterations: u32) -> bool {
    let computed = hash_password(password, salt_hex, iterations);
    constant_time_eq(computed.as_bytes(), expected_hash.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
