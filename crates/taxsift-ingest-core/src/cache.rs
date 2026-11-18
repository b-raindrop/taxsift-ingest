//! SQLite 캐시와 원천 간격 예약. 파일 하나에 응답 항목(`entries`)과 원천별 다음 허용 시각(`throttle`)을 둔다.
//!
//! 캐시 오류는 명령을 실패시키지 않는다. 호출하는 쪽은 캐시 없이 계속하고 진단에 `unavailable`을 남긴다.
//! 인증키(OC)는 키에도 본문에도 저장하지 않는다(`ClientCache::store`의 `secret`).

use std::borrow::Cow;
use std::cell::{Cell, OnceCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::Value;

use crate::diagnostics::{Diagnostics, NetworkRead};
use crate::http::{Request, Response, Transport, TransportError};
use crate::model::Source;
use crate::runtime::{Clock, Sleeper};

pub const CACHE_FILE_NAME: &str = "cache.sqlite3";
/// 저장 형식 버전. 키의 첫 칸이라 올리면 이전 항목이 모두 다른 키가 되어 쓰이지 않는다.
pub const CACHE_FORMAT_VERSION: u32 = 1;
pub const DEFAULT_CAP_BYTES: u64 = 200 * 1024 * 1024;
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// 상한을 넘으면 이 비율까지 오래된 항목부터 지운다.
const EVICT_TO_PERCENT: u64 = 90;
/// 저장한 응답에서 가린 인증키 자리.
const REDACTED: &str = "***";

#[derive(Debug, Clone)]
pub struct CacheOptions {
    pub cap_bytes: u64,
    pub busy_timeout: Duration,
}

impl Default for CacheOptions {
    fn default() -> Self {
        Self {
            cap_bytes: DEFAULT_CAP_BYTES,
            busy_timeout: DEFAULT_BUSY_TIMEOUT,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("캐시 오류: {0}")]
pub struct CacheError(pub String);

impl From<rusqlite::Error> for CacheError {
    fn from(error: rusqlite::Error) -> Self {
        // 메시지에 경로나 SQL이 담길 수 있어도 응답 본문과 인증키는 들어 있지 않다.
        CacheError(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedEntry {
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    /// 이 자료를 원천에서 받은 시각(UNIX 밀리초).
    pub stored_at_ms: i64,
}

pub struct CacheStore {
    conn: Connection,
    cap_bytes: u64,
}

/// 열기 실패의 종류. 손상은 파일을 옮기고 다시 만들고, 나머지는 캐시 없이 간다.
enum OpenFailure {
    Corrupt,
    Other(CacheError),
}

impl From<rusqlite::Error> for OpenFailure {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => OpenFailure::Corrupt,
            _ => OpenFailure::Other(error.into()),
        }
    }
}

impl CacheStore {
    /// 파일을 열고(없으면 만들고) 점검한다. 데이터베이스가 아니거나 손상됐으면
    /// `cache.sqlite3.corrupt-<unix_ms>`로 옮기고 새로 만든다.
    pub fn open(
        path: &Path,
        options: &CacheOptions,
        clock: &dyn Clock,
    ) -> Result<Self, CacheError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| CacheError(e.to_string()))?;
        }
        match Self::try_open(path, options) {
            Ok(store) => Ok(store),
            Err(OpenFailure::Other(error)) => Err(error),
            Err(OpenFailure::Corrupt) => {
                move_aside(path, clock.now_ms())?;
                Self::try_open(path, options).map_err(|failure| match failure {
                    OpenFailure::Other(error) => error,
                    OpenFailure::Corrupt => {
                        CacheError("새로 만든 캐시도 손상으로 보인다".to_string())
                    }
                })
            }
        }
    }

    fn try_open(path: &Path, options: &CacheOptions) -> Result<Self, OpenFailure> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(options.busy_timeout)?;
        let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        let check: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if check != "ok" {
            return Err(OpenFailure::Corrupt);
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                 key TEXT PRIMARY KEY,
                 body BLOB NOT NULL,
                 content_type TEXT,
                 stored_at_ms INTEGER NOT NULL,
                 expires_at_ms INTEGER NOT NULL,
                 size INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS entries_stored_at ON entries (stored_at_ms);
             CREATE TABLE IF NOT EXISTS throttle (
                 source TEXT PRIMARY KEY,
                 next_allowed_ms INTEGER NOT NULL
             );",
        )?;
        Ok(Self {
            conn,
            cap_bytes: options.cap_bytes,
        })
    }

    /// 만료되지 않은 항목. 만료 시각 정각부터는 쓰지 않는다(낡은 값을 대신 쓰지 않는다).
    pub fn get(&self, key: &str, now_ms: i64) -> Result<Option<CachedEntry>, CacheError> {
        let entry = self
            .conn
            .query_row(
                "SELECT body, content_type, stored_at_ms FROM entries
                 WHERE key = ?1 AND expires_at_ms > ?2",
                params![key, now_ms],
                |row| {
                    Ok(CachedEntry {
                        body: row.get(0)?,
                        content_type: row.get(1)?,
                        stored_at_ms: row.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(entry)
    }

    /// 항목을 저장한다. 합계가 상한을 넘으면 오래된 항목부터 상한의 90 %가 될 때까지 지운다.
    pub fn put(
        &self,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        stored_at_ms: i64,
        ttl_ms: i64,
    ) -> Result<(), CacheError> {
        let size = i64::try_from(key.len() + body.len()).unwrap_or(i64::MAX);
        self.immediate(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO entries
                     (key, body, content_type, stored_at_ms, expires_at_ms, size)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    key,
                    body,
                    content_type,
                    stored_at_ms,
                    stored_at_ms.saturating_add(ttl_ms),
                    size
                ],
            )?;
            self.evict(conn, stored_at_ms)
        })
    }

    fn evict(&self, conn: &Connection, now_ms: i64) -> Result<(), rusqlite::Error> {
        let cap = i64::try_from(self.cap_bytes).unwrap_or(i64::MAX);
        let mut total: i64 =
            conn.query_row("SELECT COALESCE(SUM(size), 0) FROM entries", [], |r| {
                r.get(0)
            })?;
        if total <= cap {
            return Ok(());
        }
        conn.execute("DELETE FROM entries WHERE expires_at_ms <= ?1", [now_ms])?;
        total = conn.query_row("SELECT COALESCE(SUM(size), 0) FROM entries", [], |r| {
            r.get(0)
        })?;
        let target = i64::try_from(self.cap_bytes / 100 * EVICT_TO_PERCENT).unwrap_or(i64::MAX);
        let mut oldest =
            conn.prepare("SELECT key, size FROM entries ORDER BY stored_at_ms ASC, rowid ASC")?;
        let mut doomed = Vec::new();
        let mut rows = oldest.query([])?;
        while total > target {
            let Some(row) = rows.next()? else { break };
            doomed.push(row.get::<_, String>(0)?);
            total -= row.get::<_, i64>(1)?;
        }
        drop(rows);
        drop(oldest);
        for key in doomed {
            conn.execute("DELETE FROM entries WHERE key = ?1", [key])?;
        }
        Ok(())
    }

    /// 원천의 다음 요청 시작 시각을 예약한다. `earliest_ms`보다 빠르지 않고, 같은 파일을 쓰는 다른
    /// 프로세스가 예약한 시각 뒤다. 예약한 시각(UNIX 밀리초)을 돌려주고, 그 `interval_ms` 뒤를 다음 허용 시각으로 적는다.
    pub fn reserve_slot(
        &self,
        source: &str,
        earliest_ms: i64,
        interval_ms: i64,
    ) -> Result<i64, CacheError> {
        self.immediate(|conn| {
            let next: Option<i64> = conn
                .query_row(
                    "SELECT next_allowed_ms FROM throttle WHERE source = ?1",
                    [source],
                    |row| row.get(0),
                )
                .optional()?;
            let slot = earliest_ms.max(next.unwrap_or(i64::MIN));
            conn.execute(
                "INSERT OR REPLACE INTO throttle (source, next_allowed_ms) VALUES (?1, ?2)",
                params![source, slot.saturating_add(interval_ms)],
            )?;
            Ok(slot)
        })
    }

    /// 쓰기 잠금을 먼저 잡고 실행한다. 다른 프로세스가 잡고 있으면 busy timeout 뒤 오류다.
    fn immediate<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, rusqlite::Error>,
    ) -> Result<T, CacheError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match work(&self.conn) {
            Ok(value) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error.into())
            }
        }
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 손상된 파일을 `<이름>.corrupt-<unix_ms>`로 옮기고 WAL·SHM은 지운다. 원본은 조사할 수 있게 남긴다.
fn move_aside(path: &Path, now_ms: i64) -> Result<(), CacheError> {
    let moved = sidecar(path, &format!(".corrupt-{now_ms}"));
    match std::fs::rename(path, &moved) {
        Ok(()) => {}
        // 다른 프로세스가 먼저 옮겼다.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(CacheError(e.to_string())),
    }
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
    Ok(())
}

