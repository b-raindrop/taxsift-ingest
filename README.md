# taxsift-ingest

국세 관련 자료를 검색하고 원문을 조회하는 Rust CLI입니다. 실행 파일 이름은 `taxsift-ingest`입니다.

- 법령(법률·시행령·시행규칙, 조문): 국가법령정보 Open API. 인증키(OC)가 필요합니다. 환경 변수 `TAXSIFT_INGEST_LAW_OC`나 `LAW_OC`, 또는 `~/.config/taxsift-ingest/config.json`의 `law.oc`에 넣습니다.
- 예규·해석례(질의회신·사전답변·과세기준자문)·심판례·판례: 국세법령정보시스템(taxlaw.nts.go.kr). 인증키가 필요 없습니다.
- 국회 의안(법률안의 처리 경과, 공포 법률, 제안이유, 심사 회의, 대안에 반영된 의안): 열린국회정보 Open API. 인증키가 필요합니다. 환경 변수 `TAXSIFT_INGEST_ASSEMBLY_KEY`, 또는 `~/.config/taxsift-ingest/config.json`의 `assembly.key`에 넣습니다.

## AI 에이전트를 위한 CLI

이 도구는 AI 에이전트가 쓰도록 만들었습니다. Claude Code, Codex 같은 에이전트가 셸에서 이 명령을 실행하고 결과를 읽어 세법 질문에 답하는 것을 기본 사용 방식으로 둡니다. MCP 서버가 아니며, 에이전트는 다른 명령줄 도구처럼 실행 파일을 직접 호출합니다. 그래서 출력과 오류를 사람보다 프로그램이 읽기 쉽게 정했습니다.

- 출력은 기본이 JSON 한 줄입니다. 성공은 stdout, 실패는 stderr의 오류 JSON과 종료 코드로 구분합니다. 오류마다 고정된 `error.code`가 있어 문구를 해석하지 않고 다음 행동을 정할 수 있습니다.
- 고칠 명령을 알 수 있는 오류(검색의 `--page`·`--limit` 범위 초과, 다른 그룹의 문서 등)에는 다시 실행할 명령(`error.suggested_commands`)을 함께 줍니다. 비어 있으면 `hint`와 허용 범위를 보고 인자를 고칩니다. 추천 명령은 POSIX 셸용 문자열이므로 셸에 그대로 넘기지 말고 [조회 가이드](docs/knowledge/cli-workflow.md) 6절 5번 절차로 확인한 뒤 인자 배열로 실행합니다.
- `taxsift-ingest capabilities`는 명령·인자·허용 값·지원 상태를 네트워크 없이 JSON으로 알려 줍니다. 에이전트가 사용법을 추측하지 않고 확인할 수 있습니다.
- 자료 조회 결과에는 원천(`source`)과 받은 시각(`retrieved_at`), 출처 표시(`attribution`)가 들어 있습니다. 국세 문서는 원천 ID와 문서번호를, 법령은 `law_id`를 함께 줍니다. 문서번호에 맞는 문서가 여럿이면 하나를 고르지 않고 후보를 돌려줍니다. 빈 검색은 빈 목록(종료 코드 0)으로, 조회 실패는 오류로 알리며 내용을 지어내지 않습니다.
- 사람이 훑어볼 때는 `--format text`를 씁니다(계약 대상이 아닙니다).

에이전트가 따를 절차와 판단 규칙은 [조회 가이드](docs/knowledge/cli-workflow.md) 6절에 있습니다.

## 사용 방법

준비(설치, 인증키)부터 법령·해석례·판례를 이어서 조회하는 대표 절차와 에이전트용 판단 규칙은 [조회 가이드](docs/knowledge/cli-workflow.md)에 있습니다.

출력은 기본이 JSON 한 줄입니다. 성공하면 stdout에, 실패하면 stderr에 오류 JSON을 쓰고 종료 코드로 원인을 알립니다(필드와 종료 코드는 [출력 계약](docs/architecture/output-contract.md), 명령 문법은 [CLI 명세](docs/architecture/cli-spec.md)). `law`·`case` 명령은 국가법령정보 인증키 `TAXSIFT_INGEST_LAW_OC`·`LAW_OC`·설정 파일 `law.oc`가, `bill` 명령은 열린국회정보 인증키 `TAXSIFT_INGEST_ASSEMBLY_KEY`·설정 파일 `assembly.key`가 있어야 하며, 없으면 요청 전에 `config_missing`(종료 코드 3)으로 끝납니다. 국세 명령(`ruling`, `precedent`, `admrule`)은 키가 필요 없습니다.

