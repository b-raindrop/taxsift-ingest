//! SQLite 캐시와 원천 간격. 캐시 파일에는 국세법령정보시스템 응답 항목(`entries`)만 둔다.
//! 법령(law.go.kr)은 인증키를 쓰는 원천이라 캐시하지 않는다(`law` 모듈). 원천별 요청 간격은 캐시 폴더의
//! 간격 파일(`throttle-<원천>.lock`)을 배타 잠금으로 잡고 지킨다.
//!
//! 캐시 오류는 명령을 실패시키지 않는다. 호출하는 쪽은 캐시 없이 계속하고 진단에 `unavailable`을 남긴다.

use std::cell::{Cell, OnceCell};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, params};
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
/// 이 캐시가 만든 SQLite 파일 표시(`PRAGMA application_id`, "TSIC"). 이 표시가 있거나 표가 하나도 없는 빈
/// 파일만 우리 캐시로 보고 옮기거나 지운다. 다른 프로그램의 파일은 건드리지 않는다.
pub const CACHE_APPLICATION_ID: i32 = 0x5453_4943;
pub const DEFAULT_CAP_BYTES: u64 = 200 * 1024 * 1024;
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// 상한을 넘으면 이 비율까지 오래된 항목부터 지운다.
const EVICT_TO_PERCENT: u64 = 90;
/// 한 번의 정리에서 파일 크기를 다시 재며 더 지우는 최대 횟수.
const MAX_EVICT_ROUNDS: usize = 16;
/// 복구를 프로세스 사이에서 직렬화하는 잠금 파일 이름(캐시 폴더 안).
const LOCK_FILE_NAME: &str = "cache.lock";
/// 상한의 몇 %를 넘는 파일은 점검하지 않고 새로 만드는지. 점검(`quick_check`) 시간이 파일 크기에 비례한다.
const REPLACE_ABOVE_PERCENT: u64 = 110;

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

/// 열기 실패의 종류. 손상은 파일을 옮기고 다시 만들고, 오래된 형식이나 너무 큰 파일은 지우고 다시 만들고,
/// 나머지는 캐시 없이 간다.
enum OpenFailure {
    Corrupt,
    Outdated,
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

/// SQLite가 캐시 파일 옆에 두는 파일. 롤백 저널(`-journal`)은 WAL 모드로 바꾸기 전이나 남은 파일이 있을 때 SQLite가
/// 열어 읽으므로(hot journal 복원) WAL·SHM과 똑같이 검사하고 지운다.
const SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// 캐시 폴더, 캐시 파일, WAL, SHM, 롤백 저널 가운데 심볼릭 링크가 있으면 쓰지 않는다. 링크 너머의 다른 파일을 건드릴 수 있다.
fn check_no_symlinks(path: &Path) -> std::io::Result<()> {
    let dir = dir_of(path);
    let linked = [dir.to_path_buf(), path.to_path_buf()]
        .into_iter()
        .chain(SIDECARS.map(|suffix| sidecar(path, suffix)))
        .find(|p| is_symlink(p));
    match linked {
        Some(p) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("심볼릭 링크라서 쓰지 않는다: {}", p.display()),
        )),
        None => Ok(()),
    }
}

/// 링크가 하나뿐인 일반 파일인지. 심볼릭 링크, FIFO 같은 특수 파일, 하드 링크는 거부한다. 특수 파일은 여는 데서
/// 멈출 수 있고(FIFO), 하드 링크는 쓰기가 다른 이름의 파일에 닿는다. Unix에서는 현재 사용자 소유이고 그룹·다른
/// 사용자가 쓸 수 없어야 한다(폴더를 지켜도 파일 권한이 열려 있으면 다른 사용자가 내용을 바꿀 수 있다).
fn check_plain_metadata(meta: &std::fs::Metadata) -> std::io::Result<()> {
    let refuse = |why: &str| {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            why.to_string(),
        ))
    };
    if !meta.file_type().is_file() {
        return refuse("일반 파일이 아니라서 쓰지 않는다");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            return refuse("하드 링크가 있는 파일이라서 쓰지 않는다");
        }
        if meta.uid() != current_uid() || meta.mode() & 0o022 != 0 {
            return refuse("다른 사용자가 바꿀 수 있는 파일이라서 쓰지 않는다");
        }
    }
    Ok(())
}

/// 이미 있는 경로가 링크가 하나뿐인 일반 파일이고 다른 사용자가 바꿀 수 없는지 본다(없으면 통과).
/// Windows는 메타데이터로 링크 수를 알 수 없어, 링크를 따라가지 않고 속성만 읽는 핸들을 열어 확인한다.
fn check_plain_file(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            check_plain_metadata(&meta)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let mut options = std::fs::OpenOptions::new();
                options.access_mode(windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES);
                no_follow(&mut options);
                check_handle(&options.open(path)?)?;
            }
            check_file_acl(path)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// 연 핸들이 가리키는 파일의 링크 수와 재분석 지점(심볼릭 링크·정션 등) 여부를 본다(#39). 표준 라이브러리는 Windows