/// 캐시 파일과 WAL·SHM을 지운다. 캐시 파일이 있어서 지웠으면 `true`.
pub fn clear(path: &Path) -> std::io::Result<bool> {
    let removed = match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    for suffix in ["-wal", "-shm"] {
        match std::fs::remove_file(sidecar(path, suffix)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

// ---------- 키 ----------

/// `<저장 형식>|<crate 버전>|<원천>|<action 또는 endpoint>|<정규화한 인자>`. 인증키는 넣지 않는다.
pub fn cache_key(source: Source, action: &str, params: &str) -> String {
    format!(
        "{CACHE_FORMAT_VERSION}|{}|{}|{action}|{params}",
        env!("CARGO_PKG_VERSION"),
        source.as_str()
    )
}

/// 객체 키를 모든 깊이에서 정렬한 JSON 문자열. 같은 요청은 키 순서와 상관없이 같은 문자열이다.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (key, value)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// 질의 쌍을 정렬하고 퍼센트 인코딩해 `k=v&k=v`로 잇는다. 값 안의 `&`·`=`가 다른 쌍으로 읽히지 않는다.
pub fn canonical_query(pairs: &[(&str, &str)]) -> String {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    sorted
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ---------- 인증키 가리기 ----------

/// 저장할 본문에서 인증키를 지운다. 원천이 `법령상세링크` 같은 곳에 되돌려 보내는 `OC=<키>`는
/// `OC=***`로 바꾸고, 그래도 키가 남아 있으면(링크가 아닌 곳에 있으면) 저장하지 않는다(`None`).
fn redact_secret<'a>(bytes: &'a [u8], secret: Option<&str>) -> Option<Cow<'a, [u8]>> {
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return Some(Cow::Borrowed(bytes));
    };
    let forms = secret_forms(secret);
    let mut out = bytes.to_vec();
    for form in &forms {
        out = replace_all(
            &out,
            format!("OC={form}").as_bytes(),
            format!("OC={REDACTED}").as_bytes(),
        );
    }
    if forms.iter().any(|form| contains(&out, form.as_bytes())) {
        return None;
    }
    Some(Cow::Owned(out))
}

/// 본문에 실려 올 수 있는 인증키 표기: 그대로, 퍼센트 인코딩, JSON 이스케이프.
fn secret_forms(secret: &str) -> Vec<String> {
    let json = Value::String(secret.to_string()).to_string();
    let mut forms = vec![
        secret.to_string(),
        percent_encode(secret),
        json[1..json.len() - 1].to_string(),
    ];
    forms.dedup();
    forms.sort();
    forms.dedup();
    forms
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn replace_all(haystack: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(haystack.len());
    let mut i = 0;
    while i < haystack.len() {
        if haystack[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(haystack[i]);
            i += 1;
        }
    }
    out
}

// ---------- 핸들과 클라이언트 쪽 캐시 ----------

/// 캐시 파일을 처음 쓸 때 연다. 열지 못하면 진단에 `unavailable`을 남기고 캐시 없이 간다.
pub struct StoreHandle {
    path: Option<PathBuf>,
    options: CacheOptions,
    clock: Rc<dyn Clock>,
    diagnostics: Rc<Diagnostics>,
    opened: OnceCell<Option<CacheStore>>,
}

impl StoreHandle {
    /// `path`가 `None`이면 캐시 위치를 정하지 못한 것이다.
    pub fn new(
        path: Option<PathBuf>,
        options: CacheOptions,
        clock: Rc<dyn Clock>,
        diagnostics: Rc<Diagnostics>,
    ) -> Self {
        Self {
            path,
            options,
            clock,
            diagnostics,
            opened: OnceCell::new(),
        }
    }

    pub fn store(&self) -> Option<&CacheStore> {
        self.opened
            .get_or_init(|| {
                let opened = self
                    .path
                    .as_deref()
                    .and_then(|path| CacheStore::open(path, &self.options, &*self.clock).ok());
                if opened.is_none() {
                    self.diagnostics.mark_unavailable();
                }
                opened
            })
            .as_ref()
    }
}

/// 읽기 한 번의 캐시 조회 결과.
pub enum Lookup {
    Hit(CachedEntry),
    /// 원천에서 받아야 한다. `Fetch`를 `ClientCache::store`에 넘기면 요청 시각으로 저장한다.
    Miss(Fetch),
}

/// 원천에서 받기로 한 시각.
#[derive(Debug, Clone, Copy)]
pub struct Fetch {
    at_ms: i64,
}

/// 클라이언트가 읽기 전에 보는 캐시. `bypass`면 읽지 않고(`--no-cache`) 새 결과는 그대로 쓴다.
pub struct ClientCache {
    handle: Rc<StoreHandle>,
    clock: Rc<dyn Clock>,
    diagnostics: Rc<Diagnostics>,
    bypass: bool,
}

impl ClientCache {
    pub fn new(
        handle: Rc<StoreHandle>,
        clock: Rc<dyn Clock>,
        diagnostics: Rc<Diagnostics>,
        bypass: bool,
    ) -> Self {
        Self {
            handle,
            clock,
            diagnostics,
            bypass,
        }
    }

    pub fn lookup(&self, key: &str) -> Lookup {
        let now = self.clock.now_ms();
        let miss = |why| {
            self.diagnostics.record_network_read(why, now);
            Lookup::Miss(Fetch { at_ms: now })
        };
        if self.bypass {
            return miss(NetworkRead::Bypass);
        }
        let Some(store) = self.handle.store() else {
            return miss(NetworkRead::Unavailable);
        };
        match store.get(key, now) {
            Ok(Some(entry)) => {
                self.diagnostics.record_hit(entry.stored_at_ms);
                Lookup::Hit(entry)
            }
            Ok(None) => miss(NetworkRead::Miss),
            Err(_) => miss(NetworkRead::Unavailable),
        }
    }

    /// 판정을 통과한 응답을 저장한다. `secret`(인증키)이 본문에 남게 되는 응답은 저장하지 않는다.
    /// 쓰기에 실패해도 명령은 계속하고 진단에만 남긴다.
    pub fn store(
        &self,
        fetch: Fetch,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        ttl_ms: i64,
        secret: Option<&str>,
    ) {
        let Some(store) = self.handle.store() else {
            return;
        };
        if let (Some(secret), Some(content_type)) = (secret, content_type)
            && !secret.is_empty()
            && content_type.contains(secret)
        {
            return;
        }
        let Some(body) = redact_secret(body, secret) else {
            return;
        };
        if store
            .put(key, &body, content_type, fetch.at_ms, ttl_ms)
            .is_err()
        {
            self.diagnostics.mark_unavailable();
        }
    }
}

/// 해석을 끝까지 통과한 뒤에만 저장하려고 쓰기를 미뤄 둔 응답. `commit`을 부르지 않고 버리면 저장하지 않는다.
/// 클라이언트는 응답을 해석해 성공한 자리에서만 `commit`한다(저장 결정이 여기 한 곳에 모인다).
#[derive(Default)]
pub struct Pending(Option<PendingEntry>);

struct PendingEntry {
    cache: Rc<ClientCache>,
    fetch: Fetch,
    key: String,
    body: Vec<u8>,
    content_type: Option<String>,
    ttl_ms: i64,
    secret: Option<String>,
}

impl Pending {
    /// 저장할 것이 없는 경우(캐시가 없거나 캐시에서 읽은 응답).
    pub fn none() -> Self {
        Self(None)
    }

    pub fn commit(self) {
        if let Some(e) = self.0 {
            e.cache.store(
                e.fetch,
                &e.key,
                &e.body,
                e.content_type.as_deref(),
                e.ttl_ms,
                e.secret.as_deref(),
            );
        }
    }
}

impl ClientCache {
    /// 응답을 바로 저장하지 않고 미뤄 둔다.
    pub fn defer(
        self: &Rc<Self>,
        fetch: Fetch,
        key: &str,
        response: &Response,
        ttl_ms: i64,
        secret: Option<&str>,
    ) -> Pending {
        Pending(Some(PendingEntry {
            cache: Rc::clone(self),
            fetch,
            key: key.to_string(),
            body: response.body.clone(),
            content_type: response.content_type.clone(),
            ttl_ms,
            secret: secret.map(str::to_string),
        }))
    }
}

// ---------- 원천 간격 ----------

/// 요청 시작 시각을 원천별로 띄운다. 간격은 캐시 파일에 예약해 같은 파일을 쓰는 다른 프로세스와도 지킨다.
/// 파일을 쓸 수 없으면 이 프로세스 안에서만 지킨다.
pub struct ThrottleTransport<T> {
    inner: T,
    source: Source,
    interval_ms: i64,
    handle: Rc<StoreHandle>,
    clock: Rc<dyn Clock>,
    sleeper: Rc<dyn Sleeper>,
    diagnostics: Rc<Diagnostics>,
    /// 이 프로세스가 마지막으로 예약한 슬롯 뒤의 허용 시각.
    local_next_ms: Cell<i64>,
}

impl<T: Transport> ThrottleTransport<T> {
    pub fn new(
        inner: T,
        source: Source,
        interval: Duration,
        handle: Rc<StoreHandle>,
        clock: Rc<dyn Clock>,
        sleeper: Rc<dyn Sleeper>,
        diagnostics: Rc<Diagnostics>,
    ) -> Self {
        Self {
            inner,
            source,
            interval_ms: i64::try_from(interval.as_millis()).unwrap_or(i64::MAX),
            handle,
            clock,
            sleeper,
            diagnostics,
            local_next_ms: Cell::new(i64::MIN),
        }
    }
}

impl<T: Transport> Transport for ThrottleTransport<T> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        let now = self.clock.now_ms();
        let earliest = now.max(self.local_next_ms.get());
        let slot = match self.handle.store() {
            Some(store) => store
                .reserve_slot(self.source.as_str(), earliest, self.interval_ms)
                .unwrap_or_else(|_| {
                    self.diagnostics.mark_unavailable();
                    earliest
                }),
            None => earliest,
        };
        self.local_next_ms
            .set(slot.saturating_add(self.interval_ms));
        if let Ok(wait) = u64::try_from(slot - now)
            && wait > 0
        {
            self.sleeper.sleep(Duration::from_millis(wait));
        }
        self.inner.send(request)
    }
}