```bash
# 해석례 검색. --type은 inquiry(질의회신), advance-ruling(사전답변), standard-advice(과세기준자문) 중 하나다.
# 결과의 id를 get --id에 그대로 넣는다
taxsift-ingest ruling search 상속주택 --type inquiry --limit 5
taxsift-ingest ruling search 상속주택 --type advance-ruling --limit 5
taxsift-ingest ruling search 상속주택 --type standard-advice --limit 5
taxsift-ingest ruling search 상속주택 --type inquiry --from 2025-01-01 --to 2025-12-31 --page 2

# 필터와 정렬. --exclude(제외어)와 --tax(세목)는 여러 번 쓸 수 있고, --tax를 여러 번 주면 합집합이다.
# --date-field registered는 --from/--to를 등록일자에 건다(범위 없이 주면 invalid_argument)
taxsift-ingest ruling search 상속주택 --type inquiry --exclude 증여 --tax 양도소득세 --tax 상속증여세 --sort produced-asc
taxsift-ingest ruling search 상속주택 --type inquiry --date-field registered --from 2025-01-01 --to 2025-12-31

# 상세 조회. 본문이 길면 잘리고, 출력의 full_text.next_offset을 --offset에 줘서 이어 읽는다
taxsift-ingest ruling get --id 200000000000024072 --max-chars 3000
taxsift-ingest ruling get --id 200000000000024072 --max-chars 3000 --offset 3000

# 문서번호로 조회. 하이픈형과 압축형(서면2025법규재산4289) 모두 받는다.
# 하나로 정할 수 없으면 첫 건을 고르지 않고 ambiguous·lookup_incomplete(종료 코드 5)와 후보의 get --id 명령을 낸다
taxsift-ingest ruling get --number 서면-2025-법규재산-4289
taxsift-ingest ruling get --number 기준-2026-법규재산-0089

# 결정례·판례. --type은 review(심사청구), tribunal(심판청구), court(법원 판례) 중 하나다.
# 국세법령정보시스템에 수록된 자료만 찾는다(전국 모든 판결이 아니다).
# 상세에는 결정·판결 유형(decision_type_name)과 심급(instance)이 있다. 결론이 안내 문장뿐이면(notice_only) 내용은 full_text에 있다
taxsift-ingest precedent search 부당행위계산부인 --type tribunal --limit 5
taxsift-ingest precedent get --number 조심-2026-서-2119 --max-chars 3000
# 사건번호가 같은 판결이 여럿이면 고르지 않고 ambiguous와 후보(생산일자·생산기관)를 낸다
taxsift-ingest precedent get --number 서울행정법원-2025-구합-55962

# 국세청 행정규칙(고시·훈령). --type은 notice(고시), directive(훈령) 중 하나다. 이름 부분 일치로 찾는다.
# get은 최신 발령 판의 본문을 낸다(--version으로 다른 판). 본문 없이 첨부 파일만 있는 고시는 full_text가 not_provided다
taxsift-ingest admrule search "간편장부 고시" --type notice
taxsift-ingest admrule get --type directive --id 100000000000037184 --max-chars 3000

# 법원 판결·헌재 결정(국가법령정보). --type은 court(법원 판결, 하급심 포함), constitutional(헌재 결정) 중 하나다.
# 국세법령정보시스템에 없는 사건도 찾는다. 사건번호는 법원 이름 없이 준다
taxsift-ingest case search 상속세 --type court --scope body --limit 5
taxsift-ingest case get --type court --number 2021두55364 --max-chars 3000
taxsift-ingest case get --type constitutional --number 2009헌바146

# 국회 의안(열린국회정보). --assembly는 국회 대수(17~22)이고 필수다. 의안명은 부분 일치로 찾는다.
# 결과의 id를 bill get --id에 넣는다. --include로 제안이유, 심사 회의, 대안에 반영된 의안을 더 읽는다
taxsift-ingest bill search "상속세 및 증여세법" --assembly 21 --result passed
taxsift-ingest bill get --id ARC_H2X2A0T9Z0A1J1J1P1F1G5F4V4Y0C0 --include proposal-reason

# 법령 검색. 이름이 같은 법령은 고르지 않고 모두 출력한다. 결과의 law_id(6자리)를 아래에 넣는다
taxsift-ingest law search "상속세 및 증여세법"

# 법령 전문(현행). --as-of로 기준일 시행본을, --max-chars/--offset으로 이어 읽기를 쓴다
taxsift-ingest law get --law-id 001561 --max-chars 3000
taxsift-ingest law get --law-id 001561 --as-of 2023-06-01
# 부칙·개정문·제개정이유를 함께 받는다. 요청한 항목은 --max-chars와 상관없이 모두 온다
taxsift-ingest law get --law-id 001561 --include supplementary-provisions --include revision-reason

# 시행본 목록(연혁·현행·시행예정). 고른 시행일자를 law get --as-of에 넣는다
taxsift-ingest law versions --law-id 001561

# 조문 하나(18, 18의2, 제18조, 제18조의2). 조문 본문은 자르지 않는다
taxsift-ingest law article --law-id 001561 --article 제18조의2 --as-of 2023-06-01

# 조문 하나의 변경 이력(그 조문이 바뀐 시행본 목록, 조문변경일 오름차순). 고른 날짜를 law article --as-of에 넣는다
taxsift-ingest law history --law-id 001586 --article 제26조의2

# 법률 조문이 위임한 시행령·시행규칙 조문(위임조문 3단비교). 현행만 준다. --article이 없으면 모든 조문
taxsift-ingest law delegation --law-id 001565 --article 제20조
# 위임 행정규칙의 이름과 조번호도 낸다. 규칙 ID는 없어 admrule search로 이름을 찾는다
taxsift-ingest law delegation --law-id 001565 --article 제160조 --include admin-rules

# 명령·인자·허용 값·지원 상태를 JSON으로 출력한다(네트워크를 쓰지 않는다)
taxsift-ingest capabilities

# 캐시를 읽지 않고 원천에서 새로 받는다(새 결과는 캐시에 쓴다). 국세 명령만 받는다
taxsift-ingest ruling search 상속주택 --type inquiry --no-cache

# 캐시 파일을 지운다
taxsift-ingest cache clear

# 사람이 읽는 출력(계약 대상 아님). 종료 코드는 JSON과 같다
taxsift-ingest ruling search 상속주택 --type inquiry --format text
```

