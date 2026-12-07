# AGENTS.md — taxsift-ingest

> 공통 지침: 작업 전에 `../work-hub/AGENTS.md`를 읽는다. Claude Code는 `.claude/settings.json`의 SessionStart hook으로 자동 주입된다.
> 그 파일이 없는 환경이면 이 파일의 지침만 따른다.
> 이 파일에는 이 프로젝트 전용 내용만 쓴다. 공통 지침과 충돌하면 이 파일이 우선한다.
> 단, Git·리뷰·개발·테스트 기준의 core 규칙(G-xx, R-xx, D-01~D-09, T-01~T-09)은 이 파일로 바꿀 수 없다.

## 개요

- 유형: application
- 설명: 국가법령정보의 법령과 국세법령정보시스템의 예규·질의회신·심판례·판례를 검색하고 원문을 조회하는 Rust Core Library와 CLI

## 검증 명령

커밋 전과 PR 전에 실행하고, 결과를 PR 본문에 적는다(G-08, R-02).

순서대로 실행한다. 저장소 루트에서 실행하고, Rust 버전은 `rust-toolchain.toml`(1.100.0)이 고정한다.

1. 포맷: `cargo fmt --all -- --check`
2. 린트: `cargo clippy --workspace --all-targets -- -D warnings`
3. 빌드: `cargo build --workspace`
4. 테스트: `cargo test --workspace`
   - 패키지 하나: `cargo test -p taxsift-ingest-core`
   - 테스트 파일 하나: `cargo test -p taxsift-ingest-core --test config`
   - 테스트 하나: `cargo test -p taxsift-ingest-core --test config <테스트 이름>`