/// 링크 수를 안정 API로 주지 않아 `GetFileInformationByHandle`을 직접 부른다. Unix는 `check_plain_metadata`가 본다.
#[cfg(windows)]
fn check_handle(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
    };
    // SAFETY: BY_HANDLE_FILE_INFORMATION은 정수만 담은 구조체라 0으로 채워도 된다. 핸들은 file이 살아 있는 동안 유효하다.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let refuse = |why: &str| {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            why.to_string(),
        ))
    };
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return refuse("재분석 지점(링크)이라서 쓰지 않는다");
    }
    if info.nNumberOfLinks > 1 {
        return refuse("하드 링크가 있는 파일이라서 쓰지 않는다");
    }
    Ok(())
}

/// 파일의 macOS ACL이 다른 사용자에게 쓰기를 주면 거부한다. 파일의 쓰기·덧붙이기 권한은 폴더의 이름 만들기와 같은
/// 비트다.
fn check_file_acl(path: &Path) -> std::io::Result<()> {
    if acl_lets_others_change(path)? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "ACL로 다른 사용자가 바꿀 수 있는 파일이라서 쓰지 않는다: {}",
                path.display()
            ),
        ));
    }
    Ok(())
}

/// 캐시 파일과 WAL·SHM·롤백 저널이 심볼릭 링크·특수 파일·하드 링크가 아니고 다른 사용자가 바꿀 수 없는지 본다.
fn check_cache_files(path: &Path) -> std::io::Result<()> {
    check_no_symlinks(path)?;
    std::iter::once(path.to_path_buf())
        .chain(SIDECARS.map(|suffix| sidecar(path, suffix)))
        .try_for_each(|p| check_plain_file(&p))
}

/// 잠금·간격 파일을 연다(없으면 Unix에서 0600으로 만든다). 연 핸들이 링크가 하나뿐인 일반 파일이어야 한다.
/// Unix에서는 `O_NOFOLLOW`로 마지막 이름이 심볼릭 링크면 열지 않고, `O_NONBLOCK`으로 FIFO에서 멈추지 않는다.
/// Windows에서는 `FILE_FLAG_OPEN_REPARSE_POINT`로 링크 자체를 열고, 연 핸들의 속성과 링크 수를 본다.
/// 확인과 열기(또는 연 핸들 확인)가 같은 파일을 보므로 사이에 바꿔치기할 틈이 없다.
fn open_plain(path: &Path, read: bool) -> std::io::Result<File> {
    check_plain_file(path)?;
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).read(read).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    no_follow(&mut options);
    let file = options.open(path)?;
    check_plain_metadata(&file.metadata()?)?;
    #[cfg(windows)]
    check_handle(&file)?;
    check_file_acl(path)?;
    Ok(file)
}

/// 마지막 이름이 링크면 따라가지 않는다. Unix는 `O_NOFOLLOW`(링크면 열지 않음)와 `O_NONBLOCK`(FIFO 같은 특수
/// 파일에서 기다리지 않음, 일반 파일의 읽기·쓰기에는 영향 없음), Windows는 `FILE_FLAG_OPEN_REPARSE_POINT`(링크
/// 자체를 연다. 그 핸들은 `check_handle`이 거부한다).
fn no_follow(options: &mut std::fs::OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = options;
}

fn refuse(place: &Path, why: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        format!("{why}: {}", place.display()),
    ))
}

/// 캐시 폴더를 (없으면 만들어) 다른 로컬 사용자가 바꿔치기할 수 없는 곳인지 확인한다(#37).
fn ensure_trusted_dir(dir: &Path) -> std::io::Result<()> {
    walk_dir(dir, true)
}

/// 이미 있는 캐시 폴더가 다른 로컬 사용자가 바꿔치기할 수 없는 곳인지 확인한다(#37). 없으면 `NotFound`.
fn check_trusted_dir(dir: &Path) -> std::io::Result<()> {
    walk_dir(dir, false)
}

#[cfg(unix)]
fn current_uid() -> u32 {
    // SAFETY: geteuid는 인자가 없고 실패하지 않는다.
    unsafe { libc::geteuid() }
}

