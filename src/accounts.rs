use anyhow::{Context, Result};
use chrono::Utc;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::RwLock;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AccountsFilePayload {
    version: u32,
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
    file_path: Option<PathBuf>,
    accounts: RwLock<HashMap<String, AccountRecord>>, // keyed by account id
    sessions: DashMap<String, SessionRecord>,         // keyed by session token
}

impl AccountStore {
    pub fn load_or_init(
        file_path: Option<PathBuf>,
        bootstrap_admin_username: &str,
        bootstrap_admin_password: &str,
    ) -> Result<Self> {
        let mut map = HashMap::new();
        if let Some(ref path) = file_path {
            if path.exists() {
                let raw = std::fs::read_to_string(path)
                    .with_context(|| format!("Failed to read accounts file {}", path.display()))?;
                if !raw.trim().is_empty() {
                    let parsed: AccountsFilePayload = serde_json::from_str(&raw).with_context(|| {
                        format!("Failed to parse accounts file {}", path.display())
                    })?;
                    for acc in parsed.accounts {
                        map.insert(acc.id.clone(), acc);
                    }
                }
            }
        }

        let store = Self {
            file_path,
            accounts: RwLock::new(map),
            sessions: DashMap::new(),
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
                .map_err(|e| anyhow::anyhow!("Failed to initialize bootstrap admin account: {e}"))?;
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

        let snapshot = {
            let mut guard = self.accounts.write().unwrap();
            if guard.values().any(|a| a.role == AccountRole::Admin) {
                return Err(AccountError::Conflict("系统已存在管理员账号，无需重复初始化".to_string()));
            }
            if guard
                .values()
                .any(|a| a.username.eq_ignore_ascii_case(&rec.username))
            {
                return Err(AccountError::Conflict(format!("用户名 {} 已存在", rec.username)));
            }
            guard.insert(rec.id.clone(), rec.clone());
            guard.values().cloned().collect::<Vec<_>>()
        };

        self.persist(&snapshot)?;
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

        let snapshot = {
            let mut guard = self.accounts.write().unwrap();
            if guard
                .values()
                .any(|a| a.username.eq_ignore_ascii_case(&rec.username))
            {
                return Err(AccountError::Conflict(format!("用户名「{}」已存在", rec.username)));
            }
            guard.insert(rec.id.clone(), rec.clone());
            guard.values().cloned().collect::<Vec<_>>()
        };

        self.persist(&snapshot)?;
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
        let (updated, snapshot) = {
            let mut guard = self.accounts.write().unwrap();
            let acc = guard
                .get_mut(id)
                .ok_or_else(|| AccountError::NotFound("账号不存在".to_string()))?;

            if acc.role != AccountRole::Member {
                return Err(AccountError::Forbidden(
                    "管理员管理列表仅允许管理普通成员账号，修改自身资料请前往「个人账号」".to_string(),
                ));
            }

            if let Some(dn) = display_name {
                acc.display_name = normalize_display_name(&dn, &acc.username);
            }
            if let Some(en) = enabled {
                if acc.enabled && !en {
                    revoke_sessions = true;
                }
                acc.enabled = en;
            }
            if let Some(pwd) = new_password {
                if !pwd.is_empty() {
                    let salt = generate_hex(16);
                    acc.password_hash = hash_password(&pwd, &salt, PBKDF2_ITERATIONS);
                    acc.password_salt = salt;
                    acc.password_iterations = PBKDF2_ITERATIONS;
                    revoke_sessions = true;
                }
            }
            acc.updated_at_ms = Utc::now().timestamp_millis();

            let cloned = acc.clone();
            let all = guard.values().cloned().collect::<Vec<_>>();
            (cloned, all)
        };

        self.persist(&snapshot)?;
        if revoke_sessions {
            self.revoke_all_for_account(&updated.id, None);
        }
        Ok((updated, revoke_sessions))
    }

    pub fn delete_member(&self, id: &str) -> Result<AccountRecord, AccountError> {
        let (removed, snapshot) = {
            let mut guard = self.accounts.write().unwrap();
            let target = guard
                .get(id)
                .ok_or_else(|| AccountError::NotFound("账号不存在".to_string()))?;
            if target.role != AccountRole::Member {
                return Err(AccountError::Forbidden("不允许删除管理员账号".to_string()));
            }
            let removed = guard.remove(id).unwrap();
            let all = guard.values().cloned().collect::<Vec<_>>();
            (removed, all)
        };

        self.persist(&snapshot)?;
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

        let (updated, snapshot) = {
            let mut guard = self.accounts.write().unwrap();
            let acc = guard
                .get_mut(id)
                .ok_or_else(|| AccountError::NotFound("当前账号不存在".to_string()))?;

            if changing_password {
                let cur = current_password.as_deref().unwrap_or("");
                if !verify_password(cur, &acc.password_salt, &acc.password_hash, acc.password_iterations) {
                    return Err(AccountError::Unauthorized("当前密码不正确".to_string()));
                }
                let new_pwd = new_password.as_deref().unwrap();
                let salt = generate_hex(16);
                acc.password_hash = hash_password(new_pwd, &salt, PBKDF2_ITERATIONS);
                acc.password_salt = salt;
                acc.password_iterations = PBKDF2_ITERATIONS;
            }

            if let Some(dn) = display_name {
                acc.display_name = normalize_display_name(&dn, &acc.username);
            }
            acc.updated_at_ms = Utc::now().timestamp_millis();

            let cloned = acc.clone();
            let all = guard.values().cloned().collect::<Vec<_>>();
            (cloned, all)
        };

        self.persist(&snapshot)?;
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
        self.sessions.insert(
            token.clone(),
            SessionRecord {
                token: token.clone(),
                account_id: account_id.to_string(),
                scope,
                created_at_ms: now,
                expires_at_ms: now + ttl,
            },
        );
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
        let (updated, snapshot) = {
            let mut guard = self.accounts.write().unwrap();
            let acc = guard.get_mut(account_id)?;
            acc.last_login_at_ms = Some(now);
            let cloned = acc.clone();
            let all = guard.values().cloned().collect::<Vec<_>>();
            (cloned, all)
        };
        let _ = self.persist(&snapshot);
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
            return None;
        }
        let acc = self.accounts.read().unwrap().get(&session.account_id).cloned()?;
        if !acc.enabled {
            self.sessions.remove(clean);
            return None;
        }
        if required_scope == SessionScope::Client && acc.role != AccountRole::Member {
            self.sessions.remove(clean);
            return None;
        }
        Some(acc)
    }