| 종료 코드 | 뜻 |
|---|---|
| 0 | 성공(빈 결과 포함) |
| 2 | `invalid_argument`, `unsupported` |
| 3 | `config_missing` |
| 4 | `not_found` |
| 5 | `ambiguous`, `type_mismatch`, `lookup_incomplete` |
| 6 | `source_auth` |
| 7 | `source_error`, `source_format` |
| 8 | `network` |

국세법령정보시스템 요청은 3초, 법령 요청은 2초, 열린국회정보 요청은 3초 간격을 둡니다(앞 요청이 끝난 때부터). 같은 캐시 폴더를 쓰는 별도 프로세스끼리도 이 간격이 지켜집니다(`TAXSIFT_INGEST_CACHE_DIR`을 다르게 주면 따로 계산합니다).

## 캐시

국세법령정보시스템에서 받은 응답을 SQLite 파일 `cache.sqlite3` 하나에 저장해 같은 요청을 다시 보내지 않습니다. 검색은 1시간, 상세는 7일 동안 씁니다. 만료된 항목은 쓰지 않습니다. 법령·판례·헌재결정례(law.go.kr)와 의안(open.assembly.go.kr)은 인증키를 쓰는 원천이라 캐시하지 않고 매번 원천에서 읽습니다.

| 운영체제 | 위치 |
|---|---|
| macOS | `~/Library/Caches/taxsift-ingest` |
| Linux | `$XDG_CACHE_HOME/taxsift-ingest`, 없으면 `~/.cache/taxsift-ingest` |
| Windows | `%LOCALAPPDATA%\taxsift-ingest` |