/// 경로를 `/`부터 구성요소 하나씩 따라간다. 링크는 커널에 맡기지 않고 직접 풀어, 거치는 모든 폴더와 링크를 본다.
///
/// - 거치는 폴더: root나 현재 사용자 소유이고, 그룹·다른 사용자가 쓸 수 있으면 sticky 비트(/tmp처럼 남의 항목을
///   지우거나 바꿀 수 없음)가 있어야 한다.
/// - 거치는 링크: 링크 자체가 root나 현재 사용자 소유여야 한다(sticky 폴더 안의 링크는 소유자가 바꿀 수 있다).
///   링크가 든 폴더는 앞에서 본 폴더다. 링크 대상도 같은 방식으로 따라가므로 이어진 링크의 중간도 검사된다.
///   macOS의 /var → /private/var 같은 링크는 그대로 따라간다.
/// - 캐시 폴더: 마지막 구성요소가 링크면 거부한다. 경로를 다 푼 뒤 실제로 도착한 폴더(`..`나 `/`로 끝나는 경로
///   포함)는 현재 사용자 소유이고 그룹·다른 사용자가 쓸 수 없어야 한다.
/// - macOS에서는 거치는 폴더와 캐시 폴더의 ACL도 본다(`acl_lets_others_change`). 리눅스 POSIX ACL은 mask가 그룹
///   권한 비트에 나타나므로 mode 검사로 충분하다.
/// - `create`이면 없는 구성요소를 하나씩 0700으로 만든다. `mkdir`은 이미 있는 이름(링크 포함)을 따라가지 않으므로,
///   다른 사용자가 그 사이에 이름을 먼저 만들었으면 만든 뒤의 검사에서 거부된다.
///
/// 이렇게 확인한 경로는 어느 구성요소도 다른 사용자가 바꿀 수 없으므로, 확인한 뒤 같은 경로로 여는 사이에 다른
/// 사용자가 끼어들 틈이 없다. 같은 사용자의 프로세스는 캐시 파일을 바로 고칠 수도 있으므로 위협으로 보지 않는다.
#[cfg(unix)]
fn walk_dir(dir: &Path, create: bool) -> std::io::Result<()> {
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::Component;
    /// 리눅스 커널의 링크 해석 한도와 같다.
    const MAX_LINKS: usize = 40;
    fn parts(path: &Path) -> Vec<OsString> {
        path.components()
            .filter_map(|c| match c {
                Component::Normal(name) => Some(name.to_os_string()),
                Component::ParentDir => Some(OsString::from("..")),
                _ => None,
            })
            .collect()
    }
    let me = current_uid();
    let others_cannot_change = |path: &Path, meta: &std::fs::Metadata| -> std::io::Result<bool> {
        let shared = meta.mode() & 0o022 != 0;
        let sticky = meta.mode() & 0o1000 != 0;
        Ok((meta.uid() == me || meta.uid() == 0)
            && (!shared || sticky)
            && !acl_lets_others_change(path)?)
    };
    let mut current = PathBuf::from("/");
    if !others_cannot_change(&current, &std::fs::metadata(&current)?)? {
        return refuse(&current, "다른 사용자가 바꿀 수 있는 상위 폴더다");
    }
    let mut pending: VecDeque<OsString> = parts(&std::path::absolute(dir)?).into();
    let mut links = 0;
    while let Some(part) = pending.pop_front() {
        if part == ".." {
            // `current`는 링크를 모두 푼 실제 폴더이므로 한 단계 위가 곧 `..`이다.
            current.pop();
            continue;
        }
        let next = current.join(&part);
        let last = pending.is_empty();
        let meta = match std::fs::symlink_metadata(&next) {
            Ok(meta) => meta,
            Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::DirBuilder::new().mode(0o700).create(&next) {
                    Ok(()) => {}
                    // 다른 프로세스가 먼저 만들었다. 무엇이 생겼는지 아래에서 다시 본다.
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
                std::fs::symlink_metadata(&next)?
            }
            Err(e) => return Err(e),
        };
        if meta.file_type().is_symlink() {
            if last {
                return refuse(&next, "캐시 폴더가 심볼릭 링크다");
            }
            links += 1;
            if links > MAX_LINKS {
                return refuse(&next, "링크가 너무 많이 이어진다");
            }
            if meta.uid() != me && meta.uid() != 0 {
                return refuse(&next, "다른 사용자가 소유한 링크다");
            }
            // macOS에서는 링크 자체의 ACL로 다른 사용자가 링크를 지울(바꿔 만들) 수 있다.
            if acl_lets_others_change(&next)? {
                return refuse(&next, "ACL로 다른 사용자가 바꿀 수 있는 링크다");
            }
            let target = std::fs::read_link(&next)?;
            if target.is_absolute() {
                current = PathBuf::from("/");
            }
            for part in parts(&target).into_iter().rev() {
                pending.push_front(part);
            }
            continue;
        }
        if !meta.is_dir() {
            return refuse(&next, "폴더가 아니다");
        }
        if !others_cannot_change(&next, &meta)? {
            return refuse(&next, "다른 사용자가 바꿀 수 있는 상위 폴더다");
        }
        current = next;
    }
    // 마지막 구성요소가 `..`이거나 경로가 `/`이면 반복이 폴더 검사 없이 끝난다. 실제로 도착한 폴더를 따로 본다.
    let meta = std::fs::symlink_metadata(&current)?;
    if meta.uid() != me {
        return refuse(&current, "캐시 폴더의 소유자가 현재 사용자가 아니다");
    }
    if meta.mode() & 0o022 != 0 || acl_lets_others_change(&current)? {
        return refuse(&current, "그룹이나 다른 사용자가 쓸 수 있는 캐시 폴더다");
    }
    Ok(())
}