- 문서 변경: 링크와 참조 경로가 실제로 있는지 확인한다. `docs/architecture/output-examples/`나 `schemas/`를 바꾸면 `cargo test -p taxsift-ingest-cli --test output_contract`도 실행한다.
- CI(`build.yml`)는 PR과 push에서 돌지 않는다. 매주 월요일 09:17(Asia/Seoul)에 `main`을 돌리고, 필요할 때 수동으로 돌린다(#82).
  - 작업을 시작할 때와 PR을 병합하기 전에 `main`의 최근 실행을 확인한다: `gh run list --workflow build --branch main --limit 1`. 실패했으면 `../work-hub/docs/standards/git-workflow.md` 6절 "CI 완료 전 연속 병합"의 `main` CI 실패 처리를 따른다(수정 PR이나 되돌리는 PR 말고는 병합하지 않는다).
  - `.github/workflows/`, `packaging/`, `rust-toolchain.toml`을 바꾸는 PR과 릴리스 전에는 `gh workflow run build --ref <브랜치>`로 세 운영체제를 돌리고, 통과한 뒤 병합한다. 결과는 `gh run list --workflow build --branch <브랜치> --limit 1`로 확인한다.

## 구조

- `crates/taxsift-ingest-core`: core library. 원천별 모듈 `nts`(국세법령정보시스템), `law`(국가법령정보)와 공통 모듈 `http`(`Transport` trait, `UreqTransport`, 재시도 `RetryTransport`와 실행 예산 `BudgetTransport`), `cache`(SQLite 캐시 `CacheStore`, 클라이언트 쪽 `ClientCache`, 원천별 간격 파일을 잠그는 `ThrottleTransport`), `session`(실행 한 번의 전송 조립 순서: 재시도 → 예산 → 간격 → 실제 전송), `diagnostics`(출력의 `diagnostics` 기록), `runtime`(`Clock`·`Sleeper`·`Jitter`, 실행 예산용 단조 시계 `MonotonicClock`. 시험이 가짜를 넣어 실제로 자거나 기다리지 않는다), `model`(출력 계약과 같은 이름의 공통 모델), `config`, `Error`. `nts`는 `Transport`와 선택적으로 `ClientCache`를 주입받는다. `law`는 인증키를 쓰는 원천이라 캐시하지 않고 `Transport`와 진단 기록만 받는다. 프로세스 종료와 stdout 출력을 하지 않고, CLI·MCP SDK·외부 AI API에 의존하지 않는다.
  - `law`의 하위 모듈 `law/case.rs`는 법원 판결(`target=prec`, 데이터출처 `대법원`)과 헌재결정례(`target=detc`)를 조회한다(`case search`·`case get`, #60). 같은 `LawClient`와 `law`의 응답 판정·인증키 보호를 쓰고 캐시하지 않는다. CLI는 `cli.rs`의 `case` 명령 그룹이 이 모듈을 부른다.
  - `assembly`(열린국회정보, #74)는 `AssemblyClient`로 `bill search`·`bill get`의 원천 요청과 응답 판정(cli-spec.md 8절 "의안")을 맡는다. 인증키는 `config::resolve_assembly_key`(`AssemblyKey`)로 읽고 `KEY` query로만 보낸다. 인증키를 되돌려 보낸 응답은 거절하고(`law`의 `text_leaks`를 함께 쓴다) 캐시하지 않는다. CLI는 `cli.rs`의 `bill` 명령 그룹이 이 모듈을 부른다.
- `apps/taxsift-ingest-cli`: 실행 파일 `taxsift-ingest`와 lib. CLI → Core 단방향 의존(Core 의존성은 #8에서 추가했다). `lib.rs`의 `run(args, &Context)`가 인자 해석·실행·출력 조립을 하고(`Context`는 원천별 실제 전송, 법령·열린국회정보 인증키 읽기, 시계, 대기, 난수, 캐시 폴더를 주입받는다), `main.rs`는 실제 값으로 `run`을 부르고 출력·종료만 한다. 캐시 폴더는 `main.rs`가 `TAXSIFT_INGEST_CACHE_DIR`이나 플랫폼 기본 위치에서 정한다(호스트가 아니므로 환경 변수로 바꿔도 인증키가 새지 않는다). 테스트용으로 base URL이나 전송을 바꾸는 환경 변수·옵션은 두지 않는다(인증키가 다른 호스트로 새는 통로가 된다). 명령 정의는 `cli.rs`(clap), clap에 없는 오류 코드표·최솟값·최댓값·출처·제약은 `spec.rs` 한 곳에 두고 `capabilities`와 실행 경로가 함께 읽는다.
  - `build.rs`는 빌드할 때 `git`으로 소스 커밋과 빌드 입력(`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/`, `apps/`)의 추적 파일 변경 여부를 정해 `capabilities`의 `build`에 넣는다(#101, 출력 계약 10절). git이 없거나 git이 찾은 저장소의 최상위가 이 소스 트리가 아니면 `null`이다. 빌드 입력을 늘리면 `build.rs`의 `BUILD_INPUTS`도 고친다.
- `docs/`: 조사·명세 문서(`architecture/`, #1~#4)와 사용 가이드(`knowledge/cli-workflow.md`, #13)
- `.github/workflows/build.yml`: 주 1회 `main`과 수동 실행(`workflow_dispatch`)에서 Linux x86_64(ubuntu-22.04), macOS arm64(macos-15), Windows x86_64(windows-2025)로 위 검증 명령(포맷은 Linux만)과 배포용 빌드를 돌린다. 실행 시점은 "검증 명령" 절에 있다. 배포 파일(실행 파일, README, 고지, 의존성 라이선스)과 SHA-256 체크섬을 Actions 아티팩트로 올린다(#14). action은 GitHub의 `actions/*`만 커밋 SHA로 고정해 쓴다.
- `packaging/`: 배포 파일 보조 스크립트. `third_party_licenses.py`는 `cargo metadata`로 실행 파일에 들어가는 crate(대상 플랫폼의 일반 의존성)만 골라 crate 폴더 안의 라이선스 파일 전문과 소스 파일 머리의 저작권 표시를 모은다(배포 파일의 `THIRD_PARTY_LICENSES.txt`. ring·aws-lc처럼 파일마다 저작권자가 다른 C 코드의 표시가 라이선스 파일에 없기 때문이다). `pe_imports.py`는 Windows 실행 파일이 직접 가져오는 DLL 이름을 출력한다(CI의 런타임 DLL 의존 확인).
- 의존성(새로 추가하거나 주 버전을 올리면 PR 본문에 이유를 쓴다, D-05):
  - Core: `serde`(derive), `serde_json`(설정 파일·원천 JSON), `thiserror`(오류 타입), `ureq` 3(HTTP), `rustls`(기능 없이, ureq가 감싼 TLS 오류를 구분하는 데만 씀), `html5ever`(국세 상세 본문 HTML을 텍스트로 바꿈, 출력 계약 5절. 트리를 만들지 않고 토크나이저만 써서 깊은 중첩에서도 입력 길이에 비례해 끝난다), `rusqlite`(기능 `bundled`. 국세 응답 캐시, #10. 프로세스 사이의 요청 간격은 SQLite가 아닌 원천별 간격 파일로 지킨다. 라이선스는 MIT이고 번들 SQLite는 퍼블릭 도메인이다. 시스템 SQLite에 기대지 않고 어느 환경에서나 같은 버전으로 동작하게 `bundled`로 컴파일한다), `libc`(Unix 전용. 캐시 경로 신뢰 검사의 현재 사용자 ID, `O_NOFOLLOW`·`O_NONBLOCK`, 덮어쓰지 않는 이름 바꾸기, #37. rustls 의존성으로 이미 빌드되던 같은 버전이다. 라이선스는 MIT OR Apache-2.0), `windows-sys`(Windows 전용. 기능 `Win32_Foundation`, `Win32_Storage_FileSystem`. 간격·잠금·캐시 파일의 링크 수와 재분석 지점을 연 핸들로 확인한다(`GetFileInformationByHandle`, `FILE_FLAG_OPEN_REPARSE_POINT`), #39. 표준 라이브러리의 Windows 링크 수 API는 불안정이다. tempfile·socket2 등으로 이미 빌드되던 같은 0.61.2다. 라이선스는 MIT OR Apache-2.0). 테스트: `tempfile`, `jsonschema`(모델을 출력 계약 `$defs`로 검증).
  - CLI: `clap`(derive. 명령 정의와 인자 해석, `capabilities`가 같은 정의를 읽는다), `serde_json`(출력 JSON 조립. 테스트에서도 씀). 테스트: `assert_cmd`(실행 파일 실행), `jsonschema`(출력 계약 검증, draft 2020-12), `tempfile`(테스트마다 새 캐시 폴더).
  - `ureq`는 동기식이고 TLS는 rustls(기본 기능)를 써서 OpenSSL 같은 시스템 라이브러리가 필요 없다. 요청을 순서대로 간격을 두고 보내므로 비동기 런타임(tokio)을 쓰지 않는다.

## 프로젝트 규칙

- 이름 규칙(`docs/architecture/cli-spec.md` 2절에서 확정):
  - 실행 파일: `taxsift-ingest` (Windows `taxsift-ingest.exe`)
  - crate: `taxsift-ingest-core`, `taxsift-ingest-cli`
  - 환경 변수 접두사: `TAXSIFT_INGEST_`
- 출처 분리:
  - 법령(법률·시행령·시행규칙, 조문, 시행일)은 국가법령정보 Open API에서 가져온다.
  - 예규·질의회신·사전답변·과세기준자문·심사청구·심판례·판례는 국세법령정보시스템에서 가져온다.
  - 국세청 행정규칙(고시·훈령)은 국세법령정보시스템에서 가져온다(#106). 국가법령정보의 행정규칙 API(`admrul`)는 쓰지 않는다.
  - 법원 판결(국가법령정보의 데이터출처 `대법원` 행, 하급심 포함)과 헌법재판소 결정은 `case` 그룹(#60)으로 국가법령정보 Open API에서만 가져온다. 국세법령정보시스템에 수록된 판례(`precedent --type court`)와 다른 자료 유형이고, 그 유형은 그대로 국세법령정보시스템에서 가져온다.
  - 의안(법률안의 제안이유·주요내용, 처리 경과, 공포 법률, 대안 반영 관계)은 `bill` 그룹(#74)으로 열린국회정보 Open API에서만 가져온다. 국가법령정보의 제개정이유와 의안의 제안이유는 다른 자료 유형이므로 서로 대체하지 않는다.
  - 의안정보시스템(likms.assembly.go.kr)은 robots.txt가 막으므로 화면과 파일을 요청하지 않는다. 응답의 파일 주소는 링크로만 낸다.
  - 한 자료 유형은 한 출처에서만 가져온다. 한쪽 출처가 실패해도 다른 출처로 대체하지 않고 오류로 알린다.
- 참고 프로젝트 코드:
  - 포크하지 않는다.
  - MIT 등 허용 라이선스 프로젝트의 코드는 커밋을 고정해 읽고 참고할 수 있다. 목록은 `THIRD_PARTY_NOTICES.md`에 있다.
  - 로직을 옮기면 그 파일 머리에 출처(저장소·커밋·경로)를 주석으로 적고, `THIRD_PARTY_NOTICES.md`의 "옮긴 코드" 표에 추가한다.
  - 라이선스가 없는 프로젝트의 코드는 보지 않는다.
  - 참고 코드의 동작을 그대로 믿지 않는다. 요청·응답 구조는 직접 검증한 결과와 fixture로 확인한다.
- 국가법령정보 인증키(`LAW_OC`):
  - 읽는 순서: 환경 변수 `TAXSIFT_INGEST_LAW_OC` → 환경 변수 `LAW_OC` → 사용자 설정 파일 `~/.config/taxsift-ingest/config.json`의 `law.oc`. 앞에서 값을 찾으면 뒤는 읽지 않는다.
  - 설정 파일은 사용자 홈에만 두고 저장소에 넣지 않는다. Windows에서는 `%APPDATA%\taxsift-ingest\config.json`이다.
  - 키 값을 저장소, 로그, fixture, 오류 메시지, PR 본문에 남기지 않는다. 요청 URL을 기록할 때는 `OC` 값을 가린다. 법령·`case` 응답은 캐시하지 않는다(키를 쓰는 원천의 응답을 디스크에 남기지 않는다).
- 열린국회정보 인증키:
  - 읽는 순서: 환경 변수 `TAXSIFT_INGEST_ASSEMBLY_KEY` → 사용자 설정 파일 `~/.config/taxsift-ingest/config.json`의 `assembly.key`. 앞에서 값을 찾으면 뒤는 읽지 않는다. Windows 설정 파일 위치는 `LAW_OC`와 같다.
  - 키가 없으면 오류로 알리고 키 없는(sample) 호출로 대신하지 않는다. 키 없는 호출은 쪽당 5행만 주므로 목록이 잘린다.
  - 키 값을 저장소, 로그, fixture, 오류 메시지, PR 본문에 남기지 않는다. 요청 URL을 기록할 때는 `KEY` 값을 가린다. `bill` 응답은 캐시하지 않는다.
- 세 원천 모두 공개 조회 기능만 사용한다. 인증이나 접근 제한을 우회하지 않고 대량 수집을 하지 않는다.
- 라이선스는 PolyForm Noncommercial 1.0.0이다(`LICENSE.md`, 저작권자 결정 2026-11-22, #14). 원문을 고치지 않는다. 저작권 표시는 `LICENSE.md` 첫 줄의 `Required Notice:`에 있고, 배포 파일에 `LICENSE.md`를 넣는다. 새 의존성은 이 라이선스와 함께 배포할 수 있는 허용형 라이선스(MIT, Apache-2.0, BSD, ISC, Zlib 등)만 쓴다. GPL 같은 카피레프트처럼 배포 조건이 이 라이선스와 충돌할 수 있는 라이선스는 쓰기 전에 저작권자에게 확인한다.

## 리뷰 규칙

결과가 중요하고 코드만 봐서는 드러나지 않는 불변 조건만 적는다. 포맷처럼 기계로 검사할 수 있는 것은 검증 명령에 둔다.

- 없음 (출력 계약은 #4에서 정한 뒤 추가)

## Git 예외

값은 `.git-policy`에 있다. 공통 기본값(`../work-hub/git-policy/policy.conf`)과 다른 항목과 이유:

- 없음

## 개발 예외

공통 기준(`../work-hub/docs/standards/development.md`)의 기본 규칙 중 바꾼 항목과 이유:

- 없음

## 테스트 전략

공통 기준은 `../work-hub/docs/standards/testing.md`에 있다. 동작을 바꾸는 작업은 TDD 순환(T-17)으로 진행한다.

- 크기별 실행 명령과 실행 시점: 지금 있는 테스트는 모두 medium이다. 파일(설정 파일, 원천 표본, 출력 계약 스키마)을 읽거나, localhost 모의 HTTP 서버(`core/tests/http.rs`)나 실행 파일 자식 프로세스(`cli/tests/cli_basics.rs`)를 쓴다. 모두 한 머신 안에서 돌고 외부 네트워크를 쓰지 않으며 몇 초 안에 끝나므로 `cargo test --workspace`로 PR마다 실행한다. 실제 원천에 요청하는 large 테스트를 만들면 기본 실행에서 빼고(`#[ignore]`) 실행 명령과 시점을 여기에 적는다.
- 테스트 위치와 이름 규칙: 패키지마다 `tests/`(공개 인터페이스 기준 통합 테스트)에 둔다. 가상 workspace 루트에는 테스트를 두지 않는다. 파일은 대상 모듈·기능 이름(`config.rs`, `http.rs`, `cli_basics.rs`), 함수는 조건과 기대 결과를 쓴 snake_case(`empty_env_var_is_treated_as_unset`)다.
- core 테스트 도구: `core/tests/support/mod.rs`(각 테스트 파일에서 `mod support;`). 가짜 전송 `FakeTransport`, localhost 모의 서버 `MockServer`(요청을 받은 시각·응답을 쓰기 시작한 시각 기록), 원천 표본 읽기 `sample()`, 모델을 출력 계약 `$defs`로 검증하는 `assert_matches_schema_def()`가 있다. 시간이 걸리는 동작(재시도 대기, 요청 간격, 캐시 만료)은 가짜 시계 `FakeClock`, 실제로 자지 않고 시계만 보내는 `RecordingSleeper`, 상한 비율을 정하는 `FixedJitter`로 시험한다. 시험에서 실제로 자거나 네트워크에 가지 않는다. localhost 테스트는 `UreqTransport::without_proxy`를 써서 개발자 PC의 프록시 설정에 영향받지 않게 한다. CLI 테스트(`cli/tests/support/mod.rs`)는 `Setup`(캐시 폴더·시계·대기 배율)을 여러 실행이 이어 쓰게 해서 캐시 적중과 프로세스 사이의 간격을 시험한다.
- 환경 변수를 바꿔야 하는 테스트는 테스트 하나만 든 별도 파일(`core/tests/http_proxy.rs`, `core/tests/http_https_only.rs`)에 둔다. 환경 변수는 프로세스 전체에 걸리므로 다른 테스트와 같은 실행 파일에 두지 않는다.
- 인증키는 `Request`의 `query`·`form`에 넣는다. 국가법령정보는 `OC`, 열린국회정보는 `KEY`다. `Request`와 `Response`의 `Debug`는 `OC`·`KEY` 값과 응답 본문을 출력하지 않는다. URL 문자열에 직접 `OC=`·`KEY=`를 붙이지 않는다.
- 원천 응답 fixture: `docs/architecture/source-samples/`, `law-samples/`, `assembly-samples/`의 표본(OC·KEY·입력자 식별값을 이미 가림)을 `sample()`로 그대로 쓴다. 표본에 없는 응답이 필요하면 사용하는 패키지의 `tests/fixtures/`에 두고, `OC`·`KEY` 값과 입력자 식별값을 가린다.
- snapshot·golden file 위치와 갱신 명령: 없음. 출력 계약 예시(`docs/architecture/output-examples/`)는 손으로 고치고 스키마 테스트로 검증한다.
- flaky 테스트 격리 방법: `#[ignore = "flaky: <이슈 링크>"]`로 기본 실행에서 빼고 이슈를 만든다(T-07).
- TDD(T-17)를 적용하지 않는 작업: 원천 시스템 조사(#1, #2)의 탐색용 요청과 스크립트
- 바꾼 기본 규칙과 이유: 없음