환경 변수 `TAXSIFT_INGEST_CACHE_DIR`을 주면 그 디렉터리를 씁니다. `--no-cache`는 국세 명령에서 캐시 읽기를 건너뛰고 새로 받으며(법령 명령은 이 옵션을 받지 않습니다), `taxsift-ingest cache clear`는 캐시 파일을 지웁니다. taxsift-ingest가 만든 캐시 파일이 아니면 지우지 않습니다. 캐시에 문제가 있어도 명령은 실패하지 않고 캐시 없이 실행됩니다.

모든 JSON 출력의 마지막 필드 `diagnostics`에 이번 실행의 요청 수, 재시도 수, 캐시 사용(`hit`, `miss`, `partial`, `bypass`, `unavailable`, `none`), 경과 시간(ms)이 들어 있습니다. 캐시에서 읽은 결과의 `retrieved_at`은 지금이 아니라 원천에서 처음 받은 시각입니다. 일시적인 네트워크 오류와 HTTP 429·5xx는 최대 3회 시도하고, 한 번의 실행은 네트워크 시도 30회 또는 60초를 넘기면 `network`(`budget_exceeded`)로 끝납니다. 자세한 규칙은 [CLI 명세](docs/architecture/cli-spec.md) 12절에 있습니다.

## 배포 파일로 설치

GitHub Actions의 `build` 워크플로가 매주 월요일 main의 최신 커밋으로 운영체제별 배포 파일을 만들고, 필요할 때 수동 실행으로도 만듭니다. 저장소 Actions 탭에서 해당 실행을 열고 Artifacts에서 내려받습니다(저장소 접근 권한이 필요하고 30일 동안 보관합니다). main이 아닌 브랜치의 수동 실행에서도 같은 이름의 아티팩트가 만들어지므로, 내려받기 전에 그 실행의 브랜치가 `main`이고 커밋이 믿을 수 있는 것인지 확인합니다. 내려받은 zip 안에 압축 파일과 SHA-256 체크섬 파일이 있습니다.

| 대상 | 압축 파일 | 실행 조건 |
|---|---|---|
| Linux x86_64 | `taxsift-ingest-<버전>-x86_64-unknown-linux-gnu.tar.gz` | glibc 2.35 이상(Ubuntu 22.04 이상) |
| macOS Apple Silicon | `taxsift-ingest-<버전>-aarch64-apple-darwin.tar.gz` | macOS 11 이상 |
| Windows x86_64 | `taxsift-ingest-<버전>-x86_64-pc-windows-msvc.zip` | Windows 10 이상. Visual C++ 재배포 패키지가 없어도 됩니다 |

압축 파일에는 실행 파일, 이 README, `LICENSE.md`(이 프로젝트의 라이선스), `THIRD_PARTY_NOTICES.md`(참고한 프로젝트의 고지), `THIRD_PARTY_LICENSES.txt`(실행 파일에 들어간 Rust crate의 라이선스 전문)가 들어 있습니다. SQLite도 실행 파일에 들어 있어 따로 설치하지 않습니다.

체크섬은 압축 파일과 같은 아티팩트에 들어 있으므로 내려받는 동안 파일이 깨지지 않았는지만 확인합니다. 누가 만들었는지나 안전한지는 증명하지 않습니다. 출처는 위처럼 실행의 브랜치와 커밋으로 판단합니다.

```bash
# 체크섬 확인(macOS는 shasum -a 256 -c)
sha256sum -c taxsift-ingest-0.1.0-x86_64-unknown-linux-gnu.tar.gz.sha256
tar -xzf taxsift-ingest-0.1.0-x86_64-unknown-linux-gnu.tar.gz
./taxsift-ingest-0.1.0-x86_64-unknown-linux-gnu/taxsift-ingest --version
```

배포 파일은 코드 서명을 하지 않습니다. 아래 경고 해제는 위에서 실행과 커밋을 확인한 파일에만 합니다.

- macOS: Finder로 압축을 풀면 브라우저가 붙인 격리 표시가 실행 파일에도 옮겨져 Gatekeeper가 막습니다. 그때는 `xattr -d com.apple.quarantine taxsift-ingest-<버전>-aarch64-apple-darwin/taxsift-ingest`로 지웁니다. 위처럼 터미널에서 `tar`로 풀면 격리 표시가 옮겨지지 않습니다.
- Windows: SmartScreen 경고가 나오면 "추가 정보 → 실행"을 고릅니다. PowerShell에서 체크섬은 `(Get-FileHash <zip> -Algorithm SHA256).Hash -eq (Get-Content <zip>.sha256).Split()[0]`이 `True`인지로 확인합니다.