/// 폴더의 macOS ACL에 이름을 만들거나 지우거나 권한·소유자를 바꾸는 권한을 주는 허용 항목이 있는지 본다. ACL은
/// mode 비트와 따로 다른 사용자에게 이런 권한을 줄 수 있다. 홈 폴더의 `group:everyone deny delete`처럼 거부
/// 항목만 있으면 문제없다. 허용 항목은 누구에게 주는지 따지지 않고 거부한다(자기 자신에게 준 항목도). 상속 전용
/// 항목도 그 안에 새로 만드는 파일에 붙으므로 똑같이 본다. 항목을 읽지 못하면 바꿀 수 있다고 본다.
#[cfg(target_os = "macos")]
fn acl_lets_others_change(path: &Path) -> std::io::Result<bool> {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    // 값은 macOS SDK의 sys/acl.h를 따른다.
    const ACL_TYPE_EXTENDED: c_int = 0x0000_0100;
    const ACL_FIRST_ENTRY: c_int = 0;
    const ACL_NEXT_ENTRY: c_int = -1;
    const ACL_EXTENDED_ALLOW: c_int = 1;
    const CHANGING: [c_int; 6] = [
        1 << 2,  // ACL_ADD_FILE
        1 << 4,  // ACL_DELETE
        1 << 5,  // ACL_ADD_SUBDIRECTORY
        1 << 6,  // ACL_DELETE_CHILD
        1 << 12, // ACL_WRITE_SECURITY
        1 << 13, // ACL_CHANGE_OWNER
    ];
    unsafe extern "C" {
        fn acl_get_link_np(path: *const c_char, kind: c_int) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, entry_id: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_int) -> c_int;
        fn acl_get_permset(entry: *mut c_void, permset: *mut *mut c_void) -> c_int;
        fn acl_get_perm_np(permset: *mut c_void, perm: c_int) -> c_int;
        fn acl_free(object: *mut c_void) -> c_int;
    }
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: c_path는 NUL로 끝나는 문자열이고 호출 동안 살아 있다. 링크를 따라가지 않는다.
    let acl = unsafe { acl_get_link_np(c_path.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let error = std::io::Error::last_os_error();
        // ACL이 없으면 ENOENT다.
        return match error.raw_os_error() {
            Some(libc::ENOENT) => Ok(false),
            _ => Err(error),
        };
    }
    let mut changing = false;
    let mut entry_id = ACL_FIRST_ENTRY;
    let mut entry = std::ptr::null_mut();
    // SAFETY: acl은 위에서 받은 유효한 ACL이고 아래 acl_free 전까지만 쓴다. entry·permset은 acl 안을 가리킨다.
    unsafe {
        while acl_get_entry(acl, entry_id, &mut entry) == 0 {
            entry_id = ACL_NEXT_ENTRY;
            let mut tag = 0;
            let mut permset = std::ptr::null_mut();
            if acl_get_tag_type(entry, &mut tag) != 0 || acl_get_permset(entry, &mut permset) != 0 {
                changing = true;
                break;
            }
            // acl_get_perm_np는 있으면 1, 없으면 0, 오류면 -1이다. 오류도 있다고 본다.
            if tag == ACL_EXTENDED_ALLOW
                && CHANGING
                    .iter()
                    .any(|&perm| acl_get_perm_np(permset, perm) != 0)
            {
                changing = true;
                break;
            }
        }
        acl_free(acl);
    }
    Ok(changing)
}

/// macOS 밖에서는 ACL을 보지 않는다. 리눅스 POSIX ACL은 mask가 그룹 권한 비트에 나타나 mode 검사에 걸린다.
/// Windows는 소유자·권한을 검사하지 않는다(#39).
#[cfg(not(target_os = "macos"))]
fn acl_lets_others_change(_path: &Path) -> std::io::Result<bool> {
    Ok(false)
}

/// Unix가 아니면 소유자·권한(ACL)을 검사하지 않는다. 캐시 폴더가 심볼릭 링크인지만 본다.
#[cfg(not(unix))]
fn walk_dir(dir: &Path, create: bool) -> std::io::Result<()> {
    if is_symlink(dir) {
        return refuse(dir, "캐시 폴더가 심볼릭 링크다");
    }
    if create {
        std::fs::create_dir_all(dir)?;
    }
    if !dir.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("캐시 폴더가 없다: {}", dir.display()),
        ));
    }
    Ok(())
}

