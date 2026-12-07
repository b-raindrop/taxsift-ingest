//! 빌드한 소스 커밋과 빌드 입력의 변경 여부를 실행 파일에 넣는다(`capabilities`의 `build`, #101).
//!
//! `cargo install --git … --rev`의 checkout에도 `.git`이 있어서 작업 트리와 같은 방법으로 커밋을 얻는다.
//! cargo가 그 checkout에 만드는 `.cargo-ok`처럼 추적하지 않는 파일은 변경으로 세지 않는다.
//! git이 없거나 저장소가 아니면 값을 지어내지 않고 비워 둔다(출력은 `null`).

use std::path::{Path, PathBuf};
use std::process::Command;

/// 빌드에 들어가는 파일(저장소 루트 기준). dirty 판정 범위이자 이 스크립트를 다시 돌리는 조건이다.
const BUILD_INPUTS: [&str; 5] = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "crates",
    "apps",
];

fn main() {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo가 정한다");
    let root = PathBuf::from(manifest_dir).join("../..");
    for input in BUILD_INPUTS {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
    }
    let (commit, dirty) = match head(&root) {
        Some(commit) => (commit, dirty(&root)),
        None => (String::new(), None),
    };
    println!("cargo:rustc-env=TAXSIFT_INGEST_BUILD_COMMIT={commit}");
    let dirty = dirty.map_or("", |d| if d { "true" } else { "false" });
    println!("cargo:rustc-env=TAXSIFT_INGEST_BUILD_DIRTY={dirty}");
}

/// `root`에서 git을 실행한다. 실패하면 `None`.
/// `--no-optional-locks`: `status`가 index를 고쳐 써서 다음 빌드에 이 스크립트가 다시 도는 것을 막는다.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// HEAD 커밋. 커밋이 바뀌면(HEAD·현재 ref·packed-refs) 다시 돌게 한다.
/// 커밋하지 않은 빌드 입력의 변경은 `BUILD_INPUTS`, 스테이징은 index로 다시 돈다.
fn head(root: &Path) -> Option<String> {
    let out = git(
        root,
        &[
            "rev-parse",
            "HEAD",
            "--git-path",
            "HEAD",
            "--git-path",
            "index",
            "--git-path",
            "packed-refs",
        ],
    )?;
    let mut lines = out.lines();
    let commit = lines.next()?.to_owned();
    let mut watched: Vec<String> = lines.map(str::to_owned).collect();
    if let Some(reference) = git(root, &["symbolic-ref", "-q", "HEAD"]) {
        watched.extend(git(root, &["rev-parse", "--git-path", reference.trim()]));
    }
    for path in watched {
        let path = root.join(path.trim());
        // 없는 경로를 주면 cargo가 매번 다시 돌리므로 있는 것만 준다.
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    Some(commit)
}

/// 빌드 입력 중 추적하는 파일에 커밋하지 않은 변경(스테이징 포함)이 있는지. git이 실패하면 `None`.
fn dirty(root: &Path) -> Option<bool> {
    let mut args = vec!["status", "--porcelain", "--untracked-files=no", "--"];
    args.extend(BUILD_INPUTS);
    git(root, &args).map(|status| !status.is_empty())
}