이 밖의 운영체제·CPU(Intel Mac, Linux ARM, musl 등)는 아래 "빌드와 테스트"대로 직접 빌드합니다.

## 빌드와 테스트

[rustup](https://rustup.rs/)이 필요합니다. 저장소의 `rust-toolchain.toml`이 Rust 1.100.0을 지정하므로, 처음 `cargo`를 실행할 때 그 버전이 자동으로 설치됩니다.

```bash
cargo build --workspace
cargo test --workspace
./target/debug/taxsift-ingest --version
```

Windows에서는 인증키 설정 파일이 `%APPDATA%\taxsift-ingest\config.json`에 있습니다.

## 참고한 프로젝트

아래 MIT 라이선스 프로젝트의 공개 문서와 코드를 참고합니다. 옮긴 코드와 각 프로젝트의 라이선스 고지는 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)에 있습니다.

- korean-law-mcp: https://github.com/chrisryugj/korean-law-mcp
- korean-taxlaw-mcp: https://github.com/zisu17/korean-taxlaw-mcp
- korean-tax-mcp: https://github.com/UpstageAI/korean-tax-mcp
- nts-tax-mcp: https://github.com/taxwoong/nts-tax-mcp
- taxlaw-nts-mcp: https://github.com/heritage-tax/taxlaw-nts-mcp

## 라이선스

[PolyForm Noncommercial License 1.0.0](LICENSE.md)을 따릅니다. 저작권 표시: Copyright (c) 2026 raindrop (https://github.com/b-raindrop).

아래는 이해를 돕는 요약입니다. 효력이 있는 것은 `LICENSE.md`의 영문 원문입니다.

- 비상업 목적이면 사용, 수정, 재배포할 수 있습니다. 재배포할 때는 받는 사람에게 `LICENSE.md`(또는 그 URL)와 `LICENSE.md` 첫 줄의 `Required Notice:` 줄을 함께 줘야 합니다.
- 개인의 공부·연구·취미·실험처럼 상업적 활용을 예정하지 않은 사용은 허용됩니다.
- 상업 목적의 사용은 허용되지 않습니다. 허용 여부는 원칙적으로 누가 쓰는지가 아니라 사용 목적으로 판단합니다(아래 기관은 예외). 유료·무료를 가리지 않는 상용 서비스에 넣는 것, SI·용역·컨설팅처럼 이 도구를 써서 하는 사업, 영리 활동이나 수익을 위한 업무에 쓰는 것은 상업 목적에 해당합니다.
- 라이선스 원문의 "Noncommercial Organizations" 조항에 따라 자선단체, 교육기관, 공공 연구기관, 공공 안전·보건 기관, 환경 보호 기관, 정부기관은 재원과 상관없이 쓸 수 있습니다.
- 소프트웨어는 있는 그대로 제공되며, 법이 허용하는 한 보증과 책임이 없습니다.

상업적 이용은 이 라이선스로 허락되지 않습니다. 필요하면 저작권자(GitHub [@b-raindrop](https://github.com/b-raindrop))와 별도 계약을 맺어야 합니다.

이 라이선스는 소프트웨어에만 적용됩니다. 도구가 가져오는 자료의 이용 조건은 각 원천을 따릅니다. 법제처 국가법령정보의 이용 조건은 [법령 원천 문서](https://github.com/b-raindrop/taxsift-ingest/blob/main/docs/architecture/law-interface.md) 2절에, 열린국회정보의 이용 조건(출처 표시, 공공누리 제1유형)은 [의안 원천 문서](https://github.com/b-raindrop/taxsift-ingest/blob/main/docs/architecture/assembly-interface.md) 2절에 있습니다. 국세법령정보시스템은 이용약관을 확인하지 못했습니다([국세 원천 문서](https://github.com/b-raindrop/taxsift-ingest/blob/main/docs/architecture/source-interface.md) "자동 조회와 재이용 조건"). 의존 라이브러리는 각자의 라이선스를 따르며 배포 파일의 `THIRD_PARTY_LICENSES.txt`에 전문이 있습니다.