/// SQLite에 넘길 경로와 플래그. Unix에서는 폴더 경로의 링크를 모두 푼 실제 경로를 넘기고 `SQLITE_OPEN_NOFOLLOW`를
/// 켠다. SQLite는 이 플래그가 있으면 경로 어디에든 링크가 있으면 열지 않는다(macOS의 /var도 링크다). 폴더는
/// `check_trusted_dir`·`ensure_trusted_dir`로 이미 확인했으므로, 실제 경로로 바꾸면 이 플래그가 막는 것은 캐시 파일 이름 자체의 링크다.
fn sqlite_target(path: &Path) -> std::io::Result<(PathBuf, OpenFlags)> {
    #[cfg(unix)]
    {
        let name = path.file_name().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "캐시 파일 이름이 없다")
        })?;
        let real = std::fs::canonicalize(dir_of(path))?.join(name);
        Ok((real, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW))
    }
    #[cfg(not(unix))]
    Ok((path.to_path_buf(), OpenFlags::default()))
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
        ensure_trusted_dir(dir).map_err(io_error)?;
        check_cache_files(path).map_err(io_error)?;
        match Self::try_open(path, options) {
            Ok(store) => Ok(store),
            Err(OpenFailure::Other(error)) => Err(error),
            Err(OpenFailure::Corrupt | OpenFailure::Outdated) => recover(path, options, clock),
        }
    }

    fn try_open(path: &Path, options: &CacheOptions) -> Result<Self, OpenFailure> {
        if std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
            Self::identify(path, options)?;
        }
        let (real, flags) = sqlite_target(path).map_err(|e| OpenFailure::Other(io_error(e)))?;
        let conn = Connection::open_with_flags(&real, flags)?;
        conn.busy_timeout(options.busy_timeout)?;
        // 새 파일일 때만 바로 적용된다. 정리한 뒤 `incremental_vacuum`으로 파일을 줄이려면 표를 만들기 전에 정해야 한다.
        conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
        // 우리 표시는 새 파일의 첫 쓰기로 둔다. 표시 없는 머리말이 디스크에 남는 때를 줄여, 동시에 연 다른
        // 프로세스가 이 파일을 남의 것으로 보는 경우를 줄인다. 이미 있는 파일은 `identify`가 표시를 확인했다.
        let application_id: i32 = conn.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if application_id != CACHE_APPLICATION_ID {
            conn.execute_batch(&format!("PRAGMA application_id = {CACHE_APPLICATION_ID}"))?;
        }
        // 이 설정 없이 만든 기존 파일은 바꾸는 데 `VACUUM`(파일 전체를 다시 씀)이 필요하다. 버려도 되는
        // 캐시라 그 대신 지우고 새로 만든다.
        let auto_vacuum: i64 = conn.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?;
        if auto_vacuum != 2 {
            return Err(OpenFailure::Outdated);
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
             CREATE INDEX IF NOT EXISTS entries_stored_at ON entries (stored_at_ms);",
        )?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            cap_bytes: options.cap_bytes,
        })
    }

    /// 이미 있는 파일을 읽기 전용으로 열어 우리 캐시인지 확인한다. 우리 표시(`application_id`)가 있는 파일만
    /// 우리 것으로 본다. 그 밖의 파일(SQLite가 아니거나, 표시가 없거나 다른 데이터베이스)은 옮기지도 지우지도
    /// 않고 이번 실행은 캐시 없이 간다. 표시를 확인한 뒤의 손상은 이어지는 점검에서 `Corrupt`로 복구한다.
    /// 우리 파일이 상한을 크게 넘었으면 점검(`quick_check`, 파일 크기에 비례)하지 않고 새로 만든다. 열기
    /// 시간이 상한 크기에 묶인다.
    fn identify(path: &Path, options: &CacheOptions) -> Result<(), OpenFailure> {
        if !has_our_mark(path) {
            return Err(OpenFailure::Other(CacheError(format!(
                "우리 캐시 파일이 아니어서 건드리지 않는다: {}",
                path.display()
            ))));
        }
        let on_disk = [path.to_path_buf(), sidecar(path, "-wal")]
            .iter()
            .map(|p| std::fs::metadata(p).map_or(0, |m| m.len()))
            .sum::<u64>();
        if on_disk > options.cap_bytes / 100 * REPLACE_ABOVE_PERCENT {
            return Err(OpenFailure::Outdated);
        }
        Ok(())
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

/// 손상됐거나 바꿔야 하는 캐시를 다시 만든다. 캐시 폴더의 `cache.lock`을 배타 잠금으로 잡고, 잠금 안에서
/// 다시 확인한 뒤에만 손댄다. 다른 프로세스가 먼저 다시 만들었다면 그 새 파일을 그대로 쓴다.
/// 손상된 파일은 조사할 수 있게 옆으로 옮기고, 오래된 형식이나 너무 큰 파일은 지운다.
pub fn recover(
    path: &Path,
    options: &CacheOptions,
    clock: &dyn Clock,
) -> Result<CacheStore, CacheError> {
    check_trusted_dir(dir_of(path)).map_err(io_error)?;
    check_cache_files(path).map_err(io_error)?;
    let lock = open_plain(&dir_of(path).join(LOCK_FILE_NAME), false).map_err(io_error)?;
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
        Err(failure) => {
            let cleared = match failure {
                OpenFailure::Corrupt => move_aside(path, clock.now_ms()),
                _ => remove_database(path),
            };
            cleared.and_then(|()| {
                CacheStore::try_open(path, options).map_err(|failure| match failure {
                    OpenFailure::Other(error) => error,
                    _ => CacheError("새로 만든 캐시도 쓸 수 없다".to_string()),
                })
            })
        }
    };
    let _ = lock.unlock();
    result
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 캐시 파일과 WAL·SHM·롤백 저널을 지운다(없으면 그만). 복구 잠금 안에서만 부른다.
fn remove_database(path: &Path) -> Result<(), CacheError> {
    for file in
        std::iter::once(path.to_path_buf()).chain(SIDECARS.map(|suffix| sidecar(path, suffix)))
    {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(e)),
        }
    }
    Ok(())
}