    pub fn revoke_session(&self, token: &str) -> bool {
        self.sessions.remove(token.trim()).is_some()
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
    }

    fn persist(&self, accounts: &[AccountRecord]) -> Result<(), AccountError> {
        let Some(ref path) = self.file_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| AccountError::Storage(format!("创建账号存储目录失败: {e}")))?;
            }
        }
        let payload = AccountsFilePayload {
            version: 1,
            accounts: accounts.to_vec(),
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| AccountError::Storage(format!("序列化账号数据失败: {e}")))?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, json.as_bytes())
            .map_err(|e| AccountError::Storage(format!("写入临时账号文件失败: {e}")))?;
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        if let Err(rename_err) = std::fs::rename(&tmp_path, path) {
            std::fs::write(path, json.as_bytes()).map_err(|e| {
                AccountError::Storage(format!("保存账号文件失败 ({rename_err} / {e})"))
            })?;
            let _ = std::fs::remove_file(&tmp_path);
        }
        Ok(())
    }
}

fn validate_username(raw: &str) -> Result<String, AccountError> {
    let u = raw.trim();
    if u.len() < 3 || u.len() > 32 {
        return Err(AccountError::Validation("用户名长度需在 3 到 32 位之间".to_string()));
    }
    let bytes = u.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(AccountError::Validation("用户名必须以英文字母或数字开头".to_string()));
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
        return Err(AccountError::Validation("密码长度需在 6 到 128 位之间".to_string()));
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
