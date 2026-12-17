# taxsift-ingest 조회 가이드

법령, 국세 해석례·결정례, 판례·헌재결정례, 국회 의안을 taxsift-ingest 하나로 출처별로 나눠 조회하는 절차다. 사람과 AI 에이전트가 같은 순서로 따라 하도록 썼다.

## 0. 이 문서가 확인한 범위

| 항목 | 값 |
|---|---|
| taxsift-ingest | 0.1.0, 출력 계약 1.3(`main` 커밋 `bbdf801`) |
| 빌드 도구 | rustc 1.100.0, cargo 1.100.0 |
| 확인한 때 | 2026-11-21 16:52~16:58 KST, macOS(arm64) |
| 확인한 원천 | 국가법령정보 Open API(law.go.kr), 국세법령정보시스템(taxlaw.nts.go.kr) |
| 추가 확인 | 2026-11-23 11:12~11:14 KST, 출력 계약 1.4(#54). 5절의 관련 문서 쪽 나눔만 확인했다. 11:37 KST, 출력 계약 1.5(#53). 4절의 시행본 목록만 확인했다 |

예시 출력은 두 가지로 나뉜다. **실측**은 위 시각에 실제로 실행해 받은 값이다. 출력이 길어서 줄일 때는 쓴 `jq` 필터를 명령과 함께 적었다. 필터 없이 적은 값은 실제 출력의 필드 이름과 구조 그대로다. **설명용**은 형식을 보이려고 만든 값이다. 원천 자료는 계속 바뀌므로 실측 값도 다시 실행하면 달라질 수 있다.

`jq`는 예시 출력을 줄이는 데만 쓴다. taxsift-ingest에는 필요 없다. `| jq …` 부분을 빼고 실행하면 전체 JSON이 나온다. 같은 축약을 보려면 [jq](https://jqlang.org/)를 따로 설치한다.

## 1. 출처별 기능 분담

| 그룹 | 자료 | 원천 | 인증키 |
|---|---|---|---|
| `law` | 법률·시행령·시행규칙, 조문, 시행본 | 국가법령정보 Open API | 필요(`LAW_OC`) |
| `ruling` | 해석례: 질의회신(`inquiry`), 사전답변(`advance-ruling`), 과세기준자문(`standard-advice`) | 국세법령정보시스템 | 필요 없음 |
| `precedent` | 결정례·판례: 심사청구(`review`), 심판청구(`tribunal`), 법원 판례(`court`) | 국세법령정보시스템 | 필요 없음 |
| `case` | 법원 판결(`court`, 하급심 포함), 헌법재판소 결정(`constitutional`) | 국가법령정보 Open API | 필요(`LAW_OC`) |
| `bill` | 국회 의안(법률안): 처리 경과, 공포 법률, 제안이유, 심사 회의, 대안에 반영된 의안 | 열린국회정보 Open API | 필요(`TAXSIFT_INGEST_ASSEMBLY_KEY`) |

- 한 자료는 한 원천에서만 가져온다. 한쪽 원천이 실패해도 다른 원천으로 대신 조회하지 않고 오류로 끝난다.
- `precedent`의 결정례·판례는 국세법령정보시스템에 수록된 자료만 찾는다. 전국의 모든 결정·판결이 아니다. 그 밖의 법원 판결과 헌법재판소 결정은 `case` 그룹으로 찾는다. 두 그룹은 서로 다른 자료 유형이라 같은 사건이 양쪽에 나올 수 있고, 한쪽이 실패해도 다른 쪽으로 대신 조회하지 않는다.
- `ruling`·`precedent` 출력에는 출처 `국세청 국세법령정보시스템`이 `attribution`으로 붙는다(1.9부터). 문서마다 원문 주소는 `url`에 있다.
- 지원 명령, 허용 값, 범위는 `taxsift-ingest capabilities`가 JSON으로 알려 준다. 이 문서와 다르면 `capabilities`가 맞다.
- `case`는 사건번호를 법원·재판소 이름 없이 `2021두55364`, `2009헌바146`처럼 준다. 공백은 모두 지우고 비교하므로 `대법원 2021두55364`는 일치하지 않는다. 응답은 캐시하지 않고(`--no-cache`는 받지 않는다), 출력에는 출처 `법제처 국가법령정보센터`가 `attribution`으로 붙는다. 법원 판결의 `case get`은 판결문 머리의 【원심판결】·【제1심판결】 등을 `prior_decisions`로 나눠 준다(1.10부터). 상급심 쪽 연결은 원천에 없다.

사건번호를 아는 판결·결정을 읽는 순서(명령 형식은 cli-spec.md 8절이고, 이 가이드에서 실행해 확인한 값은 아니다):

```sh
# 1. 사건번호로 바로 읽는다. 원천 읽기는 목록과 본문 2회다.
taxsift-ingest case get --type court --number 2021두55364
# 2. 사건번호를 모르면 검색해서 결과의 id를 얻고, id로 읽는다.
taxsift-ingest case search 상속세 --type court --scope body --limit 20
taxsift-ingest case get --type court --id 618305
# 3. 본문이 잘리면 next_offset으로 이어 읽는다.
taxsift-ingest case get --type court --id 618305 --offset 20000
```

`ambiguous`면 후보의 `id`로 `case get --id`를 다시 실행하고, `lookup_incomplete`면 후보가 맞는지 확인하거나 `case search`로 직접 찾는다. `not_found`의 `target`이 `case`이고 `--id`였으면 국세법령정보시스템 출처 행의 일련번호일 수 있다.

`bill`은 국회 대수(`--assembly`, 17~22)와 의안명으로 찾는다. 의안명은 부분 일치라 이름에 검색어가 든 다른 법률의 의안도 나온다. 응답은 캐시하지 않고(`--no-cache`는 받지 않는다), 출력에는 출처 `열린국회정보`가 `attribution`으로 붙는다. 보고서·의안원문은 의안정보시스템(likms.assembly.go.kr) 주소만 주고 내려받지 않는다.

개정 법률의 의안을 찾는 순서(명령 형식은 cli-spec.md 8절 "의안"이다):

```sh
# 1. 공포일이 속한 대수에서 법률 이름으로 찾는다. 결과의 promulgation(공포번호, 공포일)을 법령의 공포 정보와 대조한다.
taxsift-ingest bill search "상속세 및 증여세법" --assembly 21 --result passed
# 2. 고른 의안의 id로 상세와 제안이유를 읽는다. 원천 읽기는 접수·상세 2회에 --include마다 1회 이상이다.
taxsift-ingest bill get --id ARC_H2X2A0T9Z0A1J1J1P1F1G5F4V4Y0C0 --include proposal-reason
# 3. 위원장 대안이면 반영되어 폐기된 의안을 본다.
taxsift-ingest bill get --id PRC_H2N1X1L1J2H9P1B8E5L5T2X2B3N2N5 --include merged-bills
```

공포일이 대수 시작 직후면 바로 앞 대수에서도 찾는다(앞 대수에서 의결하고 다음 대수에 공포된 의안이 있다). `bill get`이 `unsupported`이면 본회의 수정안처럼 의안정보 통합 API에 없는 의안이거나 지원 대수 밖이다. 원안이나 대안을 `bill search`로 찾는다.

## 2. 준비

### 설치

운영체제별 배포 파일은 [README](../../README.md)의 "배포 파일로 설치"에 있다(#14). 여기서는 저장소를 받아 소스에서 설치한다.

먼저 [rustup](https://rustup.rs/)을 설치한다. 저장소의 `rust-toolchain.toml`이 Rust 1.100.0을 지정하므로, 저장소 폴더에서 처음 `cargo`를 실행하면 그 버전이 자동으로 설치된다.

```bash
git clone https://github.com/b-raindrop/taxsift-ingest.git
cd taxsift-ingest
cargo install --path apps/taxsift-ingest-cli --locked
taxsift-ingest --version
```

실측: 임시 경로(`--root`)에 설치해 `taxsift-ingest 0.1.0`이 나오는 것을 확인했다. `cargo install`은 실행 파일을 `~/.cargo/bin`에 두므로 이 폴더가 `PATH`에 있어야 한다(rustup이 기본으로 추가한다).

### 국가법령정보 인증키(`LAW_OC`)

`law`·`case` 명령에 필요하다. `ruling`, `precedent`, `admrule`은 키 없이 동작한다.

1. open.law.go.kr에 가입하고 OPEN API 사용을 신청한다. 담당자가 승인해야 쓸 수 있다(이용안내 기준 1~2일).
2. 신청 화면에서 "대한민국 현행법령"의 `목록 JSON`과 `본문 JSON`을 체크한다. 신청은 항목마다, 목록·본문의 형식(HTML·XML·JSON)마다 따로 한다. 이 도구는 JSON만 쓴다. 신청하지 않은 항목이나 형식으로 보내면 원천이 "미신청된 목록/본문" HTML을 돌려주고, 도구는 이를 `source_format`(종료 코드 7)으로 알린다(#26).
3. 이 PC의 공인 IP를 등록한다. 등록하지 않은 IP에서 보낸 요청은 인증에 실패한다(#2 실측).
4. 발급받은 키를 아래 중 한 곳에 둔다. 위에서부터 찾고, 값을 찾으면 아래는 읽지 않는다.
   - 환경 변수 `TAXSIFT_INGEST_LAW_OC`
   - 환경 변수 `LAW_OC`
   - 설정 파일 `~/.config/taxsift-ingest/config.json`(Windows는 `%APPDATA%\taxsift-ingest\config.json`)

설정 파일 형식(설명용, 키 자리는 예시 문자열이다):

```json
{ "law": { "oc": "<발급받은-OC>" } }
```

키 값은 출력, 오류 문구, 캐시에 남지 않는다. 법령 응답은 캐시하지 않는다.

### 열린국회정보 인증키(`TAXSIFT_INGEST_ASSEMBLY_KEY`)

`bill` 명령에만 필요하다.

1. 열린국회정보(open.assembly.go.kr)에 국회 홈페이지 통합회원으로 가입하고 Open API 인증키를 신청한다(assembly-interface.md 2절).
2. 발급받은 키를 아래 중 한 곳에 둔다. 위에서부터 찾고, 값을 찾으면 아래는 읽지 않는다.
   - 환경 변수 `TAXSIFT_INGEST_ASSEMBLY_KEY`
   - 설정 파일 `~/.config/taxsift-ingest/config.json`(Windows는 `%APPDATA%\taxsift-ingest\config.json`)의 `assembly.key`

설정 파일 형식(설명용, 키 자리는 예시 문자열이다). 법령 키와 한 파일에 함께 둘 수 있다:

```json
{ "law": { "oc": "<발급받은-OC>" }, "assembly": { "key": "<발급받은-인증키>" } }
```

키 없는 호출로 대신하지 않는다. 키 없이 부르면 쪽당 5행만 와서 목록이 잘린다. 키 값은 출력, 오류 문구, 캐시에 남지 않는다. 의안 응답은 캐시하지 않는다.

### 캐시와 요청 간격

국세 응답은 캐시에 둔다(검색 1시간, 상세 7일). 위치는 macOS `~/Library/Caches/taxsift-ingest`이고, `TAXSIFT_INGEST_CACHE_DIR`로 바꿀 수 있다. 최신 값이 필요하면 국세 명령에 `--no-cache`를 붙인다. 요청은 국세 3초, 법령 2초, 의안 3초 간격으로 보내므로 명령이 몇 초 걸릴 수 있다(`bill get`에 `--include`를 셋 주면 요청이 5회 이상이라 간격만 12초 이상이다). 자세한 규칙은 [CLI 명세](../architecture/cli-spec.md) 12절에 있다.

## 3. 출력 읽는 법

| 결과 | stdout | stderr | 종료 코드 |
|---|---|---|---|
| 성공(빈 검색 포함) | JSON 한 줄 | 비어 있음 | 0 |
| 실패 | 비어 있음 | 오류 JSON 한 줄 | 2~8 |

- 최상위 `kind`로 문서 종류를 가린다: `search_result`, `document`, `law_search_result`, `law_document`, `law_article`, `error` 등.
- 오류는 `error.code`로 판단한다. 문구(`message`, `hint`)는 사람이 읽는 설명이라 바뀔 수 있다.
- `error.suggested_commands`가 있으면 다시 실행할 수 있는 명령이다. POSIX 셸용 문자열이므로 실행 전에 6절 5번 절차로 확인한다. 비어 있으면 자동으로 고칠 방법이 없다는 뜻이다.
- 모든 출력 끝에 `diagnostics`(요청 수, 재시도 수, 캐시 사용, 경과 ms)가 있다.
- `--format text`는 사람이 훑어보는 용도다. 에이전트는 JSON(기본값)을 쓴다.

필드 정의 전체는 [출력 계약](../architecture/output-contract.md)에 있다.

### 날짜를 섞지 않는다

| 필드 | 뜻 | 나오는 곳 |
|---|---|---|
| `law.effective_date` | 법령 시행일 | `law` 출력 |
| `law.promulgation_date` | 법령 공포일 | `law` 출력 |
| `article.effective_date` | 조문 시행일 | `law article` |
| `request.as_of` | 사용자가 준 기준일(`--as-of`). 없으면 현행 | `law get`, `law article` |
| `produced_date` | 해석례·결정례의 생산일자(회신·결정·선고한 날) | 국세 검색·상세 |
| `registered_at` | 국세법령정보시스템에 등록한 시각 | 국세 상세 |
| `retrieved_at` | 이 출력의 자료를 원천에서 받은 시각(UTC). 캐시 적중이면 처음 받은 시각 | 모든 성공 출력 |

예를 들어 "2023년 6월 1일 기준 조문"과 "그 조문을 다룬 2026년 회신"은 서로 다른 날짜 축이다. 회신의 `produced_date`를 법령 시행일로 쓰지 않는다.

## 4. 시나리오 1: 법률 → 시행령 → 조문

### 1단계. 법령을 찾는다

```bash
taxsift-ingest law search "상속세 및 증여세법" \
  | jq -c '{total: .pagination.total, items: [.items[] | {law_id, name, law_kind, effective_date: .effective_date.value, status}]}'
```

실측(위 `jq` 필터로 줄였다. 실제 출력에서 `effective_date`는 `{value, raw}` 객체다):

```json
{"total":3,"items":[
 {"law_id":"001561","name":"상속세 및 증여세법","law_kind":"법률","effective_date":"2026-01-02","status":"현행"},
 {"law_id":"003814","name":"상속세 및 증여세법 시행령","law_kind":"대통령령","effective_date":"2026-10-01","status":"현행"},
 {"law_id":"007388","name":"상속세 및 증여세법 시행규칙","law_kind":"재정경제부령","effective_date":"2026-03-20","status":"현행"}]}
```

검색은 이름이 비슷한 법령을 모두 돌려준다. 법률·시행령·시행규칙 가운데 무엇을 볼지는 `law_kind`와 `name`으로 직접 고른다. 첫 결과를 그냥 쓰지 않는다.

### 2단계. 전문을 읽는다

```bash
taxsift-ingest law get --law-id 001561 --max-chars 200
```

실측: `total_chars` 93,285자 가운데 200자가 왔고 `truncated`는 `true`, `next_offset`은 200이었다. 이어서 읽으려면 `--offset 200`을 준다. `attribution`은 "법제처 국가법령정보센터"다.

부칙·개정문·제개정이유가 필요하면 `--include`를 더한다. 본문에는 이 셋이 들어 있지 않다.

```bash
taxsift-ingest law get --law-id 001561 --max-chars 200 \
  --include supplementary-provisions --include revision-reason
```

실측(2026-11-23): 요청은 `--include` 없이 읽을 때와 같은 2회였다. `supplementary_provisions.items`에 부칙 63건이 원천 순서(공포일자 오름차순)로 왔다. 첫 건은 `부칙 <제5193호,1996.12.30>`이었다. `revision_reason.text`는 "[일부개정]"으로 시작했다. 요청하지 않은 `amendment_text`는 `null`이었다. 세 항목은 `--max-chars`로 자르지 않으므로 부칙 전체가 3만 7천 자를 넘을 수 있다. `--as-of`와 함께 쓰면 그 시행본의 부칙과 그 공포본의 개정문·제개정이유가 온다. `status`가 `not_provided`이면 원천이 그 항목을 주지 않은 것이다.

### 3단계. 조문 하나를 읽는다

```bash
taxsift-ingest law article --law-id 001561 --article 제18조의2
taxsift-ingest law article --law-id 001561 --article 18의2 --as-of 2023-06-01
taxsift-ingest law article --law-id 003814 --article 1
```

실측:

- 현행 제18조의2: 제목 "가업상속공제", 조문 시행일 2026-01-02.
- `--as-of 2023-06-01`: 그날 시행 중이던 시행본(시행일 2023-01-01)의 제18조의2가 왔다.
- 시행령(`003814`) 제1조: 제목 "목적".

`--article`은 `18`, `18의2`, `제18조`, `제18조의2`를 받는다. 조문 본문은 자르지 않는다.

법률 조문이 위임한 시행령·시행규칙 조문은 `law delegation --law-id <법률 ID> --article <조문>`으로 찾는다(현행만). `--include admin-rules`를 붙이면 위임 행정규칙의 이름과 조번호도 온다. 규칙 ID는 오지 않으므로, 국세청 고시·훈령이면 `admrule search <이름> --type notice|directive`로 찾아 `name`이 같은 항목의 `id`를 `admrule get`에 넣는다. 다른 기관의 규칙(예: 한국표준산업분류)은 찾지 못한다.

### 4단계. 시행본 목록을 본다

```bash
taxsift-ingest law versions --law-id 001561 \
  | jq -c '{total, items: [.items[0:3][] | {law_serial_no, effective_date: .effective_date.value, status, revision_type}]}'
```

실측(위 `jq` 필터로 앞 3건만 남겼다):

```json
{"total":95,"items":[
 {"law_serial_no":"276123","effective_date":"2026-01-02","status":"현행","revision_type":"타법개정"},
 {"law_serial_no":"280353","effective_date":"2026-01-01","status":"연혁","revision_type":"일부개정"},
 {"law_serial_no":"276123","effective_date":"2025-10-01","status":"연혁","revision_type":"타법개정"}]}
```

목록은 시행일자 내림차순이고 연혁·현행·시행예정을 모두 담는다. 같은 공포본(`276123`)이 시행일만 다른 두 항목으로 나올 수 있다. 고른 항목의 시행일자를 `law get --as-of`나 `law article --as-of`에 넣는다. `--as-of`도 이 목록과 같은 요청으로 시행본을 고르므로, 원천 읽기는 목록 쪽 수(95건이면 1쪽)에 선택한 시행본 1회를 더한 것이다(#69). 실측: `--as-of 2025-03-14`는 법령일련번호 `269799`, `--as-of 2023-01-01`은 `247439` 시행본을 읽었다. 같은 시행일자에 공포본이 둘 이상인 날도 있다(2023-01-01은 `247439`와 `237879`). 이런 날 `--as-of`는 공포일자, 다음으로 공포번호가 가장 늦은 시행본을 고른다(2023-01-01은 2022-12-31 공포인 `247439`). 그래서 목록의 다른 공포본을 읽으려면 `--as-of`가 아닌 방법이 필요하다. 읽은 결과의 `law.law_serial_no`로 어느 공포본인지 확인한다(law-interface.md 8절).

## 5. 시나리오 2: 해석례·판례 검색 → 상세 → 문서번호 대조

### 1단계. 검색한다

```bash
taxsift-ingest ruling search 가업상속공제 --type inquiry --limit 3
taxsift-ingest precedent search 가업상속공제 --type court --limit 2
```

실측: 질의회신 622건 가운데 3건, 판례 59건 가운데 2건이 왔다. `pagination.has_more`가 `true`면 `--page`를 올려 더 받는다.

검색어는 제목만이 아니라 본문 낱말로도 걸린다. 위 질의회신 결과의 둘째 건은 제목이 "동일세대원이 주택과 부수토지를…"이었다. 결과가 질문과 관련 있는지는 제목·요지·본문을 읽고 판단한다. `--type`은 꼭 줘야 한다.

필터(설명용 조합): `--from`/`--to`(생산일자, `--date-field registered`면 등록일자), `--exclude`(제외어), `--tax`(세목), `--sort`.

### 2단계. ID로 상세를 읽는다

```bash
taxsift-ingest ruling get --id 200000000000024152 --max-chars 300 \
  | jq -c '.document | {id, document_number, type, produced_date, registered_at, conclusion: .conclusion.status, related_laws, full_text: (.full_text | {returned_chars, total_chars, next_offset})}'
```

실측(위 `jq` 필터로 줄였다. `conclusion`은 실제 출력에서 `{status, text}` 객체이고 여기서는 `status`만 남겼다):

```json
{"id":"200000000000024152","document_number":"서면-2025-상속증여-0090","type":"inquiry",
 "produced_date":{"raw":"20261102","value":"2026-11-02"},
 "registered_at":{"raw":"20261103140542","value":"2026-11-03T14:05:42"},
 "conclusion":"provided","related_laws":[{"name":"조세특례제한법 제30조의6"}],
 "full_text":{"returned_chars":300,"total_chars":3351,"next_offset":300}}
```

검색 결과의 `id`를 그대로 쓴다. 18자리 문자열이며 앞자리 `0`이 있을 수 있으므로 숫자로 바꾸지 않는다.

### 3단계. 문서번호로 대조한다

```bash
taxsift-ingest ruling get --number 서면-2025-상속증여-0090
taxsift-ingest precedent get --number 조심2026서2119
```

실측: 둘 다 한 문서로 정해져 상세가 왔다(`조심2026서2119`는 `200000000000023931`, `조심-2026-서-2119`). 하이픈형(`서면-2025-상속증여-0090`)과 압축형(`조심2026서2119`)을 모두 받는다. 앞에서 `--id`로 받은 문서와 `id`가 같은지 비교하면 같은 문서인지 확인할 수 있다.

번호가 해석례인지 결정례인지 모르면 아무 그룹으로 시작한다. 다른 그룹 자료면 `type_mismatch`(종료 코드 5)와 맞는 명령을 준다. 실측: `ruling get --id 200000000000023931`은 `taxsift-ingest precedent get --id 200000000000023931`을 추천했다.

### 상세에서 볼 필드

| 필드 | 뜻 |
|---|---|
| `conclusion.status` | `provided`면 회신·결정 문장이 있다. `notice_only`면 "판결 내용은 붙임과 같습니다." 같은 안내뿐이고 내용은 `full_text`에 있다. `not_provided`면 원천에 값이 없다 |
| `decision_type_name` | 결정·판결 유형(예: 기각, 국승). 해석례는 "해당없음" |
| `instance` | 심급(예: 1심). 해석례·심판·심사는 "해당없음" |
| `producing_org` | 생산기관. 이름을 확인하지 못한 코드는 `name`이 `null`이다 |
| `related_laws` | 원천이 붙인 관련 법령 이름. 조문 링크가 아니다 |
| `full_text` | 본문. `truncated`가 `true`면 `next_offset`을 `--offset`에 넣어 이어 읽는다 |
| `related_documents` | 관련 문서 목록. 기본은 앞 20건이다. `truncated`가 `true`면 `next_offset`을 `--related-offset`에 넣어 다음 쪽을 받는다. `--related-limit`(최대 1,000)으로 한 번에 받을 건수를 바꾼다. 실측: `심사-양도-2025-0010`의 관련 문서는 1,826건이었고, `--related-limit 1000`으로 두 번(1,000건, 826건) 받아 모두 받았다. 두 번째는 캐시에서 채워 원천 요청이 없었다 |
| `attachments` | 항상 `null`. 첨부를 해석하지 않는다는 뜻이고 "첨부 없음"이 아니다 |

## 6. 에이전트 절차

1. 명령을 실행하고 종료 코드를 먼저 본다. 0이면 stdout을, 아니면 stderr를 JSON으로 읽는다.
2. 결과마다 `source`, 원천 ID(`id` 또는 `law_id`), 문서번호, `retrieved_at`을 함께 기록한다. 사용자에게 인용할 때 이 값으로 출처를 밝힌다.
3. 빈 결과와 오류를 구별한다. 빈 검색은 종료 코드 0과 `items: []`다(실측). "없음"이라고 답하기 전에 검색어나 `--type`을 바꿔 본다. 오류는 0이 아닌 종료 코드다.
4. 후보가 여럿이면 고르지 않는다.
   - 법령: `law search`가 여러 건을 주면 `law_kind`와 `name`으로 고르거나 사용자에게 보여 준 뒤, 고른 `law_id`로 `law get --law-id`나 `law article --law-id`를 실행한다.
   - 국세 문서번호: `ambiguous`(같은 번호의 문서가 여럿)는 후보 목록을 보여 주거나 날짜(`produced_date`)·기관(`producing_org`)으로 좁힌 뒤 고른 후보의 `id`로 `get --id`를 실행한다.
   - `lookup_incomplete`(확인 한도에 걸림)는 후보가 0건일 수 있다. 후보가 있으면 위와 같이 좁히고, 없으면 `search`에 문서번호나 제목 낱말을 넣어 직접 찾는다.
5. 추천 명령(`error.suggested_commands`)은 실행하기 전에 확인한다. 이 문자열은 POSIX 셸(bash, zsh)용으로 작은따옴표 인용을 한 것이다. Windows `cmd.exe`나 PowerShell에 그대로 넣으면 인용이 다르게 해석되어, 검색어에 든 `&` 같은 문자가 다른 명령으로 실행될 수 있다. 에이전트가 다시 실행할 때는 셸 문자열로 넘기지 않는다. POSIX 셸 규칙으로 낱말을 나눠 인자 배열로 실행 파일을 직접 부르고, 첫 낱말이 `taxsift-ingest`인지 확인한다. 검색어 같은 값이 사용자가 준 값과 같은지도 확인한다.
6. 원문이 부족하면 멈추고 더 읽는다. `full_text.truncated`이면 `--offset`으로 이어 읽는다. 관련 문서가 더 필요하고 `related_documents.truncated`이면 `--related-offset`으로 다음 쪽을 받는다. `conclusion.status`가 `notice_only`이면 결론을 본문에서 찾는다. `full_text.status`가 `not_provided`이면 원천이 본문을 주지 않은 것이므로 내용을 추측해 채우지 않는다.
7. 자료 사이의 관계를 만들지 않는다. 해석례와 조문, 판례와 해석례가 서로 관련 있다는 판단은 원문 근거가 있을 때만 한다. `related_laws`에 있는 이름도 그 조문의 특정 시행본을 가리키지 않는다.

### 오류별 다음 행동

| `error.code` | 종료 코드 | 실측 | 다음 행동 |
|---|---|---|---|
| `invalid_argument` | 2 | `--limit 500` → 추천 `--limit 50` | 추천 명령이 있으면 5번 절차대로 확인하고 실행한다. 없으면 `hint`대로 인자를 고친다 |
| `unsupported` | 2 | 확인하지 않음 | 유형 표에 없는 문서이거나, `bill get`의 의안이 지원 대수 밖이거나 의안정보 통합 API에 없다(본회의 수정안). `supported_values`와 `hint`를 보고 다른 방법을 찾는다 |
| `config_missing` | 3 | 키 없이 `law search` | `details.sources_checked`의 위치 하나에 키를 둔다. `bill`은 열린국회정보 키다 |
| `not_found` | 4 | `ruling get --id 999999999999999999` | 검색으로 문서를 다시 찾는다 |
| `ambiguous`, `lookup_incomplete` | 5 | 확인하지 않음(테스트로만 확인) | 4번 절차대로 후보에서 고르지 않고 좁힌다. 후보가 없으면 `search`로 직접 찾는다 |
| `type_mismatch` | 5 | `ruling get`으로 심판청구 | 추천된 다른 그룹 명령을 5번 절차대로 확인하고 실행한다 |
| `source_auth` | 6 | #2 조사 때 IP 등록 전 실측 | 키와 IP 등록을 확인한다. 둘 중 무엇인지는 응답으로 구별할 수 없다. `bill`은 `details.source_result`(`ERROR-290` 등)로 키가 유효한지 확인한다 |
| `source_error`, `source_format` | 7 | 확인하지 않음 | 잠시 뒤 다시 실행한다. `bill`의 `source_result`가 `ERROR-337`이면 그날 호출 한도를 넘은 것이므로 다음 날 실행한다. `law` 명령에서 계속되면 2절대로 현행법령 JSON 목록·본문이 신청되어 있는지 확인한다. 그래도 계속되면 원천 형식이 바뀐 것일 수 있으니 이슈로 알린다 |
| `network` | 8 | 확인하지 않음 | 잠시 뒤 다시 실행한다. `budget_exceeded`면 한 실행의 요청 한도(30회, 60초)를 다 쓴 것이다 |

## 7. 확인하지 못한 것

- `ambiguous`, `lookup_incomplete`, `source_error`, `source_format`, `network`, `unsupported`는 이번에 실제 원천으로 재현하지 않았다. 자동 테스트로만 확인했다.
- 이 가이드의 실측은 macOS에서만 했다. Windows와 Linux는 CI(GitHub Actions)의 자동 테스트와 실행 확인만 거쳤다.
- 배포 실행 파일로 설치하는 절차는 README의 "배포 파일로 설치"에 있다(#14). 이 가이드의 실측은 소스 설치로 했다.
- 국세법령정보시스템이 원문 화면(`url`)을 브라우저에서 보여 주는지는 확인하지 않았다.