/// 손상된 파일을 `<이름>.corrupt-<unix_ms>`로 옮기고 WAL·SHM·롤백 저널은 지운다. 같은 이름이 이미 있으면
/// 덮어쓰지 않고 `-1`, `-2`…를 붙인다. 원본은 조사할 수 있게 남긴다. 복구 잠금 안에서만 부른다.
/// 옮기기는 `move_no_replace`로 해서, 있는지 확인과 옮기기 사이에 다른 프로세스가 같은 이름을 만들어도 덮어쓰지 않는다.
fn move_aside(path: &Path, now_ms: i64) -> Result<(), CacheError> {
    let base = sidecar(path, &format!(".corrupt-{now_ms}"));
    for n in 0..1000 {
        let candidate = if n == 0 {
            base.clone()
        } else {
            sidecar(&base, &format!("-{n}"))
        };
        match move_no_replace(path, &candidate) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // 다른 프로세스가 이미 옮겼다.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(io_error(e)),
        }
    }
    if path.exists() {
        return Err(CacheError("옮길 이름이 모두 쓰이고 있다".to_string()));
    }
    remove_sidecars(path);
    Ok(())
}

/// `to`가 이미 있으면 덮어쓰지 않고 `AlreadyExists`로 실패하는 이름 바꾸기. macOS는 `renamex_np(RENAME_EXCL)`,
/// 리눅스는 `renameat2(RENAME_NOREPLACE)`로 한 번에 옮긴다. 그 밖의 플랫폼이나 이를 지원하지 않는 파일시스템에서는
/// 하드 링크로 새 이름을 만든 뒤 원래 이름을 지운다. 그 사이에 비정상 종료하면 두 이름이 남고, 원본은 하드 링크라
/// 다음 실행에서 쓰지 않는다(손으로 지워야 한다). 하드 링크도 만들 수 없으면 옮기지 않고 실패한다(원본 보존).
fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match rename_no_replace(from, to) {
        Err(e) if is_unsupported(&e) => {}
        other => return other,
    }
    std::fs::hard_link(from, to)?;
    match std::fs::remove_file(from) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn is_unsupported(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    let os_says_unsupported = matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOTSUP | libc::ENOSYS)
    );
    #[cfg(not(unix))]
    let os_says_unsupported = false;
    error.kind() == std::io::ErrorKind::Unsupported || os_says_unsupported
}

#[cfg(target_os = "macos")]
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: 두 문자열은 NUL로 끝나고 호출 동안 살아 있다.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: 두 문자열은 NUL로 끝나고 호출 동안 살아 있다. AT_FDCWD 기준 경로다.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
fn rename_no_replace(_from: &Path, _to: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn remove_sidecars(path: &Path) {
    for suffix in SIDECARS {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
}

/// 이미 있는 파일 머리말에 우리 표시가 있는지 본다. SQLite로 열지 않고 첫 72바이트만 읽는다(SQLite는 읽기 전용으로
/// 열어도 남의 `-shm`을 다시 쓸 수 있다). 머리말 0~15바이트는 `SQLite format 3\0`, 68~71바이트는
/// `application_id`(빅 엔디언)다. 표시는 새 파일의 첫 쓰기(WAL 모드로 바꾸기 전)로 본 파일에 쓰므로 머리말에 있다.
/// 호출 전에 일반 파일인지 확인한다(`check_cache_files`).
fn has_our_mark(path: &Path) -> bool {
    let mut header = [0_u8; 72];
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    no_follow(&mut options);
    options
        .open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && header.starts_with(b"SQLite format 3\0")
        && header[68..72] == CACHE_APPLICATION_ID.to_be_bytes()
}

/// 캐시 파일과 WAL·SHM을 지운다. 캐시 파일이 있어서 지웠으면 `true`.
/// 우리 캐시 파일(표시가 있거나 빈 파일)일 때만 지운다. 우리 것이 아니면 아무것도 지우지 않고
/// `InvalidData` 오류를 돌려준다. 캐시 파일이 없으면 같은 이름의 WAL·SHM도 남의 것일 수 있어 지우지 않는다.
/// 폴더나 파일이 심볼릭 링크·특수 파일·하드 링크이면 아무것도 지우지 않고 오류를 돌려준다.
pub fn clear(path: &Path) -> std::io::Result<bool> {
    check_cache_files(path)?;
    // 폴더가 없으면 지울 것도 없다. 있으면 다른 사용자가 바꿀 수 있는 곳인지 먼저 본다.
    if !dir_of(path).exists() {
        return Ok(false);
    }
    check_trusted_dir(dir_of(path))?;
    let len = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if len > 0 && !has_our_mark(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "taxsift-ingest 캐시 파일이 아니어서 지우지 않는다",
        ));
    }
    std::fs::remove_file(path)?;
    for suffix in SIDECARS {
        match std::fs::remove_file(sidecar(path, suffix)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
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

const STORED_MEDIA_TYPES: [&str; 4] = ["application/json", "text/json", "text/plain", "text/html"];
const MAX_CONTENT_TYPE_LEN: usize = 100;

/// 저장해도 되는 `Content-Type`만 남긴다: 알려진 미디어 타입과 `charset` 매개변수만, 100자 이하.
/// 그 밖의 값은 저장하지 않는다(`None`). 원천이 보낸 임의 문자열이 캐시에 쌓이지 않게 한다.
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

    /// 원천별 간격 파일 경로. 캐시 위치가 없거나, 캐시 폴더를 만들 수 없거나, 다른 사용자가 바꿀 수 있는
    /// 곳(심볼릭 링크 폴더 포함, `ensure_trusted_dir`)이면 `None`.
    /// 법령처럼 캐시하지 않는 원천도 간격은 이 파일로 지키므로 캐시 파일을 열지 않고 폴더만 만든다.
    pub fn throttle_path(&self, source: Source) -> Option<PathBuf> {
        let dir = dir_of(self.path.as_deref()?);
        ensure_trusted_dir(dir).ok()?;
        Some(dir.join(format!("throttle-{}.lock", source.as_str())))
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
        // 여는 데(점검, 잠금 대기) 시간이 걸릴 수 있다. 만료는 연 뒤의 지금으로 판정한다.
        match store.get(key, self.clock.now_ms()) {
            Ok(Some(entry)) => {
                self.diagnostics.record_hit(entry.stored_at_ms);
                Lookup::Hit(entry)
            }
            Ok(None) => miss(NetworkRead::Miss),
            Err(_) => miss(NetworkRead::Unavailable),
        }
    }

    /// 판정을 통과한 응답을 `fetched_at_ms`(원천에 요청한 시각)부터 `ttl_ms` 동안 저장한다.
    /// `Content-Type`은 알려진 것만 남긴다. 쓰기에 실패해도 명령은 계속하고 진단에만 남긴다.
    fn store(
        &self,
        fetched_at_ms: i64,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        ttl_ms: i64,
    ) {
        let Some(store) = self.handle.store() else {
            return;
        };
        let content_type = content_type.and_then(storable_content_type);
        if store
            .put(key, body, content_type, fetched_at_ms, ttl_ms)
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
            );
        }
    }
}

