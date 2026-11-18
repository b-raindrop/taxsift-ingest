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
use crate::http::{
    DEFAULT_TIMEOUT, RUN_WALL_BUDGET_MS, Request, Response, RunBudget, Transport, TransportError,
};
use crate::model::Source;
use crate::runtime::{Clock, Sleeper};

pub const CACHE_FILE_NAME: &str = "cache.sqlite3";
/// 저장 형식 버전. 키의 첫 칸이라 올리면 이전 항목이 모두 다른 키가 되어 쓰이지 않는다.
pub const CACHE_FORMAT_VERSION: u32 = 1;
pub const DEFAULT_CAP_BYTES: u64 = 200 * 1024 * 1024;
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// 상한을 넘으면 이 비율까지 오래된 항목부터 지운다.
const EVICT_TO_PERCENT: u64 = 90;
/// 한 번의 정리에서 파일 크기를 다시 재며 더 지우는 최대 횟수.
const MAX_EVICT_ROUNDS: usize = 16;
/// 복구를 프로세스 사이에서 직렬화하는 잠금 파일 이름(캐시 폴더 안).
const LOCK_FILE_NAME: &str = "cache.lock";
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
    path: PathBuf,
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

fn io_error(error: std::io::Error) -> CacheError {
    CacheError(error.to_string())
}

/// 캐시 파일이 있는 폴더. 상대 경로에 폴더가 없으면 현재 폴더다.
fn dir_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// 캐시 폴더, 캐시 파일, WAL, SHM 가운데 심볼릭 링크가 있으면 쓰지 않는다. 링크 너머의 다른 파일을 건드릴 수 있다.
fn check_no_symlinks(path: &Path) -> std::io::Result<()> {
    let dir = dir_of(path);
    let linked = [dir.to_path_buf(), path.to_path_buf()]
        .into_iter()
        .chain(["-wal", "-shm"].map(|suffix| sidecar(path, suffix)))
        .find(|p| is_symlink(p));
    match linked {
        Some(p) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("심볼릭 링크라서 쓰지 않는다: {}", p.display()),
        )),
        None => Ok(()),
    }
}

