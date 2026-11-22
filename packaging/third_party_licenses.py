"""배포 파일에 넣을 의존성 라이선스 고지를 만든다(#14).

`cargo metadata`로 실행 파일 `taxsift-ingest`에 실제로 들어가는 의존성(대상 플랫폼의 일반 의존성)만 고르고,
crate마다 이름·버전·라이선스 표기·저장소, crate 폴더의 라이선스 파일 전문, 소스 파일 머리에 있는 저작권 표시를
적는다. 빌드 스크립트·개발용 의존성은 실행 파일에 들어가지 않으므로 넣지 않는다.

소스 파일의 저작권 표시도 모으는 이유: ring·aws-lc처럼 C 코드를 함께 빌드하는 crate는 파일마다 다른 저작권자
(예: ring의 crypto/fipsmodule/aes/aes_nohw.c, "Copyright (c) 2019, Google Inc.")와 "모든 사본에 이 표시를
넣으라"는 조건을 파일 머리에 둔다. 라이선스 파일만 모으면 그 표시가 빠진다.

사용: python3 packaging/third_party_licenses.py <target-triple> <출력 파일>
"""

import json
import os
import re
import subprocess
import sys

ROOT_PACKAGE = "taxsift-ingest-cli"
LICENSE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")
SOURCE_SUFFIXES = (".rs", ".c", ".h", ".cc", ".cpp", ".inl", ".S", ".s", ".asm", ".pl", ".go")
# 실행 파일에 들어가지 않는 폴더.
SKIPPED_DIRS = {"target", "tests", "benches", "examples", "fuzz"}
# 파일 머리의 저작권 표시만 본다.
HEADER_LINES = 80
# 주석 기호를 떼고 "Copyright" 뒤에 (c)·©·ⓒ나 연도가 오는 줄만 저작권 표시로 본다
# ("COPYRIGHT HOLDERS BE LIABLE" 같은 면책 문구는 제외된다).
COPYRIGHT = re.compile(r"^Copyright\s*(\([cC]\)|©|ⓒ|\d)")
COMMENT_PREFIX = re.compile(r"^[\s/*#;!-]*")


def shipped_packages(target):
    raw = subprocess.run(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            target,
        ],
        check=True,
        capture_output=True,
    ).stdout
    meta = json.loads(raw)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == ROOT_PACKAGE)
    seen, stack = set(), [root]
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            # `kind`가 null이면 일반 의존성이다(빌드·개발 의존성은 "build"·"dev").
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    # 작업 공간 crate(source가 없음)는 이 프로젝트 자신이다.
    shipped = [packages[i] for i in seen if packages[i]["source"]]
    return sorted(shipped, key=lambda p: (p["name"], p["version"]))


def license_files(package):
    """crate 폴더 전체에서 라이선스 파일을 찾는다. 루트만 보면 crate 안에 옮겨 둔 다른 코드의 라이선스
    (예: ring의 src/polyfill/once_cell/LICENSE-*)를 놓친다. 이름은 crate 폴더 기준 상대 경로다."""
    folder = os.path.dirname(package["manifest_path"])
    found = []
    for current, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "target")
        for name in files:
            if name.upper().startswith(LICENSE_PREFIXES):
                path = os.path.join(current, name)
                found.append((os.path.relpath(path, folder).replace(os.sep, "/"), path))
    return sorted(found)


def copyright_statements(package):
    """crate 소스 파일 머리의 저작권 표시를 중복 없이 모은다."""
    folder = os.path.dirname(package["manifest_path"])
    found = set()
    for current, dirs, files in os.walk(folder):
        dirs[:] = sorted(
            d for d in dirs if not d.startswith(".") and d not in SKIPPED_DIRS
        )
        for name in files:
            if not name.endswith(SOURCE_SUFFIXES):
                continue
            with open(os.path.join(current, name), encoding="utf-8", errors="replace") as handle:
                for _, line in zip(range(HEADER_LINES), handle):
                    text = COMMENT_PREFIX.sub("", line).strip().rstrip("*/").strip()
                    if COPYRIGHT.match(text):
                        found.add(text)
    return sorted(found)


def main():
    target, output = sys.argv[1], sys.argv[2]
    packages = shipped_packages(target)
    lines = [
        "taxsift-ingest 실행 파일에 들어간 제3자 crate와 라이선스",
        f"대상: {target}. crate 수: {len(packages)}.",
        "각 crate의 라이선스 표기(Cargo.toml의 license)와 crate에 들어 있는 라이선스 파일 전문이다.",
        "",
    ]
    missing = []
    for package in packages:
        files = license_files(package)
        lines.append("=" * 78)
        lines.append(f"{package['name']} {package['version']}")
        lines.append(f"라이선스: {package.get('license') or '(표기 없음)'}")
        if package.get("repository"):
            lines.append(f"저장소: {package['repository']}")
        if not files:
            missing.append(f"{package['name']} {package['version']}")
            lines.append("(crate에 라이선스 파일이 없다)")
        for name, path in files:
            lines.append("-" * 78)
            lines.append(name)
            lines.append("-" * 78)
            with open(path, encoding="utf-8", errors="replace") as handle:
                lines.append(handle.read().rstrip())
        statements = copyright_statements(package)
        if statements:
            lines.append("-" * 78)
            lines.append("소스 파일 머리의 저작권 표시(각 조건 전문은 위 라이선스 파일에 있다)")
            lines.append("-" * 78)
            lines.extend(statements)
        lines.append("")
    with open(output, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(lines) + "\n")
    print(f"{len(packages)} crates -> {output}")
    if missing:
        # 표기만 있고 파일이 없는 crate는 배포 전에 사람이 확인해야 한다.
        print("라이선스 파일이 없는 crate: " + ", ".join(missing), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