impl ClientCache {
    /// 방금 받은 응답을 바로 저장하지 않고 미뤄 둔다. 저장 시각(TTL 시작)과 `retrieved_at`에는 성공한
    /// 시도를 실제로 내보낸 시각을 쓴다(간격·재시도 대기 뒤). 그 시각을 모르면 지금이다.
    pub fn defer(self: &Rc<Self>, key: &str, response: &Response, ttl_ms: i64) -> Pending {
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
        }))
    }
}

// ---------- 원천 간격 ----------

/// 요청 시작 시각을 원천별로 띄운다. 같은 캐시 폴더를 쓰는 프로세스는 원천별 간격 파일을 배타 잠금으로 잡고,
/// 잡은 채로 다음 허용 시각을 읽고, 기다리고, 보내기 직전에 "실제 시작 + 간격"을 적은 뒤 놓는다.
/// 그래서 늦게 깨어난 프로세스가 있어도 다음 요청은 실제 시작 시각부터 간격을 둔다.
/// 간격 파일을 쓸 수 없으면 이 프로세스 안에서만 지키고 진단에 `unavailable`을 남긴다.
pub struct ThrottleTransport<T> {
    inner: T,
    source: Source,
    interval_ms: i64,
    handle: Rc<StoreHandle>,
    clock: Rc<dyn Clock>,
    sleeper: Rc<dyn Sleeper>,
    diagnostics: Rc<Diagnostics>,
    budget: Rc<RunBudget>,
    /// 이 프로세스가 마지막으로 보낸 요청의 시작 + 간격.
    local_next_ms: Cell<i64>,
}