/// 캐시 폴더가 없으면 만든다. Unix에서는 소유자만 접근하게(0700) 한다.
fn create_cache_dir(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

impl CacheStore {
    /// 파일을 열고(없으면 만들고) 점검한다. 데이터베이스가 아니거나 손상됐으면 `recover`가
    /// `cache.sqlite3.corrupt-<unix_ms>`로 옮기고 새로 만든다. 심볼릭 링크는 따라가지 않는다.
    pub fn open(
        path: &Path,
        options: &CacheOptions,
        clock: &dyn Clock,
    ) -> Result<Self, CacheError> {
        let dir = dir_of(path);
        if is_symlink(dir) {
            check_no_symlinks(path).map_err(io_error)?;
        }
        create_cache_dir(dir).map_err(io_error)?;
        check_no_symlinks(path).map_err(io_error)?;
        match Self::try_open(path, options) {
            Ok(store) => Ok(store),
            Err(OpenFailure::Other(error)) => Err(error),
            Err(OpenFailure::Corrupt) => recover(path, options, clock),
        }
    }

    fn try_open(path: &Path, options: &CacheOptions) -> Result<Self, OpenFailure> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(options.busy_timeout)?;
        // 새 파일일 때만 바로 적용된다. 정리한 뒤 `incremental_vacuum`으로 파일을 줄이려면 표를 만들기 전에 정해야 한다.
        conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
        // 이 설정 없이 만든 기존 파일은 한 번 `VACUUM`으로 바꾼다(파일 전체를 다시 쓴다).
        let auto_vacuum: i64 = conn.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?;
        if auto_vacuum != 2 {
            conn.execute_batch("VACUUM")?;
        }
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
            path: path.to_path_buf(),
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

    /// 항목을 저장한다. 파일이 상한을 넘으면 오래된 항목부터 지워 상한의 90 % 이하로 줄인다.
    /// 상한은 항목 크기의 합이 아니라 실제 파일 크기(데이터베이스 쪽 수 × 쪽 크기 + WAL)로 판단한다.
    /// 이미 상한을 넘었는데 줄이지 못하면(다른 프로세스의 긴 읽기가 WAL 정리를 막는 등) 쓰지 않고 오류다.
    pub fn put(
        &self,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        stored_at_ms: i64,
        ttl_ms: i64,
    ) -> Result<(), CacheError> {
        if self.actual_bytes() > self.cap_bytes {
            self.reclaim();
            // WAL을 비웠는데도 넘으면 항목을 지운다. WAL이 남았으면 지우기도 WAL을 키울 뿐이라 하지 않는다.
            if self.actual_bytes() > self.cap_bytes && self.wal_bytes() == 0 {
                self.shrink(stored_at_ms);
            }
            if self.actual_bytes() > self.cap_bytes {
                return Err(CacheError(
                    "캐시 파일이 상한을 넘어 더 쓰지 않는다".to_string(),
                ));
            }
        }
        let size = key.len() + body.len() + content_type.map_or(0, str::len);
        let size = i64::try_from(size).unwrap_or(i64::MAX);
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
            Ok(())
        })?;
        // 항목은 이미 저장됐다. 정리에 실패해도 쓰기는 성공이다.
        self.shrink(stored_at_ms);
        Ok(())
    }

    /// 실제 파일 크기: 데이터베이스(쪽 수 × 쪽 크기)와 WAL 파일.
    fn actual_bytes(&self) -> u64 {
        let pragma = |name: &str| -> u64 {
            self.conn
                .query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, i64>(0))
                .ok()
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0)
        };
        pragma("page_count") * pragma("page_size") + self.wal_bytes()
    }

    fn wal_bytes(&self) -> u64 {
        std::fs::metadata(sidecar(&self.path, "-wal")).map_or(0, |m| m.len())
    }

    fn shrink(&self, now_ms: i64) {
        if self.actual_bytes() <= self.cap_bytes {
            return;
        }
        let target = self.cap_bytes / 100 * EVICT_TO_PERCENT;
        let _ = self.immediate(|conn| {
            conn.execute("DELETE FROM entries WHERE expires_at_ms <= ?1", [now_ms])
        });
        self.reclaim();
        // 지운 항목 크기와 실제 파일 크기가 다르므로(쪽 구조, 빈 쪽) 파일 크기를 다시 재며 필요한 만큼 더 지운다.
        for _ in 0..MAX_EVICT_ROUNDS {
            let actual = self.actual_bytes();
            if actual <= target {
                return;
            }
            let need = i64::try_from(actual - target).unwrap_or(i64::MAX);
            match self.immediate(|conn| delete_oldest(conn, need)) {
                Ok(0) | Err(_) => return,
                Ok(_) => self.reclaim(),
            }
            // 지워도 줄지 않으면(WAL 정리가 막힘) 더 지우지 않는다. 지우기도 WAL에 쌓인다.
            if self.actual_bytes() >= actual {
                return;
            }
        }
    }

    /// 빈 쪽을 돌려주고 WAL을 비운다. 실패해도 캐시 내용에는 영향이 없다.
    fn reclaim(&self) {
        let _ = self.conn.execute_batch("PRAGMA incremental_vacuum");
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    /// 원천의 다음 요청 시작 시각을 예약한다. `earliest_ms`보다 빠르지 않고, 같은 파일을 쓰는 다른
    /// 프로세스가 예약한 시각 뒤다. 예약한 시각(UNIX 밀리초)을 돌려주고, 그 `interval_ms` 뒤를 다음 허용 시각으로 적는다.
    pub fn reserve_slot(
        &self,
        source: &str,
        earliest_ms: i64,
        interval_ms: i64,
    ) -> Result<i64, CacheError> {
        Ok(self
            .reserve_slot_before(source, earliest_ms, interval_ms, i64::MAX)?
            .unwrap_or(earliest_ms))
    }

    /// `reserve_slot`과 같지만 슬롯이 `deadline_ms`보다 늦으면 예약하지 않고 `None`을 돌려준다.
    /// 쓰지 않을 슬롯으로 다른 프로세스의 허용 시각을 밀지 않는다. `earliest_ms`를 지금으로 본다.
    pub fn reserve_slot_before(
        &self,
        source: &str,
        earliest_ms: i64,
        interval_ms: i64,
        deadline_ms: i64,
    ) -> Result<Option<i64>, CacheError> {
        self.reserve(source, || earliest_ms, i64::MIN, interval_ms, deadline_ms)
    }

    /// 쓰기 잠금을 잡은 뒤에 `clock`을 읽어 슬롯을 예약한다. 잠금을 기다리는 사이 시간이 흘러도
    /// 지난 시각으로 예약하지 않는다. 슬롯은 지금과 `floor_ms`(이 프로세스의 다음 허용 시각)보다 빠르지 않다.
    pub fn reserve_slot_at(
        &self,
        source: &str,
        clock: &dyn Clock,
        floor_ms: i64,
        interval_ms: i64,
        deadline_ms: i64,
    ) -> Result<Option<i64>, CacheError> {
        self.reserve(
            source,
            || clock.now_ms(),
            floor_ms,
            interval_ms,
            deadline_ms,
        )
    }

    fn reserve(
        &self,
        source: &str,
        now: impl FnOnce() -> i64,
        floor_ms: i64,
        interval_ms: i64,
        deadline_ms: i64,
    ) -> Result<Option<i64>, CacheError> {
        self.immediate(|conn| {
            let now = now();
            let next: Option<i64> = conn
                .query_row(
                    "SELECT next_allowed_ms FROM throttle WHERE source = ?1",
                    [source],
                    |row| row.get(0),
                )
                .optional()?;
            // 어떤 실행도 자기 마감(시작 + 실행 예산) 뒤의 슬롯은 예약하지 않는다. 지금 + 예산 + 간격보다
            // 먼 값은 시계가 뒤로 돌아갔거나 손상된 기록이므로 버리고 지금부터 다시 센다.
            let horizon = now
                .saturating_add(i64::try_from(RUN_WALL_BUDGET_MS).unwrap_or(i64::MAX))
                .saturating_add(interval_ms);
            let next = next.filter(|next| *next <= horizon);
            let slot = now.max(floor_ms).max(next.unwrap_or(i64::MIN));
            if slot > deadline_ms {
                return Ok(None);
            }
            conn.execute(
                "INSERT OR REPLACE INTO throttle (source, next_allowed_ms) VALUES (?1, ?2)",
                params![source, slot.saturating_add(interval_ms)],
            )?;
            Ok(Some(slot))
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

/// 손상된 캐시를 복구한다. 캐시 폴더의 `cache.lock`을 배타 잠금으로 잡고, 잠금 안에서 파일이
/// 아직 손상인지 다시 확인한 뒤에만 옮긴다. 다른 프로세스가 먼저 복구했다면 그 새 파일을 그대로 쓴다.
pub fn recover(
    path: &Path,
    options: &CacheOptions,
    clock: &dyn Clock,
) -> Result<CacheStore, CacheError> {
    check_no_symlinks(path).map_err(io_error)?;
    let lock_path = dir_of(path).join(LOCK_FILE_NAME);
    if is_symlink(&lock_path) {
        return Err(CacheError("잠금 파일이 심볼릭 링크다".to_string()));
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(io_error)?;
    // 다른 프로세스가 복구 중이면 기다리지 않는다. 이번 실행은 캐시 없이 간다(실행 시간 한도 밖에서 멈추지 않게).
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(CacheError(
                "다른 프로세스가 캐시를 복구하고 있다".to_string(),
            ));
        }
        Err(std::fs::TryLockError::Error(error)) => return Err(io_error(error)),
    }
    let result = match CacheStore::try_open(path, options) {
        Ok(store) => Ok(store),
        Err(OpenFailure::Other(error)) => Err(error),
        Err(OpenFailure::Corrupt) => move_aside(path, clock.now_ms()).and_then(|()| {
            CacheStore::try_open(path, options).map_err(|failure| match failure {
                OpenFailure::Other(error) => error,
                OpenFailure::Corrupt => CacheError("새로 만든 캐시도 손상으로 보인다".to_string()),
            })
        }),
    };
    let _ = lock.unlock();
    result
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 손상된 파일을 `<이름>.corrupt-<unix_ms>`로 옮기고 WAL·SHM은 지운다. 같은 이름이 이미 있으면
/// 덮어쓰지 않고 `-1`, `-2`…를 붙인다. 원본은 조사할 수 있게 남긴다. 복구 잠금 안에서만 부른다.
fn move_aside(path: &Path, now_ms: i64) -> Result<(), CacheError> {
    let base = sidecar(path, &format!(".corrupt-{now_ms}"));
    let moved = (0..1000)
        .map(|n| {
            if n == 0 {
                base.clone()
            } else {
                sidecar(&base, &format!("-{n}"))
            }
        })
        .find(|candidate| std::fs::symlink_metadata(candidate).is_err())
        .ok_or_else(|| CacheError("옮길 이름이 모두 쓰이고 있다".to_string()))?;
    match std::fs::rename(path, &moved) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(e)),
    }
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
    Ok(())
}

/// 캐시 파일과 WAL·SHM을 지운다. 캐시 파일이 있어서 지웠으면 `true`.
/// 폴더나 파일이 심볼릭 링크이면 아무것도 지우지 않고 오류를 돌려준다(링크도 지우지 않는다).
pub fn clear(path: &Path) -> std::io::Result<bool> {
    check_no_symlinks(path)?;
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

/// 가장 오래된 항목부터 `need` 바이트 이상이 되도록 지운다. 지운 항목 수를 돌려준다.
fn delete_oldest(conn: &Connection, need: i64) -> Result<usize, rusqlite::Error> {
    let mut oldest =
        conn.prepare("SELECT key, size FROM entries ORDER BY stored_at_ms ASC, rowid ASC")?;
    let mut rows = oldest.query([])?;
    let mut doomed = Vec::new();
    let mut freed = 0_i64;
    while freed < need {
        let Some(row) = rows.next()? else { break };
        doomed.push(row.get::<_, String>(0)?);
        freed = freed.saturating_add(row.get::<_, i64>(1)?);
    }
    drop(rows);
    drop(oldest);
    for key in &doomed {
        conn.execute("DELETE FROM entries WHERE key = ?1", [key])?;
    }
    Ok(doomed.len())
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

/// 퍼센트 인코딩을 푼다(`%2D`, `%2d` 모두). 잘못된 시퀀스는 그대로 둔다.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 퍼센트 인코딩을 여러 겹(`%252D`) 쓴 값을 풀 때 몇 번까지 푸는지.
const MAX_DECODE_ROUNDS: usize = 4;

/// 문자열에 인증키가 들어 있는지. 그대로 든 경우와 퍼센트 인코딩(대소문자 모두, `+`는 공백, 여러 겹)으로
/// 든 경우를 본다. 더 풀리지 않을 때까지 최대 `MAX_DECODE_ROUNDS`번 푼다.
/// JSON의 `\uXXXX` 이스케이프는 값을 해석할 때 이미 풀리므로 해석한 문자열에 이 함수를 쓴다.
pub fn text_leaks(text: &str, secret: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    [text.to_string(), text.replace('+', " ")]
        .into_iter()
        .any(|mut form| {
            for _ in 0..MAX_DECODE_ROUNDS {
                if form.contains(secret) {
                    return true;
                }
                let decoded = percent_decode(&form);
                if decoded == form {
                    return false;
                }
                form = decoded;
            }
            form.contains(secret)
        })
}

/// 링크의 `OC=<키>`(키는 그대로나 퍼센트 인코딩)를 `OC=***`로 바꾼다.
fn redact_links(text: &str, secret: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("OC=") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| matches!(c, '&' | '#' | '"' | '\'') || c.is_whitespace())
            .unwrap_or(tail.len());
        let (token, after) = tail.split_at(end);
        if token == secret || percent_decode(token) == secret {
            out.push_str(REDACTED);
        } else {
            out.push_str(token);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// JSON 값의 모든 문자열(객체 키 포함)에서 링크의 인증키를 가린다. 그 밖의 위치에 키가 남으면 `false`다.
fn redact_value(value: &mut Value, secret: &str) -> bool {
    match value {
        Value::String(text) => {
            *text = redact_links(text, secret);
            !text_leaks(text, secret)
        }
        Value::Array(items) => items.iter_mut().all(|item| redact_value(item, secret)),
        Value::Object(map) => {
            map.keys().all(|key| !text_leaks(key, secret))
                && map.values_mut().all(|item| redact_value(item, secret))
        }
        _ => true,
    }
}

/// 저장할 본문에서 인증키를 지운다. 본문은 JSON으로 해석해 모든 문자열을 푼 상태로 검사한다
/// (`\uXXXX`, 퍼센트 인코딩 포함). 링크의 `OC=<키>`는 `OC=***`로 바꿔 다시 직렬화하고,
/// 그 밖의 위치에 키가 있거나 JSON이 아니면 저장하지 않는다(`None`). 숫자처럼 문자열이 아닌 값에 든
/// 키까지 잡도록, 실제로 저장할 직렬화 결과를 마지막에 한 번 더 본다.
fn redact_secret<'a>(bytes: &'a [u8], secret: Option<&str>) -> Option<Cow<'a, [u8]>> {
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return Some(Cow::Borrowed(bytes));
    };
    let mut value: Value = serde_json::from_slice(bytes).ok()?;
    if !redact_value(&mut value, secret) {
        return None;
    }
    let stored = serde_json::to_vec(&value).ok()?;
    if text_leaks(&String::from_utf8_lossy(&stored), secret) {
        return None;
    }
    Some(Cow::Owned(stored))
}

const STORED_MEDIA_TYPES: [&str; 4] = ["application/json", "text/json", "text/plain", "text/html"];
const MAX_CONTENT_TYPE_LEN: usize = 100;

/// 저장해도 되는 `Content-Type`만 남긴다: 알려진 미디어 타입과 `charset` 매개변수만, 100자 이하.
/// 그 밖의 값은 저장하지 않는다(`None`). 서버가 임의 문자열을 되돌려 보내도 캐시에 들어가지 않는다.
fn storable_content_type(content_type: &str) -> Option<&str> {
    if content_type.len() > MAX_CONTENT_TYPE_LEN {
        return None;
    }
    let mut parts = content_type.split(';');
    let media = parts.next()?.trim().to_ascii_lowercase();
    if !STORED_MEDIA_TYPES.contains(&media.as_str()) {
        return None;
    }
    for param in parts {
        let (name, value) = param.split_once('=')?;
        let value = value.trim().trim_matches('"');
        let plain = !value.is_empty()
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
        if !name.trim().eq_ignore_ascii_case("charset") || !plain {
            return None;
        }
    }
    Some(content_type)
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
    /// 원천에서 받아야 한다. 받은 응답은 `ClientCache::defer`로 저장을 미뤄 둔다.
    Miss,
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
            self.diagnostics.record_network_read(why);
            Lookup::Miss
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

    /// 판정을 통과한 응답을 `fetched_at_ms`(원천에 요청한 시각)부터 `ttl_ms` 동안 저장한다.
    /// `secret`(인증키)이 본문에 남게 되는 응답은 저장하지 않고, `Content-Type`은 알려진 것만 남긴다.
    /// 쓰기에 실패해도 명령은 계속하고 진단에만 남긴다.
    fn store(
        &self,
        fetched_at_ms: i64,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        ttl_ms: i64,
        secret: Option<&str>,
    ) {
        let Some(store) = self.handle.store() else {
            return;
        };
        let content_type = content_type
            .and_then(storable_content_type)
            .filter(|ct| !secret.is_some_and(|s| text_leaks(ct, s)));
        let Some(body) = redact_secret(body, secret) else {
            return;
        };
        if store
            .put(key, &body, content_type, fetched_at_ms, ttl_ms)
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
    fetched_at_ms: i64,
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
                e.fetched_at_ms,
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
    /// 방금 받은 응답을 바로 저장하지 않고 미뤄 둔다. 저장 시각(TTL 시작)과 `retrieved_at`에는 성공한
    /// 시도를 실제로 내보낸 시각을 쓴다(간격·재시도 대기 뒤). 그 시각을 모르면 지금이다.
    pub fn defer(
        self: &Rc<Self>,
        key: &str,
        response: &Response,
        ttl_ms: i64,
        secret: Option<&str>,
    ) -> Pending {
        let fetched_at_ms = self
            .diagnostics
            .last_sent_ms()
            .unwrap_or_else(|| self.clock.now_ms());
        self.diagnostics.record_fetch_time(fetched_at_ms);
        Pending(Some(PendingEntry {
            cache: Rc::clone(self),
            fetched_at_ms,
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
    budget: Rc<RunBudget>,
    /// 이 프로세스가 마지막으로 예약한 슬롯 뒤의 허용 시각.
    local_next_ms: Cell<i64>,
}

impl<T: Transport> ThrottleTransport<T> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        inner: T,
        source: Source,
        interval: Duration,
        handle: Rc<StoreHandle>,
        clock: Rc<dyn Clock>,
        sleeper: Rc<dyn Sleeper>,
        diagnostics: Rc<Diagnostics>,
        budget: Rc<RunBudget>,
    ) -> Self {
        Self {
            inner,
            source,
            interval_ms: i64::try_from(interval.as_millis()).unwrap_or(i64::MAX),
            handle,
            clock,
            sleeper,
            diagnostics,
            budget,
            local_next_ms: Cell::new(i64::MIN),
        }
    }
}

impl<T: Transport> Transport for ThrottleTransport<T> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        let deadline = self.budget.deadline_ms();
        let floor = self.local_next_ms.get();
        let in_process = || {
            let earliest = self.clock.now_ms().max(floor);
            (earliest <= deadline).then_some(earliest)
        };
        // 슬롯이 실행 마감보다 늦으면 기다리지 않고 예산 초과로 끝낸다(예약도 하지 않는다).
        let slot = match self.handle.store() {
            Some(store) => {
                match store.reserve_slot_at(
                    self.source.as_str(),
                    &*self.clock,
                    floor,
                    self.interval_ms,
                    deadline,
                ) {
                    Ok(slot) => slot,
                    Err(_) => {
                        self.diagnostics.mark_unavailable();
                        in_process()
                    }
                }
            }
            None => in_process(),
        };
        let Some(slot) = slot else {
            return Err(TransportError::BudgetExceeded);
        };
        self.local_next_ms
            .set(slot.saturating_add(self.interval_ms));
        // 예약한 뒤의 지금으로 기다릴 시간을 센다.
        if let Ok(wait) = u64::try_from(slot - self.clock.now_ms())
            && wait > 0
        {
            self.sleeper.sleep(Duration::from_millis(wait));
        }
        // 기다리는 사이 마감이 지났을 수 있다. 보내기 직전에 한 번 더 확인한다.
        if self.budget.expired() {
            return Err(TransportError::BudgetExceeded);
        }
        // 남은 실행 시간이 전송 기본 제한 시간보다 짧으면 그만큼만 기다리게 한다.
        let remaining = Duration::from_millis(self.budget.remaining_ms().max(1));
        let mut timed = request.clone();
        if remaining < DEFAULT_TIMEOUT {
            timed.timeout = Some(timed.timeout.map_or(remaining, |t| t.min(remaining)));
        }
        self.diagnostics.record_sent(self.clock.now_ms());
        self.inner.send(&timed)
    }
}
