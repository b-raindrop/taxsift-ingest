//! 캐시 폴더와 상위 경로의 신뢰 검사(#37). 다른 로컬 사용자가 이름을 바꿔치기할 수 있는 곳의 캐시는 쓰지 않는다.
//! 소유자·권한 검사는 Unix에서만 한다.
#![cfg(unix)]

mod support;

use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use support::FakeClock;
use taxsift_ingest_core::cache::{
    CACHE_FILE_NAME, CacheOptions, CacheStore, StoreHandle, clear, recover,
};
use taxsift_ingest_core::diagnostics::Diagnostics;
use taxsift_ingest_core::model::Source;

const T0: i64 = 1_800_000_000_000;

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// `parent` 아래에 소유자만 쓰는(0700) 폴더를 만든다.
fn private_dir(parent: &Path, name: &str) -> PathBuf {
    let dir = parent.join(name);
    std::fs::create_dir(&dir).unwrap();
    chmod(&dir, 0o700);
    dir
}

fn open(cache_dir: &Path) -> bool {
    CacheStore::open(
        &cache_dir.join(CACHE_FILE_NAME),
        &CacheOptions::default(),
        &FakeClock::at(T0),
    )
    .is_ok()
}

fn handle(cache_dir: &Path) -> StoreHandle {
    StoreHandle::new(
        Some(cache_dir.join(CACHE_FILE_NAME)),
        CacheOptions::default(),
        Rc::new(FakeClock::at(T0)),
        Rc::new(Diagnostics::new()),
    )
}

#[test]
fn a_cache_directory_writable_by_others_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "c");
    chmod(&cache, 0o777);

    assert!(!open(&cache));
    assert!(!cache.join(CACHE_FILE_NAME).exists());
    assert!(handle(&cache).throttle_path(Source::Nts).is_none());
}

#[test]
fn a_cache_directory_inside_a_parent_writable_by_others_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let shared = private_dir(tmp.path(), "shared");
    chmod(&shared, 0o777);
    let cache = private_dir(&shared, "c");

    // 다른 사용자가 `shared` 안의 `c`를 지우고 자기 폴더나 링크로 바꿀 수 있다.
    assert!(!open(&cache));
    assert!(handle(&cache).throttle_path(Source::Nts).is_none());
}

#[test]
fn a_parent_writable_by_others_with_the_sticky_bit_is_allowed() {
    let tmp = tempfile::tempdir().unwrap();
    // /tmp처럼 누구나 쓰지만 남의 항목은 지우거나 바꿀 수 없는 폴더.
    let shared = private_dir(tmp.path(), "shared");
    chmod(&shared, 0o1777);
    let cache = private_dir(&shared, "c");

    assert!(open(&cache));
}

#[test]
fn a_symlink_in_a_trusted_ancestor_is_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let real = private_dir(tmp.path(), "real");
    symlink(&real, tmp.path().join("link")).unwrap();

    // macOS의 /var → /private/var처럼 다른 사용자가 바꿀 수 없는 링크는 정상 경로다.
    assert!(open(&tmp.path().join("link").join("c")));
    assert!(real.join("c").join(CACHE_FILE_NAME).exists());
}

#[test]
fn a_symlink_inside_a_directory_writable_by_others_is_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let real = private_dir(tmp.path(), "real");
    let shared = private_dir(tmp.path(), "shared");
    symlink(&real, shared.join("link")).unwrap();
    chmod(&shared, 0o777);

    // 링크가 든 폴더를 다른 사용자가 쓸 수 있으면 링크를 바꿔 다른 곳을 가리키게 할 수 있다.
    assert!(!open(&shared.join("link").join("c")));
    assert!(!real.join("c").exists());
}

#[test]
fn a_symlink_pointing_into_a_directory_writable_by_others_is_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let shared = private_dir(tmp.path(), "shared");
    let real = private_dir(&shared, "real");
    chmod(&shared, 0o777);
    // 링크 자체는 안전한 곳에 있지만 가리키는 곳의 상위 폴더를 다른 사용자가 바꿀 수 있다.
    symlink(&real, tmp.path().join("link")).unwrap();

    assert!(!open(&tmp.path().join("link").join("c")));
    assert!(!real.join("c").exists());
}

#[test]
fn a_symlink_chain_passing_through_a_directory_writable_by_others_is_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let real = private_dir(tmp.path(), "real");
    let shared = private_dir(tmp.path(), "shared");
    // link1(안전한 곳) → shared/link2(다른 사용자가 바꿀 수 있는 곳) → real(안전한 곳).
    symlink(&real, shared.join("link2")).unwrap();
    chmod(&shared, 0o777);
    symlink(shared.join("link2"), tmp.path().join("link1")).unwrap();

    // 처음 경로와 최종 경로는 모두 안전하지만, 중간의 link2는 다른 사용자가 바꿀 수 있다.
    assert!(!open(&tmp.path().join("link1").join("c")));
    assert!(!real.join("c").exists());
}