/// 간격 파일 잠금을 다시 시도하기 전에 기다리는 시간.
const THROTTLE_LOCK_POLL: Duration = Duration::from_millis(50);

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
        // 간격 파일을 쓸 수 없으면(캐시 위치 없음, 신뢰할 수 없는 폴더) 간격은 이 프로세스 안에서만 지킨다.
        let shared_path = match self.handle.throttle_path(self.source) {
            Some(path) => Some(path),
            None => {
                self.diagnostics.mark_unavailable();
                None
            }
        };
        let lock = match shared_path {
            Some(path) => match self.lock_before(&path) {
                Ok(Some(file)) => Some(file),
                // 실행 마감까지 다른 프로세스가 잠금을 놓지 않았다.
                Ok(None) => return Err(TransportError::BudgetExceeded),
                Err(_) => {
                    self.diagnostics.mark_unavailable();
                    None
                }
            },
            None => None,
        };
        // 실행 시간 예산(단조 시계)의 남은 시간을 잠금을 잡은 뒤의 벽시계 시각에 더해 마감으로 쓴다.
        let now = self.clock.now_ms();
        let remaining = i64::try_from(self.budget.remaining_ms()).unwrap_or(i64::MAX);
        let deadline = now.saturating_add(remaining);
        // 어떤 실행도 자기 마감(시작 + 실행 예산) 뒤로 다음 허용 시각을 미루지 않는다. 지금 + 예산 + 간격보다
        // 먼 값은 시계가 뒤로 돌아갔거나 손상된 기록이므로 버리고 지금부터 다시 센다.
        let horizon = now
            .saturating_add(i64::try_from(RUN_WALL_BUDGET_MS).unwrap_or(i64::MAX))
            .saturating_add(self.interval_ms);
        let shared = lock
            .as_ref()
            .and_then(read_next_allowed)
            .filter(|next| *next <= horizon);
        let slot = now
            .max(self.local_next_ms.get())
            .max(shared.unwrap_or(i64::MIN));
        // 슬롯이 실행 마감보다 늦으면 기다리지 않고 예산 초과로 끝낸다(잠금은 여기서 놓인다).
        if slot > deadline {
            return Err(TransportError::BudgetExceeded);
        }
        if let Ok(wait) = u64::try_from(slot - now)
            && wait > 0
        {
            self.sleeper.sleep(Duration::from_millis(wait));
        }
        // 기다리는 사이 마감이 지났을 수 있다. 보내기 직전에 한 번 더 확인한다.
        if self.budget.expired() {
            return Err(TransportError::BudgetExceeded);
        }
        let started = self.clock.now_ms();
        // 남은 실행 시간이 전송 기본 제한 시간보다 짧으면 그만큼만 기다리게 한다.
        let remaining = Duration::from_millis(self.budget.remaining_ms().max(1));
        let mut timed = request.clone();
        if remaining < DEFAULT_TIMEOUT {
            timed.timeout = Some(timed.timeout.map_or(remaining, |t| t.min(remaining)));
        }
        // 보내기 전에 "시작 + 이 요청의 제한 시간 + 간격"을 적어 둔다. 전송 중에 이 프로세스가 죽으면 잠금이 풀리고
        // 끝난 시각은 남지 않으므로, 다음 프로세스는 이 요청이 끝날 수 있는 가장 늦은 때부터 센다. 이 기록 뒤
        // 실제 전송까지 그보다 오래 멈췄다가 죽는 경우는 받아들인 위험이다(cli-spec 12절 한계, #40).
        let send_timeout =
            i64::try_from(timed.timeout.unwrap_or(DEFAULT_TIMEOUT).as_millis()).unwrap_or(i64::MAX);
        self.set_next_allowed(
            lock.as_ref(),
            started
                .saturating_add(send_timeout)
                .saturating_add(self.interval_ms),
        );
        self.diagnostics.record_sent(started);
        // 응답이 올 때까지 잠금을 쥔다. 시각을 읽은 뒤 실제 전송까지 멈춘 프로세스가 있어도 다른 프로세스는 그 전송이
        // 끝나기 전에 보내지 못하고, 다음 허용 시각을 끝난 시각부터 세므로 실제 시작 사이가 간격보다 짧아지지 않는다.
        let result = self.inner.send(&timed);
        self.set_next_allowed(
            lock.as_ref(),
            self.clock.now_ms().saturating_add(self.interval_ms),
        );
        drop(lock);
        result
    }
}

impl<T> ThrottleTransport<T> {
    /// 간격 파일을 열어 배타 잠금을 잡는다. 다른 프로세스가 잡고 있으면 실행 시간 예산(단조 시계)이 끝날 때까지만
    /// 기다리고, 그때까지 못 잡으면 `Ok(None)`. 파일이 심볼릭 링크·특수 파일·하드 링크이거나 열 수 없으면 오류
    /// (이 프로세스 안의 간격으로 대신한다).
    fn lock_before(&self, path: &Path) -> std::io::Result<Option<File>> {
        let file = open_plain(path, true)?;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(std::fs::TryLockError::WouldBlock) if !self.budget.expired() => {
                    let left = Duration::from_millis(self.budget.remaining_ms().max(1));
                    self.sleeper.sleep(THROTTLE_LOCK_POLL.min(left));
                }
                Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    /// 이 프로세스와 (잠금을 잡았으면) 간격 파일에 다음 허용 시각을 적는다.
    fn set_next_allowed(&self, lock: Option<&File>, next_ms: i64) {
        self.local_next_ms.set(next_ms);
        if let Some(file) = lock
            && write_next_allowed(file, next_ms).is_err()
        {
            self.diagnostics.mark_unavailable();
        }
    }
}

/// 간격 파일에 적힌 다음 허용 시각(UNIX 밀리초). 비었거나 숫자가 아니면 `None`.
fn read_next_allowed(mut file: &File) -> Option<i64> {
    let mut text = String::new();
    file.seek(SeekFrom::Start(0)).ok()?;
    file.take(32).read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

fn write_next_allowed(mut file: &File, next_ms: i64) -> std::io::Result<()> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(next_ms.to_string().as_bytes())
}
