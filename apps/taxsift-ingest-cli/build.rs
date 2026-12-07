//! 빌드한 소스 커밋과 빌드 입력의 변경 여부를 실행 파일에 넣는다(`capabilities`의 `build`, #101).
//!
//! `cargo install --git … --rev`의 checkout에도 `.git`이 있어서 작업 트리와 같은 방법으로 커밋을 얻는다.
//! cargo가 그 checkout에 만드는 `.cargo-ok`처럼 추적하지 않는 파일은 변경으로 세지 않는다.
//! git이 없거나, 저장소가 아니거나, git이 찾은 저장소가 이 소스 트리가 아니면(다른 저장소 안에 소스를
//! 풀어 빌드한 경우 등) 값을 지어내지 않고 비워 둔다(출력은 `null`).

use std::fs;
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
    let git = Git::new(PathBuf::from(manifest_dir).join("../.."));
    for input in BUILD_INPUTS {
        println!("cargo:rerun-if-changed={}", git.root.join(input).display());
    }
    let (commit, dirty) = match head(&git) {
        Some(commit) => (commit, dirty(&git)),
        None => {
            // 나중에 저장소가 생기거나 git을 찾을 수 있게 되면 다시 돌게 한다.
            // `.git`이 없으면 cargo가 매번 다시 돌린다. PATH는 커밋을 모를 때만 보므로 평소 빌드에는 영향이 없다.
            println!("cargo:rerun-if-changed={}", git.root.join(".git").display());
            println!("cargo:rerun-if-env-changed=PATH");
            (String::new(), None)
        }
    };
    println!("cargo:rustc-env=TAXSIFT_INGEST_BUILD_COMMIT={commit}");
    let dirty = dirty.map_or("", |d| if d { "true" } else { "false" });
    println!("cargo:rustc-env=TAXSIFT_INGEST_BUILD_DIRTY={dirty}");
}

/// 소스 트리 `root`에서 git을 실행한다.
struct Git {
    root: PathBuf,
    /// 저장소 위치를 바꾸는 환경 변수(`GIT_DIR`, `GIT_WORK_TREE` 등). 빌드를 부른 환경에 있어도 지운다.
    local_env_vars: Vec<String>,
}

impl Git {
    fn new(root: PathBuf) -> Self {
        // 저장소 밖에서도 동작하는 명령이라 `-C`와 환경을 바꾸지 않고 부른다.
        let local_env_vars = Command::new("git")
            .args(["rev-parse", "--local-env-vars"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|out| out.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        Git {
            root,
            local_env_vars,
        }
    }

    /// 실패하면 `None`.
    /// `--no-optional-locks`: `status`가 index를 고쳐 써서 다음 빌드에 이 스크립트가 다시 도는 것을 막는다.
    fn run(&self, args: &[&str]) -> Option<String> {
        let mut command = Command::new("git");
        for name in &self.local_env_vars {
            command.env_remove(name);
        }
        let output = command
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }
}

/// HEAD 커밋. 커밋이 바뀌면(HEAD·현재 ref·packed-refs) 다시 돌게 한다.
/// 커밋하지 않은 빌드 입력의 변경은 `BUILD_INPUTS`, 스테이징은 index로 다시 돈다.
fn head(git: &Git) -> Option<String> {
    let out = git.run(&[
        "rev-parse",
        "--show-toplevel",
        "HEAD",
        "--git-path",
        "HEAD",
        "--git-path",
        "index",
        "--git-path",
        "packed-refs",
    ])?;
    let mut lines = out.lines();
    let toplevel = fs::canonicalize(lines.next()?).ok()?;
    if toplevel != fs::canonicalize(&git.root).ok()? {
        return None;
    }
    let commit = lines.next()?.to_owned();
    let mut watched: Vec<PathBuf> = lines.map(|path| git.root.join(path)).collect();
    if let Some(reference) = git.run(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git.run(&["rev-parse", "--git-path", reference.trim()])
    {
        // ref가 packed-refs에만 있으면 파일이 없다. 그 ref 파일이 새로 생길 폴더를 본다.
        let path = git.root.join(path.trim());
        watched.extend(path.ancestors().find(|p| p.exists()).map(Path::to_path_buf));
    }
    for path in watched {
        // 없는 경로를 주면 cargo가 매번 다시 돌리므로 있는 것만 준다.
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    Some(commit)
}

/// 빌드 입력 중 추적하는 파일에 커밋하지 않은 변경(스테이징 포함)이 있는지. git이 실패하면 `None`.
fn dirty(git: &Git) -> Option<bool> {
    let mut args = vec!["status", "--porcelain", "--untracked-files=no", "--"];
    args.extend(BUILD_INPUTS);
    git.run(&args).map(|status| !status.is_empty())
}