#[test]
fn my_own_symlink_in_a_sticky_directory_is_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let real = private_dir(tmp.path(), "real");
    let sticky = private_dir(tmp.path(), "sticky");
    symlink(&real, sticky.join("link")).unwrap();
    chmod(&sticky, 0o1777);

    // sticky 폴더 안의 링크는 소유자만 바꿀 수 있다. 내 링크면 다른 사용자가 바꿀 수 없다.
    assert!(open(&sticky.join("link").join("c")));
}

#[test]
fn recover_refuses_a_cache_in_a_directory_writable_by_others() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "c");
    assert!(open(&cache));
    chmod(&cache, 0o777);

    assert!(
        recover(
            &cache.join(CACHE_FILE_NAME),
            &CacheOptions::default(),
            &FakeClock::at(T0),
        )
        .is_err()
    );
    assert!(!cache.join("cache.lock").exists());
}

#[test]
fn clear_refuses_a_cache_in_a_directory_writable_by_others() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "c");
    assert!(open(&cache));
    chmod(&cache, 0o777);

    assert!(clear(&cache.join(CACHE_FILE_NAME)).is_err());

    assert!(cache.join(CACHE_FILE_NAME).exists());
}

#[test]
fn a_new_cache_directory_is_created_private() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("a").join("b");

    assert!(open(&cache));

    let mode = std::fs::metadata(&cache).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "{mode:o}");
}

#[test]
fn a_cache_path_ending_in_dot_dot_is_judged_by_the_directory_it_lands_in() {
    let tmp = tempfile::tempdir().unwrap();
    let sticky = private_dir(tmp.path(), "sticky");
    let mine = private_dir(&sticky, "mine");
    chmod(&sticky, 0o1777);
    // `sticky/mine/..`은 결국 다른 사용자가 이름을 만들 수 있는 `sticky`다.
    let cache = mine.join("..");

    assert!(!open(&cache));
    assert!(handle(&cache).throttle_path(Source::Nts).is_none());
    assert!(!sticky.join(CACHE_FILE_NAME).exists());
}

#[test]
fn the_root_directory_is_not_a_cache_directory() {
    // root로 실행하면 `/`는 현재 사용자 소유의 0755 폴더라 기준에 맞는다. 현재 사용자는 새로 만든 폴더의 소유자다.
    let tmp = tempfile::tempdir().unwrap();
    if std::fs::metadata(tmp.path()).unwrap().uid() == 0 {
        return;
    }
    assert!(handle(Path::new("/")).throttle_path(Source::Nts).is_none());
}

/// macOS ACL 항목을 붙인다(`chmod +a`). ACL은 mode 비트와 따로 다른 사용자에게 쓰기를 줄 수 있다.
#[cfg(target_os = "macos")]
fn add_acl(path: &Path, entry: &str) {
    let status = std::process::Command::new("/bin/chmod")
        .arg("+a")
        .arg(entry)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(target_os = "macos")]
#[test]
fn a_cache_directory_whose_acl_lets_others_add_files_is_not_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "cache");
    add_acl(&cache, "group:everyone allow add_file");

    assert!(!open(&cache));
    assert!(handle(&cache).throttle_path(Source::Nts).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn a_parent_whose_acl_lets_others_delete_entries_is_not_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = private_dir(tmp.path(), "parent");
    add_acl(&parent, "group:everyone allow delete_child");

    assert!(!open(&parent.join("cache")));
}

#[cfg(target_os = "macos")]
#[test]
fn a_deny_only_acl_like_the_home_folder_is_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = private_dir(tmp.path(), "parent");
    add_acl(&parent, "group:everyone deny delete");

    assert!(open(&parent.join("cache")));
}

#[test]
fn an_existing_cache_file_writable_by_others_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "cache");
    assert!(open(&cache));
    chmod(&cache.join(CACHE_FILE_NAME), 0o666);

    assert!(!open(&cache));
}

#[test]
fn a_rollback_journal_writable_by_others_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "cache");
    assert!(open(&cache));
    let journal = cache.join(format!("{CACHE_FILE_NAME}-journal"));
    std::fs::write(&journal, b"").unwrap();
    chmod(&journal, 0o666);

    assert!(!open(&cache));
}

#[test]
fn a_rollback_journal_that_is_a_fifo_is_not_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "cache");
    assert!(open(&cache));
    let journal = cache.join(format!("{CACHE_FILE_NAME}-journal"));
    let status = std::process::Command::new("mkfifo")
        .arg(&journal)
        .status()
        .unwrap();
    assert!(status.success());

    assert!(!open(&cache));
}

#[cfg(target_os = "macos")]
#[test]
fn an_existing_cache_file_whose_acl_lets_others_write_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = private_dir(tmp.path(), "cache");
    assert!(open(&cache));
    add_acl(&cache.join(CACHE_FILE_NAME), "group:everyone allow write");

    assert!(!open(&cache));
}

#[cfg(target_os = "macos")]
#[test]
fn a_symlink_whose_acl_lets_others_delete_it_is_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let real = private_dir(tmp.path(), "real");
    let link = tmp.path().join("link");
    symlink(&real, &link).unwrap();
    let status = std::process::Command::new("/bin/chmod")
        .args(["-h", "+a", "group:everyone allow delete"])
        .arg(&link)
        .status()
        .unwrap();
    assert!(status.success());

    assert!(!open(&link.join("cache")));
}
