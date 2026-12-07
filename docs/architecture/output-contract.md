# taxsift-ingest 출력 계약

이 문서는 이슈 #4의 결과다. `taxsift-ingest`가 stdout과 stderr에 쓰는 JSON의 필드, 필수 여부, null의 의미, 종료 코드를 정한다. 명령 문법과 오류가 생기는 조건은 [CLI 명세](cli-spec.md)(#3)가 정하고, 이 문서는 그 결과를 어떻게 표현하는지 정한다.

- 스키마: [`schemas/output.schema.json`](schemas/output.schema.json) (JSON Schema 2020-12)
- 예시: [`output-examples/`](output-examples/) (12절)
- 원천 값의 근거: [국세법령정보시스템 조사](source-interface.md)(#1), [국가법령정보 조사](law-interface.md)(#2)

## 1. 원칙

- 에이전트는 출력 하나만 보고 성공, 빈 결과, 판단이 필요한 결과, 실패를 구분할 수 있어야 한다. 모든 출력의 최상위 `kind`가 그 구분을 맡는다.
- 원천의 식별자와 번호는 문자열로 보존한다. 앞의 0을 지우거나 숫자로 바꾸지 않는다.
- 원천 값을 정규화할 때는 원천 값도 함께 둔다. 정규화에 실패하면 정규화 값을 `null`로 두고 원천 값은 그대로 둔다.
- 값이 없거나 확인하지 못한 경우는 `null`로 표시하고, 빈 문자열이나 0으로 대신하지 않는다. 필드마다 `null`의 의미를 표에 적었다.
- 본문을 고쳐 쓰거나 요약하지 않는다. HTML을 텍스트로 바꿀 때도 줄바꿈과 공백만 정리한다(5절).

## 2. 공통 구조

### 출력 스트림

| 상황 | stdout | stderr | 종료 코드 |
|---|---|---|---|
| 성공(빈 결과 포함) | 성공 JSON 1개 | 비어 있음 | 0 |
| 실패 | 비어 있음 | 오류 JSON 1개(`kind`=`error`) | 9절 |

- JSON은 한 줄로 쓰고 끝에 줄바꿈 하나를 붙인다. `output-examples/`의 예시는 읽기 쉽게 들여쓰기를 했지만, 실제 출력은 한 줄이다.
- 인코딩은 UTF-8이다. 한글은 `\uXXXX`로 바꾸지 않고 그대로 쓴다.
- `--format text`의 출력은 사람이 읽는 형식이고 이 계약의 대상이 아니다. 종료 코드는 같다.

### 최상위 필드

| 필드 | 타입 | 필수 | 의미 |
|---|---|---|---|
| `schema_version` | 문자열 | 예 | 이 계약의 버전. 지금은 `"1.10"`이다(11절) |
| `kind` | 문자열 | 예 | `search_result`, `document`, `law_search_result`, `law_document`, `law_article`, `law_version_list`, `case_search_result`, `case_document`, `capabilities`, `cache_result`, `error` 중 하나. 1.8부터 `bill_search_result`, `bill_document`(7절 "의안", #74 예정) |
| `source` | 문자열 | `capabilities`·`cache_result`·`error` 제외 필수 | `taxlaw.nts.go.kr` 또는 `law.go.kr`. 1.8부터 `open.assembly.go.kr`(`bill`) |
| `request` | 객체 | `capabilities`·`cache_result`·`error` 제외 필수 | 실제로 실행한 요청. 기본값을 채우고 입력을 정규화한 값이다. 에이전트는 이 값으로 다음 페이지나 이어 읽기 명령을 만든다 |
| `retrieved_at` | 문자열 | `capabilities`·`cache_result`·`error` 제외 필수 | 출력에 쓴 원천 자료를 원천에서 실제로 받은 가장 이른 시각. UTC, `YYYY-MM-DDThh:mm:ssZ`. 캐시에서 읽었으면 지금이 아니라 그 항목을 처음 받은 시각이다(아래 "진단 정보") |
| `diagnostics` | 객체 | 아니오(1.2에서 추가) | 이번 실행의 요청 수·재시도 수·캐시 사용·소요 시간. 성공과 오류를 포함해 모든 JSON 출력에 들어간다(아래 "진단 정보") |

### 날짜와 시각

| 형태 | 구조 | 예 |
|---|---|---|
| 날짜 | `{"value": "YYYY-MM-DD" 또는 null, "raw": 원천 문자열}` | `{"value": "2026-10-29", "raw": "20261029000000"}` |
| 원천 시각 | `{"value": "YYYY-MM-DDThh:mm:ss" 또는 null, "raw": 원천 문자열}` | `{"value": "2026-10-29T13:41:35", "raw": "20261029134135"}` |

- `value`가 `null`이면 원천 값을 날짜로 해석하지 못한 것이다. `raw`는 항상 원천 값 그대로다.
- 원천 시각에는 시간대를 붙이지 않는다. 원천이 한국 시간으로 보이지만 확인하지 못했다.
- 국세 자료의 생산일자(`DCM_RGT_DTM`, `ntstDcmRgtDt`)와 등록일시(`frsRgtDtm`)는 다른 필드로 둔다(#1 5·6절).

### 문자열 정리

- 국세 검색 응답의 강조 표시 `<!HS>`, `<!HE>`는 지운다(#1 5·7절). 그 밖의 글자는 바꾸지 않는다.
- 문자열 앞뒤 공백은 지운다(#2 7절의 `"① "`처럼 원천이 붙여 보내는 공백).
- 응답 안의 `OC` 값과 입력자 내부 식별값(`INPT_OPTR_*`, `*UserId`)은 어떤 필드에도 넣지 않는다.

### 진단 정보 (`diagnostics`)

1.2부터 CLI는 JSON을 내보내는 모든 출력(성공, `capabilities`, `cache_result`, `error`, 인자 오류 포함)의 마지막 최상위 키로 `diagnostics`를 쓴다. 에이전트는 이 값으로 결과가 캐시에서 왔는지, 재시도가 있었는지, 얼마나 걸렸는지 알 수 있다. 1.0·1.1 출력에는 없으므로 스키마는 선택으로 둔다.

| 필드 | 타입 | 의미 |
|---|---|---|
| `requests` | 정수(0 이상) | 이번 실행이 원천에 보낸 네트워크 시도 수. 재시도를 포함하고, 캐시에서 읽은 것은 세지 않는다 |
| `retries` | 정수(0 이상) | `requests` 가운데 재시도인 시도 수 |
| `cache` | 문자열 | 캐시 사용 상태. 아래 표 |
| `elapsed_ms` | 정수(0 이상) | 실행 전체의 경과 시간(밀리초) |

네 키는 모두 필수이고, 다른 키는 넣지 않는다.

"원천 읽기"는 국세법령정보시스템 `action.do` 요청 하나, 법령 `lawSearch.do`·`lawService.do` 호출 하나, 또는 열린국회정보 Open API 호출 하나(1.8)다. 법령 `--as-of`는 읽기 여러 개가 필요하다. 캐시는 국세법령정보시스템 읽기에만 쓴다. 법령과 `case`(1.7), `bill`(1.8)은 인증키를 쓰는 원천이라 캐시하지 않는다(cli-spec.md 12절).

| `cache` | 뜻 |
|---|---|
| `hit` | 이번 실행의 모든 원천 읽기를 캐시가 채웠다 |
| `miss` | 모든 원천 읽기가 네트워크로 갔다(가능하면 캐시에 저장했다) |
| `partial` | 일부는 캐시에서, 일부는 네트워크로 읽었다 |
| `bypass` | `--no-cache`를 줬다. 캐시 읽기를 건너뛰고 새로 받은 결과는 캐시에 쓴다 |
| `unavailable` | 캐시 파일을 열거나 쓸 수 없었다(잠금 대기 시간 초과 같은 캐시 오류 포함). 명령은 캐시 없이, 또는 일부만 캐시를 쓰며 실행됐다 |
| `none` | 캐시를 거치는 읽기가 없었다. 원천 읽기가 아예 없었거나(`capabilities`, `cache clear`, 인자 오류, 첫 읽기 전의 설정 오류), 캐시하지 않는 법령·`case`·`bill`만 읽었다(`requests`는 1 이상일 수 있다) |

- 여러 값이 겹치면 `bypass` > `unavailable` > `partial`·`hit`·`miss` > `none` 순으로 정한다.
- 읽기가 없는 출력에서도 `diagnostics`를 생략하지 않고 `requests` 0, `retries` 0, `cache` `none`으로 쓴다. 필드가 있느냐 없느냐로 경우를 가를 필요가 없고, 에이전트가 모든 출력에서 같은 위치를 읽을 수 있기 때문이다.
- `--format text` 출력에는 `diagnostics`가 없다.
- `retrieved_at`은 출력에 쓴 원천 자료를 실제로 받은 시각 가운데 가장 이른 값이다. 캐시에서 읽었으면 그 항목을 저장한 시각(처음 받은 때), 네트워크로 읽었으면 성공한 시도를 보낸 시각(요청 간격·재시도 대기 뒤)이고, 읽기가 여럿이면 가장 이른 값이다. 따라서 캐시 적중은 "지금"을 보여 주지 않으며, 적중 여부는 `diagnostics.cache`로 본다. 자료가 얼마나 오래됐는지는 `retrieved_at`으로 판단한다.

## 3. 국세 검색 (`kind`=`search_result`)

`ruling search`, `precedent search`의 출력이다.

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `request.group` | `ruling`, `precedent` | 아님 | 명령 그룹 |
| `request.type` | 자료 유형 값 | 아님 | `--type` |
| `request.query`, `page`, `limit` | | 아님 | 입력과 기본값. `query`는 앞뒤 공백을 지운 값 |
| `request.sort` | `produced-desc`, `produced-asc`, `registered-desc`, `registered-asc` | 아님 | `--sort`. 기본 `produced-desc` |
| `request.from`, `request.to` | `YYYY-MM-DD` | 지정하지 않음 | `--from`, `--to` |
| `request.date_field` | `produced`, `registered` | 아님 | `--date-field`. `from`·`to`가 걸리는 날짜. 안 주면 `produced` |
| `request.exclude` | 문자열 배열(최대 10개, 값마다 1~50자) | 아님. 없으면 `[]` | `--exclude`. 앞뒤 공백을 지우고 같은 값은 처음 것만 남긴 값, 준 순서 |
| `request.tax` | 세목 이름 배열 | 아님. 없으면 `[]` | `--tax`. 15개 이름(국세기본, 국세징수, 법인세, 종합소득세, 부가가치세, 양도소득세, 상속증여세, 조세특례, 국제조세, 종합부동산세, 원천세, 소비세, 주세, 교육세, 기타), 같은 값은 처음 것만. 여럿이면 합집합(OR) |
| `pagination` | 객체 | 아님 | 6절 |
| `items[]` | 배열 | 아님. 결과가 없으면 `[]` | `body[].dcm` |
| `attribution` | `"국세청 국세법령정보시스템"` | 아님 | 항상 같은 값. 1.9부터. 아래 설명 |

`items[]`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `id` | 숫자 문자열 | 아님 | `DOC_ID`. `get --id`에 그대로 넣는다 |
| `document_number` | 문자열 | 아님 | `NTST_DCM_DSCM_CNTN`, 강조 표시 제거 |
| `group`, `type` | 문자열 | 아님 | 원천 코드로 정한다 |
| `type_code` | 문자열 | 아님 | `NTST_DCM_CL_CD` (`02` 등) |
| `type_name` | 문자열 | 아님 | `LBL1_TTL` (`질의회신` 등) |
| `title` | 문자열 | 아님 | `TTL`, 강조 표시 제거 |
| `summary` | 문자열 | 원천에 요지가 없음 | `GIST_CNTN`, 강조 표시 제거 |
| `tax_category` | `{code, name}` | 원천에 세목이 없음 | `NTST_TLAW_CL_CD`, `NTST_TLAW_CL_NM` |
| `producing_org` | `{code, name}` | 원천에 출처기관이 없음 | 1.15부터. `NTST_DCM_SRCS_ORGN_CL_CD`. 이름은 4절 `document.producing_org`와 같은 코드표에서 찾는다 |
| `produced_date` | 날짜 | 아님 | `DCM_RGT_DTM` |
| `url` | 문자열 | 아님 | `https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=<id>`. 브라우저에서 본문이 보이는지는 확인하지 못했다(#1 6절) |
| `full_text_status` | `"not_fetched"` | 아님 | 검색은 상세를 조회하지 않는다는 표시. 본문은 `get`으로 받는다 |

- 검색 결과에는 등록일시를 넣지 않는다. 검색 응답의 `FRS_RGT_DTM`은 상세의 `frsRgtDtm`과 값이 달랐고, 상세와 같은 값을 가진 `DATE`는 의미를 확인하지 못했다(#1 5절, 이번에 `200000000000024072`로 다시 확인).
- 검색 결과의 유형은 `--type`으로 거른 유형과 같다.
- 최상위 `attribution`은 출처 표시다(#88). 국세청 저작권정책은 출처로 기관명과 누리집 URL을 표시하라고 적는다(source-interface.md 2절). 기관명은 이 값이고, 누리집 URL은 항목마다 `url`에 있다. 법령·의안 출력의 `attribution`과 같은 자리다.

## 4. 국세 상세 (`kind`=`document`)

`ruling get`, `precedent get`의 출력이다.

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `request.by` | `id`, `number` | 아님 | 쓴 옵션 |
| `request.id`, `request.number` | 문자열 | 쓰지 않은 쪽 | `--id`, `--number` |
| `request.max_chars`, `request.offset` | 정수 | 아님 | 입력과 기본값 |
| `request.related_offset`, `request.related_limit` | 정수 | 아님 | `--related-offset`(기본 0), `--related-limit`(기본 20)의 입력과 기본값. 1.4부터 |
| `document.id` | 숫자 문자열 | 아님 | `dcmDVO.ntstDcmId` |
| `document.document_number` | 문자열 | 아님 | `ntstDcmDscmCntn` |
| `document.group`, `type`, `type_code` | 문자열 | 아님 | `ntstDcmClCd` |
| `document.type_name` | 문자열 | 아님 | 유형 표(cli-spec.md 3절)의 이름 |
| `document.title` | 문자열 | 아님 | `ntstDcmTtl` |
| `document.summary` | 문자열 | 원천에 요지가 없음 | `ntstDcmGistCntn` |
| `document.conclusion` | `{status, text}` | 아님 | `ntstDcmCntn`. 아래 설명 |
| `document.tax_category` | `{code, name}` | 원천에 세목이 없음 | `ntstTlawClCd`. 이름은 세목 코드표에서 찾고, 없으면 `name`이 `null` |
| `document.decision_type_code` | 문자열 | 원천에 값이 없음 | `ntstDcmDcsClCd`. 해석례는 `ZZ` |
| `document.decision_type_name` | 문자열 | 코드가 없거나 코드표에 없음 | 결정구분 코드의 이름(공통코드 19375. 예: `05` 기각, `10` 국승, `ZZ` 해당없음). 1.3부터 |
| `document.instance` | `{code, name}` | 원천에 값이 없음 | `ntstDcmIntcClCd` 심급구분(공통코드 19374. 예: `05` 1심, `06` 2심, `ZZ` 해당없음). 이름이 코드표에 없으면 `name`이 `null`. 1.3부터 |
| `document.producing_org` | `{code, name}` | 원천에 값이 없음 | `ntstDcmSrcsOrgnClCd`. 이름은 국세법령문서출처기관구분코드(공통코드 19425, source-interface.md 4절)에서 찾는다: `01` 국세청, `02` 기획재정부, `03` 법제처, `04` 조세심판원, `05` 감사원, `06` 재정경제부, `51` 지방법원, `52` 행정법원, `53` 고등법원, `54` 대법원, `55` 헌법재판소, `99` 기타, `ZZ` 해당없음. 표에 없는 코드는 `name`이 `null`. 1.14까지는 실측 문서로 확인한 `01`·`04`·`52`만 이름을 넣었다 |
| `document.produced_date` | 날짜 | 아님 | `ntstDcmRgtDt` |
| `document.registered_at` | 원천 시각 | 원천에 값이 없음 | `frsRgtDtm` |
| `document.related_laws[]` | `{name}` 배열 | 아님. 없으면 `[]` | `dcmRltnStttList[].ntstTextNm` |
| `document.related_documents` | 객체 | 아님 | `trilPsagList`. 아래 설명 |
| `document.attachments` | 항상 `null` | 1.0에서는 항상 null | 첨부 정보를 해석하지 않는다는 뜻. "첨부 없음"이 아니다 |
| `document.full_text` | 객체 | 아님 | 5절 |
| `document.url` | 문자열 | 아님 | 3절과 같은 형식 |
| `attribution` | `"국세청 국세법령정보시스템"` | 아님 | 3절과 같다. 1.9부터 |

`conclusion.status`:

| 값 | 뜻 | `text` |
|---|---|---|
| `provided` | 회신·결정 요약 문장이 있다 | 문장 |
| `notice_only` | 원천이 "판결 내용은 붙임과 같습니다.", "결정내용은 붙임과 같습니다."처럼 안내 문장만 줬다. 실제 내용은 `full_text`에 있다 | 안내 문장 |
| `not_provided` | 원천에 값이 없다 | `null` |

`notice_only`는 구현이 관리하는 안내 문장 목록과 정확히 같을 때만 쓴다. 목록은 판례(#1)와 심사청구(2026-11-21, #12)에서 본 두 문장이다. 심판청구는 주문(예: "심판청구를 기각한다.")을 주므로 `provided`다.

`related_documents`는 관련 문서 목록이다. 한 문서에 1,826건까지 왔다(심사청구 `심사-양도-2025-0010`, 2026-11-21·2026-11-23). 원천은 상세 응답 한 번에 목록 전체를 주고, 목록만 따로 받는 요청은 없다(source-interface.md 6절). 그래서 출력에는 `--related-offset`번째부터 `--related-limit`건(기본 20건, 최대 1,000건)만 넣는다. 항목에는 1.3부터 심급구분 `instance`(`{code, name}` 또는 `null`)가 있다.

| 필드 | 뜻 |
|---|---|
| `total` | 원천이 준 전체 건수 |
| `offset` | 이번 출력이 시작한 위치. `request.related_offset`과 같다. 1.4부터 |
| `returned` | `items`의 건수. 1.4부터 |
| `truncated` | 이번 쪽 뒤에 남은 항목이 있으면 `true`. 1.3까지의 정의("`total`이 20보다 크면 `true`")와 기본값(`offset` 0, `related_limit` 20)에서 같은 값이다 |
| `next_offset` | 다음 쪽을 받을 때 `--related-offset`에 줄 값. `truncated`가 `false`이면 `null`. 1.4부터 |
| `items[]` | `{id, document_number, produced_date, instance}` 최대 `related_limit`건. 원천 순서 그대로. `instance`는 1.3부터 |

- 에이전트는 `truncated`가 `true`이면 같은 명령에 `--related-offset <next_offset>`을 붙여 다음 쪽을 받는다. 같은 문서의 상세 응답은 캐시 TTL(7일, cli-spec.md 12절) 안에서 캐시에서 채우므로 원천에 다시 요청하지 않는다.
- 0보다 큰 `--related-offset`이 `total` 이상이면 `invalid_argument`다(`details.argument`는 `--related-offset`). 본문 `--offset`과 같은 규칙이다.
- 쪽 안의 행만 해석한다. 쪽 밖의 행에 형식 오류가 있어도 이번 출력에는 영향이 없다.

첨부 파일은 1.0에서 다루지 않는다. 확인한 상세 응답 2건(`detail-advance-ruling` 표본과 2026-11-17에 조회한 `200000000000024072`)에서 첨부 필드(`fleDVOList`)는 모두 `null`이었고, 첨부만 있는 문서는 보지 못했다. 그런 문서가 본문 HTML을 주지 않으면 `full_text.status`가 `not_provided`로 나온다. 첨부 구조를 확인하면 `attachments`를 배열로 바꾸는 minor 버전을 낸다(11절).

### 국세청 행정규칙 (`admin_rule_search_result`, `admin_rule_document`, 1.13)

`admrule search`, `admrule get`의 출력이다(#106, cli-spec.md 7절 "국세청 행정규칙"). 1.13에서 더했다. 두 `kind` 모두 `source`는 `taxlaw.nts.go.kr`이고 최상위 `attribution`(`"국세청 국세법령정보시스템"`)을 항상 담는다.

`admin_rule_search_result`:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `request` | `{type, query, page, limit}` | 아님 | 입력과 기본값. `type`은 `notice`, `directive`. `query`는 앞뒤 공백을 지운 값 |
| `pagination` | 객체 | 아님 | 6절. `total`은 `recordCount` |
| `items[]` | `admin_rule_item` 배열 | 아님. 결과가 없으면 `[]` | `notcFeldDVOList[]`, 원천 순서 |

`admin_rule_item`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `id` | 숫자 문자열 | 아님 | `ntarBscId`. `admrule get --id`에 그대로 넣는다 |
| `type` | `notice`, `directive` | 아님 | `ntarClCd` (`01`, `03`) |
| `name` | 문자열 | 아님 | `ntarNm`, 앞뒤 공백 제거 |
| `issued_date` | 날짜 | 아님 | `ntarPmgDt`. 그 규칙의 최근 발령일로 보인다(간편장부 고시는 연혁의 최신 판과 같은 20240719) |
| `department` | 문자열 | 원천에 값이 없음 | `ntstJrsdDnoNm`(예: `국세청(소득세과)`) |
| `subject` | `{code, name}` | 원천에 값이 없음 | `ntstSjtClCd`, `ntstSjtClNm` |

`admin_rule_document`:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `request` | `{type, id, version, max_chars, offset}` | 아님(`version`은 주지 않으면 `null`) | 입력과 기본값 |
| `rule` | `{id, type, name}` | 아님 | `id`·`type`은 요청 값, `name`은 상세 첫 행의 `ntarNm` |
| `version` | `admin_rule_version` | 아님 | 고른 판. `--version`이 없으면 최신 발령 판(cli-spec.md 7절) |
| `versions[]` | `admin_rule_version` 배열 | 아님 | 연혁 `ntarHsryInqrCtlDVOList[]`, 원천 순서(발령일 내림차순이었다) |
| `full_text` | 객체 | 아님 | 5절. 상세 행의 `ntarTextCntn`을 이은 본문 |
| `file_id` | 숫자 문자열 | 원천에 값이 없음 | 상세 첫 행의 `fleId`. 첨부 파일의 원천 ID다. 내려받는 경로는 확인하지 못했다 |
| `url` | 문자열 | 아님 | 유형의 목록 화면(`https://taxlaw.nts.go.kr/st/USESTF001M.do` 고시, `.../USESTG001M.do` 훈령). 문서 화면 주소는 팝업이라 확인하지 못했다 |

`admin_rule_version`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `id` | 숫자 문자열 | 아님 | `ntarBrkdId`. `admrule get --version`에 넣는다 |
| `issued_date` | 날짜 | 아님 | `ntarPmgDt` |
| `issue_no` | 문자열 | 원천에 값이 없음 | `ntarPmgNo`. 앞의 0 보존 |
| `effective_date` | 날짜 | 원천에 값이 없음 | `ntarEnfrDt`. 최신 판은 비어 왔다 |

- 시행 중인 판인지는 담지 않는다. `ntarEnfrCl`이 모든 판에서 `N`이라 뜻을 확인하지 못했다(source-interface.md 12절).
- 본문이 없고 첨부 파일만 있는 규칙(실측: 간편장부 고시)은 `full_text.status`가 `not_provided`이고 `file_id`가 있다.
- 연혁이 비면 `not_found`(`target` `admin_rule`, 선택 키 `id`), `--version`이 연혁에 없으면 `not_found`(`target` `version`, 선택 키 `id`, `version_id`)다(8절).
- 근거 법령은 담지 않는다. 원천 상세에 없다. 법률 조문에서 위임 행정규칙 이름을 찾는 방법은 7절 `law_delegation`의 `admin_rules`다.

## 5. 본문 (`full_text`)

국세 상세와 법령 전문이 같은 구조를 쓴다.

| 필드 | 타입 | 뜻 |
|---|---|---|
| `status` | `provided`, `not_provided` | 원천이 본문을 줬는지 |
| `format` | `"text"` | 본문 형식. 1.0에서는 텍스트만 |
| `text` | 문자열 또는 null | `offset`부터 `max_chars`자까지의 본문. `not_provided`이면 `null` |
| `offset` | 정수 | 이번 출력이 시작한 글자 위치. `request.offset`과 같다 |
| `returned_chars` | 정수 | `text`의 글자 수 |
| `total_chars` | 정수 또는 null | 전체 본문 글자 수. `not_provided`이면 `null` |
| `truncated` | 불리언 | 뒤에 남은 본문이 있으면 `true` |
| `next_offset` | 정수 또는 null | 이어 읽을 때 `--offset`에 줄 값. `truncated`가 `false`이면 `null` |

- 글자는 Unicode 문자(코드 포인트) 단위로 센다.
- 에이전트는 `truncated`가 `true`이면 같은 명령에 `--offset <next_offset>`을 붙여 이어 읽는다.
- 본문이 빈 문자열이면 `status`는 `provided`, `total_chars`는 0이다. 원천이 본문 자체를 주지 않았을 때만 `not_provided`다.

### 국세 본문의 텍스트 변환

원천 본문은 `dcmHwpEditorDVOList[]`에서 `dcmFleTy`가 `html`인 항목의 HTML이다(#1 6절). 다음 규칙으로 텍스트로 바꾼다.

1. `script`, `style` 요소를 지운다.
2. 블록 요소(`p`, `div`, `br`, `li`, `tr`, `td`, `th`, `table`, 제목 요소)의 경계에서 줄을 바꾼다.
3. 태그를 지우고 HTML 엔티티를 글자로 바꾼다. `&nbsp;`는 공백이 된다. HTML에서 내용이 글자인 요소(`title`, `textarea`, `xmp`, `iframe`, `noembed`, `noframes`, `noscript`, `plaintext`) 안의 태그 모양 글자는 지우지 않는다.
4. 줄마다 앞뒤 공백을 지우고, 빈 줄을 지운다.

표는 칸마다 한 줄이 되어 행·열 구조가 사라진다. 이 손실은 1.0에서 받아들인다. 원문 HTML 출력은 예정 옵션으로 남긴다(13절). 질의회신 `서면-2025-법규재산-4289`의 본문 HTML은 111,277바이트였고, 위 규칙으로 바꾸면 2,511자였다(2026-11-17 조회, 2026-11-18 #7 구현으로 다시 확인).

본문 HTML이 1 MiB를 넘으면 변환하지 않고 `source_format`(`unexpected_structure`)으로 끝낸다. HTML 파서가 일부 입력(속성이 아주 많은 태그)에서 입력 크기의 제곱에 비례하는 시간을 쓰기 때문이다. 실측한 본문은 111KB 이하였다.

### 법령 본문의 텍스트 변환

`조문.조문단위[]` 순서대로 `조문내용`, `항내용`, `호내용`, `목내용`을 한 줄씩 잇는다. 장·절 제목 행(`조문여부`=`전문`)도 포함한다. `항`·`호`·`목`이 배열, 객체, 없음 중 어느 형태로 와도 같은 순서로 처리한다(#2 6절). 부칙, 개정문, 제개정이유는 본문에 넣지 않는다. 1.6부터 `law get --include`로 요청하면 7절의 별도 필드로 낸다.

## 6. 페이지 (`pagination`)

| 필드 | 타입 | 뜻 |
|---|---|---|
| `page` | 정수 | 이번 페이지 번호 |
| `limit` | 정수 | 이번 요청의 페이지 크기 |
| `returned` | 정수 | `items`의 실제 건수 |
| `total` | 정수 또는 null | 원천이 알려 준 전체 건수. 원천이 주지 않았으면 `null` |
| `has_more` | 불리언 또는 null | 이 페이지 뒤에 결과가 더 있는지. 알 수 없으면 `null` |
| `next_page` | 정수 또는 null | 다음에 요청할 페이지 번호. 더 없거나, 페이지 상한(1,000)을 넘거나, 알 수 없으면 `null` |

- 국세 검색의 `total`은 `top[0].categoryMap.SUB_ID_CATEGORY`에서 `--type`의 코드(`001_<코드>`) 행의 `count`다(#1 5절). 그 행이 없으면 `null`이다. 다만 결과가 0건이고 목록 자체가 비어 있으면 0이다(#1 5절의 빈 결과).
- 법령 검색의 `total`은 `LawSearch.totalCnt`다(#2 5절).
- 의안 검색(`bill_search_result`, 1.8)의 `total`은 `ALLBILLV2`의 `head[0].list_total_count`다. 결과 없음(최상위 `RESULT.CODE` `INFO-200`)이면 0이다. `has_more`·`next_page`는 아래 규칙을 따른다.
- `has_more`는 `total`을 알면 `page × limit < total`이다. `total`이 `null`이면 `returned`가 `limit`보다 작을 때 `false`, 같을 때 `null`(알 수 없음)이다.
- `next_page`는 `has_more`가 `false`가 아니고 `page + 1`이 1,000 이하일 때 `page + 1`이다. `has_more`가 `null`이면 그 페이지는 비어 있을 수 있다.
- `has_more`가 `true`인데 `next_page`가 `null`이면 페이지 상한(cli-spec.md 5절의 `--page` 최댓값)에 걸린 것이다. 더 넘기지 말고 검색어나 날짜 범위를 좁힌다.
- 국세 검색은 한 쪽 안에서 `DOC_ID`가 같은 행을 처음 나온 것만 남긴다. `items`와 `returned`는 남은 행 수다. 위의 `has_more`·`next_page` 규칙에서 `returned` 대신 **원천이 보낸 행 수**를 쓴다(`total`이 `null`일 때). 중복을 뺀 수로 정하면 원천이 쪽을 가득 채웠는데도 끝난 것으로 보기 때문이다. 그래서 `returned`가 `limit`보다 작아도 `has_more`가 `null`이고 `next_page`가 있을 수 있다. 원천이 `limit`보다 많은 행을 보내면 `source_format` 오류다. 서로 다른 쪽에 같은 문서가 나오는 것은 쪽마다 따로 요청하므로 알 수 없다. 이어 읽는 쪽이 `id`로 거른다.
- 다음 페이지는 같은 `limit`으로 요청해야 이어진다(cli-spec.md 5절). `request.limit`을 그대로 쓴다.

## 7. 법령

### 법령 정보 (`law_version`)

`law_search_result.items[]`, `law_document.law`, `law_article.law`, `law_version_list.items[]`가 같은 구조를 쓴다.

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `law_id` | 6자리 숫자 문자열 | 아님 | `법령ID` |
| `law_serial_no` | 숫자 문자열 | 아님 | `법령일련번호`(MST). 공포본 하나 |
| `law_key` | 19자리 숫자 문자열 | 검색 결과(원천이 주지 않음) | `법령키` |
| `name` | 문자열 | 아님 | `법령명한글`, `법령명_한글` |
| `short_name` | 문자열 | 약칭 없음(원천의 빈 문자열) | `법령약칭명`, `법령명약칭` |
| `law_kind` | 문자열 | 아님 | `법령구분명`, `법종구분.content` |
| `promulgation_date` | 날짜 | 아님 | `공포일자` |
| `promulgation_no` | 문자열 | 아님 | `공포번호`. 앞의 0 보존 |
| `effective_date` | 날짜 | 아님 | 이 시행본의 `시행일자` |
| `revision_type` | 문자열 | 원천에 값이 없음 | `제개정구분명`, `제개정구분` |
| `status` | `현행`, `연혁`, `시행예정` | 원천이 주지 않음(본문 응답) | `현행연혁코드` |
| `ministry` | `{code, name}` | 원천에 값이 없음 | `소관부처코드`·`소관부처명`, `소관부처` |

- 시행본 하나는 (`law_serial_no`, `effective_date`)로 가리킨다(#2 9절).
- 현행 법령의 `effective_date`는 `target=eflaw` 응답의 시행일자다. `target=law`의 시행일자는 공포본의 첫 시행일일 수 있어서 쓰지 않는다(#2 6절).
- 법령 출력에는 최상위 `attribution`(`"법제처 국가법령정보센터"`)을 항상 넣는다(#2 2절).

### 결과 종류

| `kind` | 명령 | 본문 필드 |
|---|---|---|
| `law_search_result` | `law search` | `pagination`, `items[]` (`law_version`) |
| `law_document` | `law get` | `law`, `full_text`(5절). 1.6부터 `supplementary_provisions`, `amendment_text`, `revision_reason` |
| `law_article` | `law article` | `law`, `article` |
| `law_version_list` | `law versions` | `total`, `items[]` (`law_version`). 1.5부터 |
| `law_article_history` | `law history` | `law`, `article`, `total`, `items[]`. 1.11부터 |
| `law_delegation` | `law delegation` | `law`, `available`, `articles[]`. 1.12부터 |

`law_version_list`는 법령ID 하나의 시행본 목록이다(#53). `request`는 `{law_id}`다.

- `items[]`는 원천(`lawSearch.do?target=eflaw&LID=&nw=1,2,3&sort=efdes`) 순서 그대로, 시행일자 내림차순이다. 연혁·현행·시행예정을 모두 담고 `status`로 구분한다. 원천이 세 값 밖의 `현행연혁코드`를 주면 `status`는 `null`이다(`law search`와 같다). 목록 응답이라 `law_key`는 `null`이다.
- 시행본 하나는 (`law_serial_no`, `effective_date`)로 가리킨다. 같은 공포본이 시행일만 다른 두 행으로 오면 두 항목이다(예시 `law-versions.json`). 같은 시행일자에 공포본이 둘 이상일 수도 있다.
- `total`은 `items`의 건수다. 받은 서로 다른 행 수가 원천 `totalCnt`와 정확히 같을 때만 출력하므로 원천 `totalCnt`와 같다. 끝까지 받지 못하거나 건수가 맞지 않으면 일부를 내지 않고 `source_format`(`unexpected_structure`)이다(cli-spec.md 8절). 법령ID가 없으면 `not_found`(`target` `law`)다.
- 페이지를 나누지 않는다. 실측한 상속세 및 증여세법(`001561`)은 95건이었다(2026-11-23).

`law_article_history`는 조문 하나의 변경 이력이다(#92, cli-spec.md 8절 `law history`). 1.11에서 더했다. `request`는 `{law_id, article}`다. `article`은 입력을 `제26조의2` 꼴로 정규화한 값이고 `article.label`과 같다(`--article 26의2`도 `제26조의2`). 입력을 그대로 두는 `law_article`의 `request.article`과 다르다. 최상위 `attribution`(`"법제처 국가법령정보센터"`)을 항상 넣는다.

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `law` | `{law_id, name}` | 아님 | 응답 최상위 `법령ID`, `법령명한글`. 이력 응답에는 `law_version`의 다른 값이 없어 이 둘만 둔다. `name`은 원천이 준 이름 그대로이고 지금 이름이 아닐 수 있다(개별소비세법 이력에 `특별소비세법`이 왔다) |
| `article` | `{number, branch, label, jo}` | 아님 | 요청한 조문. 뜻은 `law_article.article`의 같은 이름 필드와 같다 |
| `total` | 정수 | 아님 | `items`의 건수. `law_version_list`처럼 원천 `totalCnt`와 같을 때만 출력한다 |
| `items[]` | 배열 | 아님 | 아래 |

`items[]`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `effective_date` | 날짜 | 아님 | `조문정보.조문변경일`. 대개 이 조문이 바뀐 시행본의 시행일이다. 제정 행에는 공포일자가 온 예가 있다(cli-spec.md 8절) |
| `law_serial_no` | 숫자 문자열 | 아님 | `법령정보.법령일련번호`. `effective_date`와 짝을 이루는 원천 값이다. 이 쌍은 대개 시행본 하나를 가리키지만, 시행본 목록(`law versions`)에 없는 쌍이 올 수 있고(제정 행) CLI는 대조하지 않는다 |
| `change_reason` | 문자열 | 원천에 값이 없음 | `조문정보.변경사유` 원문(실측 값 `본조신설`, `조문변경`, `제정`). 조문을 삭제한 공포본의 행도 `조문변경`으로 온다 |
| `promulgation_date` | 날짜 | 아님 | `법령정보.공포일자` |
| `promulgation_no` | 문자열 | 아님 | `법령정보.공포번호`. 앞의 0 보존 |
| `revision_type` | 문자열 | 원천에 값이 없음 | `법령정보.제개정구분명`(`일부개정`, `타법개정` 등) |
| `law_effective_date` | 날짜 | 원천에 값이 없음 | `법령정보.시행일자`. 그 공포본의 시행일이다. 늦춰 시행한 조문이면 `effective_date`와 다르다(제26조의2 50행 가운데 12행) |
| `law_kind` | 문자열 | 원천에 값이 없음 | `법령정보.법령구분명` |
| `ministry` | `{code, name}` | 원천에 값이 없음 | `법령정보.소관부처코드`·`소관부처명` |

- `items[]`는 `effective_date`, `promulgation_date`, `promulgation_no`(숫자로 비교) 오름차순이다. 셋이 같으면 원천 순서를 지킨다. 원천 순서는 조문변경일 순서가 아니어서 정렬한다(cli-spec.md 8절).
- 같은 `effective_date`의 항목이 여럿일 수 있다(같은 날 시행된 공포본이 여럿, 제26조의2의 20210101은 3건). 합치지 않는다.
- `조문링크`는 어떤 필드에도 넣지 않는다.
- 개정 사건(공포본)은 (`promulgation_date`, `promulgation_no`)로 잇는다. 의안은 `bill_item.promulgation`의 공포일·공포번호와 대조한다.
- 시행예정 시행본의 행도 들어 있어 `effective_date`가 오늘보다 뒤일 수 있다(개별소비세법 제20조의 20280101). 시행 여부는 호출하는 쪽이 날짜로 판단한다.
- 이력이 0건이면 결과를 내지 않고 `not_found`다. 법령ID가 없으면 `target` `law`, 법령은 있고 조문이 없으면 `target` `article`이다(cli-spec.md 8절). 선택 키로 `law_id`, `article`을 넣는다.

`law_delegation`은 법률 조문이 위임한 시행령·시행규칙 조문, 곧 위임조문 3단비교다(#100, cli-spec.md 8절 `law delegation`). 1.12에서 더했다. `request`는 `{law_id, article, include}`다. `article`은 `law_article_history`처럼 `제20조` 꼴로 정규화한 값이고, `--article`이 없으면 `null`이다. `include`는 1.13부터 들어 있고 `--include`로 준 값(`admin-rules`)을 중복 없이 담는다. 주지 않았으면 `[]`다. 최상위 `attribution`(`"법제처 국가법령정보센터"`)을 항상 넣는다.

**현행만 담는다.** 원천이 현행 법률의 비교만 주므로 기준일을 받지 않고, 하위 조문은 현행 조문을 가리킨다(law-interface.md 15절).

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `law` | 객체(아래) | 아님 | `기본정보` |
| `available` | 불리언 | 아님 | `기본정보.삼단비교존재여부`. `Y`이면 `true`, `N`이면 `false` |
| `articles[]` | 배열 | 아님 | `위임조문삼단비교.법률조문[]`을 법률 조문마다 모은 것(아래). `available`이 `false`이면 `[]` |

`law`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `law_id` | 6자리 숫자 문자열 | 아님 | `법령ID` |
| `law_serial_no` | 숫자 문자열 | 아님 | `법령일련번호` |
| `name` | 문자열 | 아님 | `법령명` |
| `promulgation_date` | 날짜 | 아님 | `공포일자` |
| `promulgation_no` | 문자열 | 아님 | `공포번호`. 앞의 0 보존 |
| `effective_date` | 날짜 | 아님 | `시행일자`. 3단비교가 기준으로 삼은 시행일이고, 같은 공포본의 현행 시행본 시행일과 다를 수 있다(소득세법 실측: `20260101`, 현행법령 검색은 `20260701`) |
| `revision_type` | 문자열 | 원천에 값이 없음 | `제개정구분.content` |

`articles[]`의 항목:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `article` | `{number, branch, label, jo}` | 아님 | 법률 조문의 `조번호`·`조가지번호`. 뜻은 `law_article.article`의 같은 이름 필드와 같다 |
| `decrees[]` | 배열 | 아님 | 원천의 시행령 칸(`시행령조문`)에 온, 이 조문이 위임한 조문. 항목은 `{article, rules[]}`이고, `article`은 아래 `delegated_article`, `rules[]`는 그 조문이 위임한 시행규칙 칸(`시행규칙조문`)의 조문(`delegated_article`)이다. 시행령 칸에는 이름이 시행령이 아닌 대통령령(특례규정, 직제)과 다른 법률의 시행령도 온다. 시행규칙 칸(`rules[]`, `direct_rules[]`)에도 다른 법률의 시행규칙이 온다(law-interface.md 15절 "다른 법률 실측 (#105)"). 법령은 `law_name`으로 가린다 |
| `direct_rules[]` | 배열 | 아님 | 시행령 조문 없이 온 시행규칙 조문(`delegated_article`). 법률이 시행규칙에 직접 위임한 조문으로 보인다 |
| `admin_rules` | `delegated_admin_rule` 배열 | `include`에 `admin-rules`가 없음 | 인용조문 3단비교(`knd=1`)의 `위임행정규칙목록`(#106). 1.13부터. 위임 행정규칙이 없는 조문은 `[]` |

`delegated_article`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `law_id` | 6자리 숫자 문자열 | 이름이 정확히 같은 현행 법령이 1건이 아님 | 원천에 없다. `law_name`으로 현행법령을 검색해 찾는다(cli-spec.md 8절) |
| `law_name` | 문자열 | 아님 | `시행령조문.법령명`, `시행규칙조문.법령명`. 시행령 조문의 법령명이 빈 문자열이면 바로 앞 행과 같은 시행령 조문이고, 그 조문에 정한 법령명을 쓴다(빈 행이 이어져도 같은 값이다. 실측: 소득세법 제12조 → 시행령 제12조 4행). 시행규칙 조문의 빈 법령명은 받지 않는다(cli-spec.md 8절) |
| `number` | 정수 | 아님 | `조번호` |
| `branch` | 정수 | 가지 번호 없음(`00`) | `조가지번호` |
| `label` | 문자열 | 아님 | `제15조의4`처럼 만든 표시 |
| `jo` | 6자리 문자열 | 아님 | `조번호`와 `조가지번호`를 이은 값 |

- `articles[]`는 원천 순서다. 같은 조문은 처음 나온 자리에 한 번만 두고, `decrees[]`, `rules[]`, `direct_rules[]`도 처음 나온 순서로 같은 조문을 한 번만 둔다. 위임한 조문이 없는 법률 조문도 빈 배열로 넣는다(`--article`이 없을 때).
- `--article`이 있으면 `articles[]`는 그 조문 1건이다. 원천에 그 조문이 없으면 결과를 내지 않고 `not_found`(`target` `article`, 선택 키 `law_id`, `article`)다. `available`이 `false`이면 조문을 확인하지 않고 `[]`다.
- `law_name`은 법률마다 다를 수 있다. 법인세법의 비교에 `소득세법 시행령` 조문이 1행 있었다(law-interface.md 15절).
- 하위 조문을 읽으려면 `law article --law-id <law_id> --article <label>`을 부른다. `law_id`가 `null`이면 `law search <law_name>`으로 찾는다.
- 원천의 장·절·관 제목, 하위 조문 제목, `위임3단비교상세링크`는 어떤 필드에도 넣지 않는다.

`delegated_admin_rule`의 필드(1.13):

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `name` | 문자열 | 아님 | `위임행정규칙명` 그대로 |
| `number` | 정수 | 아님 | `위임행정규칙조번호` |
| `branch` | 정수 | 가지 번호 없음(`00`) | `위임행정규칙조가지번호` |
| `label` | 문자열 | 아님 | `제208조`처럼 만든 표시 |

- 조번호가 어느 법령(법률, 시행령, 시행규칙)의 조문인지는 원천이 밝히지 않는다. 그래서 `law_id`를 두지 않는다(cli-spec.md 8절).
- 규칙 ID가 없다. 국세청 고시·훈령은 `admrule search <name> --type <notice|directive>`로 찾고 `name`이 같은 항목을 고른다(4절 "국세청 행정규칙"). 다른 기관의 규칙은 찾지 못한다. 소득세법 23개 가운데 이름이 정확히 같은 고시·훈령은 9개였다(source-interface.md 12절).
- 같은 법률 조문 안에서 같은 (`name`, `number`, `branch`)는 처음 나온 자리에 한 번만 둔다.

`law_document`의 `request`는 `{law_id, as_of, max_chars, offset, include}`다. `include`는 1.6부터 들어 있고, `--include`로 준 값을 중복 없이 `supplementary-provisions`, `amendment-text`, `revision-reason` 순서로 담는다. 주지 않았으면 `[]`다.

1.6부터 `law_document`에 다음 세 필드가 항상 들어 있다(#52). `include`에 든 항목만 객체이고, 요청하지 않은 항목은 `null`이다. 요청하지 않은 항목은 원천 값을 해석하지 않으므로, 그 값의 형식이 달라도 오류가 나지 않는다.

| 필드 | 원천 | 값 |
|---|---|---|
| `supplementary_provisions` | `부칙.부칙단위[]` | `{status, items[]}`. `items[]`는 원천 순서 그대로의 부칙 단위다 |
| `amendment_text` | `개정문.개정문내용` | `{status, text}` |
| `revision_reason` | `제개정이유.제개정이유내용` | `{status, text}` |

`supplementary_provisions.items[]`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `key` | 문자열 | 아님 | `부칙키` |
| `promulgation_date` | 날짜 | 아님 | `부칙공포일자` |
| `promulgation_no` | 문자열 | 아님 | `부칙공포번호`. 앞의 0 보존 |
| `text` | 문자열 | 아님 | `부칙내용`을 아래 규칙으로 이은 값 |

- 줄 규칙: `부칙내용`, `개정문내용`, `제개정이유내용`은 문자열이거나 문자열을 몇 겹이든 담은 배열이다. 문자열 안의 줄바꿈도 줄 경계로 본다. 줄마다 앞뒤 공백을 지우고 빈 줄을 뺀 뒤 `\n`으로 잇는다. 실측한 두 응답에는 줄바꿈이 든 문자열이 없었다.
- `status`는 `provided` 또는 `not_provided`다. 원천에 항목이나 내용이 없거나 `null`이면, 부칙 단위가 하나도 없으면, 개정문·제개정이유가 빈 줄뿐이면 `not_provided`다. 이때 `items`는 `[]`, `text`는 `null`이다. `provided`이면 `items`는 1건 이상, `text`는 빈 문자열이 아니다.
- 요청한 항목의 형식이 다르면(객체가 아닌 `부칙`·`개정문`·`제개정이유`, 배열·객체가 아닌 `부칙단위`, 필드가 빠진 부칙 단위, 문자열·배열이 아닌 줄) 일부를 내지 않고 `source_format`(`unexpected_structure`)이다.
- 세 항목은 `--max-chars`·`--offset`으로 자르지 않고 모두 낸다. `full_text`만 그 두 인자를 따른다. 상속세 및 증여세법(`001561`) 현행본의 부칙은 63건, 합계 37,585자였고 개정문은 792자, 제개정이유는 1,188자였다(2026-11-23).
- 세 항목은 전문과 같은 응답에서 꺼낸다. 원천 요청은 늘지 않는다. `--as-of`이면 고른 시행본 응답의 값이다. 부칙은 원천이 그 응답에 담은 것을 모두 내고, 다른 법률의 부칙(예: `부칙(금융실명거래및비밀보장에관한법률)`)도 원천이 준 그대로 둔다. 실측에서 현행본(`276123`)의 부칙은 63건, 2023-01-01 시행본(`247439`)은 54건이었다. 개정문·제개정이유는 그 시행본의 공포본 것이었다. 현행본은 정부조직법 일부개정(법률 제21065호), 2023-01-01 시행본은 2022-12-31 공포 법률 제19195호의 것이었다(law-interface.md 6절).

`article`의 필드:

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `number` | 정수 | 아님 | `조문번호` |
| `branch` | 정수 | 가지 번호 없음 | `조문가지번호`(없으면 키가 없다, #2 7절) |
| `label` | 문자열 | 아님 | `제18조의2`처럼 만든 표시 |
| `jo` | 6자리 문자열 | 아님 | 요청한 `JO` |
| `title` | 문자열 | 원천에 제목이 없음 | `조문제목` |
| `effective_date` | 날짜 | 원천에 값이 없음 | `조문시행일자` |
| `text` | 문자열 | 아님 | 5절의 법령 텍스트 변환을 이 조문에만 적용한 값 |

`law article`의 조문 텍스트는 자르지 않는다. 표본의 제18조의2는 위 규칙으로 2,753자였다.

### 판례·헌재결정례 (`case`, 1.7)

`case search`와 `case get`의 출력이다(#60, cli-spec.md 8절 "판례·헌재결정례"). 1.7에서 `schema_version`을 올리고 스키마·예시·변경 기록을 더했다. `source`는 `law.go.kr`이고, 법령 출력처럼 최상위 `attribution`(`"법제처 국가법령정보센터"`)을 항상 넣는다.

| `kind` | 명령 | 본문 필드 |
|---|---|---|
| `case_search_result` | `case search` | `pagination`(6절), `items[]`(`case_item`) |
| `case_document` | `case get` | `case`(`case_item`), `holdings`, `summary`, `referenced_provisions`, `referenced_cases`, `target_provisions`, `prior_decisions`(1.10부터), `full_text`(5절) |

`request`:
- `case_search_result`: `{type, query, scope, page, limit}`. `query`는 앞뒤 공백을 지운 값, `scope`는 `name` 또는 `body`다.
- `case_document`: `{type, by, id, number, max_chars, offset}`. `by`는 `id` 또는 `number`이고 쓰지 않은 쪽은 `null`이다. `number`는 공백을 지운 값이다.

`case_item`의 필드:

| 필드 | 타입 | null | 원천(`court` / `constitutional`) |
|---|---|---|---|
| `type` | `court`, `constitutional` | 아님 | `--type` |
| `id` | 숫자 문자열 | 아님 | 목록 `판례일련번호`·본문 `판례정보일련번호` / `헌재결정례일련번호`. `get --id`에 그대로 넣는다. 앞의 0을 지우지 않는다 |
| `case_number` | 문자열 | 아님 | `사건번호` |
| `case_name` | 문자열 | 아님 | `사건명` |
| `court_name` | 문자열 | `constitutional`, 원천에 값이 없음 | `법원명` / 없음 |
| `decided_date` | 날짜 | 아님 | `선고일자`(목록 `YYYY.MM.DD`, 본문 `YYYYMMDD`) / `종국일자`(같은 두 형식). 날짜로 해석하지 못하면 `value`가 `null`이다(헌재 목록에서 `"0"`을 봤다) |
| `decision_type` | 문자열 | `constitutional`, 원천에 값이 없음 | `판결유형`(`판결`, `전원합의체 판결` 등) / 없음 |
| `case_type_name` | 문자열 | 원천에 값이 없음(헌재 목록에는 이 필드가 없다) | `사건종류명` / `사건종류명`(본문만) |

`case_document`의 본문 항목은 `{status, text}`다. 원천에 필드가 없거나 `<br/>`을 바꾸고 줄을 정리한 뒤 비면 `status`가 `not_provided`이고 `text`는 `null`이다. 줄 정리는 `<br/>`를 줄바꿈으로 바꾸고, 줄마다 앞뒤 공백을 지우고, 빈 줄을 빼는 것이다. 그 밖의 글자는 바꾸지 않는다.

| 필드 | `court` | `constitutional` |
|---|---|---|
| `holdings` | `판시사항` | `판시사항` |
| `summary` | `판결요지` | `결정요지` |
| `referenced_provisions` | `참조조문` | `참조조문` |
| `referenced_cases` | `참조판례` | `참조판례` |
| `target_provisions` | 항상 `null`(원천에 없는 항목) | `심판대상조문` |
| `prior_decisions` | `판례내용` 머리의 전심 표지(아래). 1.10부터 | 항상 `null`(읽지 않는다) |
| `full_text` | `판례내용` | `전문` |

- `full_text`는 5절 구조이고 `--max-chars`·`--offset`을 적용한다. 5절 규칙대로 원천에 `판례내용`·`전문` 필드가 없거나 `null`이면 `not_provided`, 빈 문자열이면 `provided`이고 `total_chars`는 0이다. 다른 항목은 자르지 않는다. 공보에 실리지 않은 판결은 `판결요지`·`참조판례`가 빈 문자열로 와서 `not_provided`다(law-precedent-interface.md 6절).
- `prior_decisions`(#89)는 법원 판결 본문 머리의 표지 가운데 이름이 `판결`이나 `결정`으로 끝나는 것(【원심판결】, 【원심결정】, 【제1심판결】, 【환송 전 당심판결】 등)을 원천 순서대로 담은 배열이다. 줄 정리를 마친 전체 본문에서 읽고(`--max-chars`·`--offset`과 관계없다), 【주문】이나 【이유】 표지에서 멈춘다. 표지가 없거나 본문이 없으면 빈 배열이다. 항목은 `{label, text, court, date, case_number}`다.
  - `label`은 【】 안의 글자에서 연속 공백을 하나로 줄인 값, `text`는 표지 뒤 글자에서 앞뒤 공백을 지운 값이다. 표지 뒤 글자가 없으면 넣지 않는다.
  - `text`가 `<법원> <연>. <월>. <일>. 선고|자 <사건번호> 판결|결정` 모양이면 `court`, `date`(`{value, raw}`), `case_number`를 채운다. 법원은 첫 낱말이고 `법`이나 `법원`으로 끝나야 한다(`수원고법` 같은 줄임말을 원문 그대로 둔다). 사건번호는 전체가 `<연도 4자리><한글 사건부호><번호>` 형식이어야 한다(`2021누10237`). 병합 사건은 쉼표(뒤 공백 허용)로 같은 형식이나 번호만 더 이을 수 있고, 각 번호 뒤에 `(병합)`이 붙을 수 있다(`2008누12345,23624`, `2020누1234, 2020누1235(병합)`). `date.raw`와 `case_number`는 원문의 공백까지 그대로 둔 부분 문자열이다. 한 곳이라도 맞지 않거나 날짜가 달력에 없으면 셋 모두 `null`이고 `text`만 남는다. 법원 이름을 바꾸거나 사건번호를 고쳐 쓰지 않는다.
  - 나눈 값에도 인증키 반사 검사(cli-spec.md 12절 "캐시 동작")를 한다. 날짜를 `YYYY-MM-DD`로 바꾼 값이 키와 같으면 결과를 돌려주지 않고 `source_format`이다.
- 0바이트 응답 본문은 위의 "본문 없음"과 다르다. JSON이 아니므로 `source_format`(`not_json`)이다(cli-spec.md 8절).
- `case_search_result`의 `pagination.total`은 원천 `totalCnt`(문자열을 정수로 바꾼 값)다. `has_more`·`next_page`는 6절 규칙을 따른다.
- 목록과 본문의 상세 링크에는 `OC` 값이 들어 있어 어떤 필드에도 넣지 않는다. `case_item`에는 `url`이 없다.
- 오류 상세(1.7부터):
  - 없는 일련번호나 사건번호는 `not_found`다. `target`은 `case`이고 선택 키로 `id` 또는 `number`를 넣는다.
  - 사건번호가 2건 이상과 일치하면 `ambiguous`다. `number`는 공백을 지운 입력, `complete`는 원천 `totalCnt`만큼 받았는지, `candidates[]`는 `case_item`(2건 이상)이다.
  - 확인 한도에 걸리면 `lookup_incomplete`다. `checked[]`는 `{collection, rows, complete}` 한 항목이다. `collection`은 `prec` 또는 `detc`, `rows`는 받은 행 수, `complete`는 `false`다. `candidates[]`는 `case_item`(0~1건)이다.
  - 스키마는 `candidates[]` 항목이 국세 후보(아래 8절)나 `case_item` 가운데 하나에 맞으면 받는다.
- `capabilities`(1.7부터):
  - `commands[]`에 `case search`, `case get`이 들어간다. 다른 지원 명령과 같이 `status`는 `supported`, `issue`는 `null`이고 `source`는 `law.go.kr`이다. `constraints[]`에는 법령 명령처럼 `not cached; --no-cache is not accepted`를 적는다.
  - `types[]`에 `{group: "case", value: "court", code: "prec", name: "법원 판결"}`과 `{group: "case", value: "constitutional", code: "detc", name: "헌법재판소 결정"}`을 넣는다(`status` `supported`, `issue` `null`). 다른 그룹의 `code`는 국세 문서구분 코드이고, `case`의 `code`는 원천 `target` 값이다. 스키마는 `group`이 `case`일 때 `value`를 `court`·`constitutional`, `code`를 `prec`·`detc`로만 받는다.
  - `config.law_oc`는 `law`와 `case` 명령이 함께 쓴다.

### 의안 (`bill`, 1.8)

`bill search`와 `bill get`의 출력이다(#74, cli-spec.md 8절 "의안"). `source`는 `open.assembly.go.kr`이고, 최상위 `attribution`(`"열린국회정보"`)을 항상 넣는다(이용약관 제7조의 출처 표시).

| `kind` | 명령 | 본문 필드 |
|---|---|---|
| `bill_search_result` | `bill search` | `pagination`(6절), `items[]`(`bill_item`) |
| `bill_document` | `bill get` | `bill`(`bill_item`), `process`, `report_links`, `proposal_reason`, `meetings`, `merged_bills` |

`request`:
- `bill_search_result`: `{query, assembly, proposer_kind, result, page, limit}`. `query`는 앞뒤 공백을 지운 값이다. `proposer_kind`와 `result`는 주지 않았으면 `null`이다.
- `bill_document`: `{id, include}`. `include`는 `--include`로 준 값을 중복 없이 `proposal-reason`, `meetings`, `merged-bills` 순서로 담는다. 주지 않았으면 `[]`다.

`bill_item`의 필드(원천은 `ALLBILLV2` 행):

| 필드 | 타입 | null | 원천 |
|---|---|---|---|
| `id` | 문자열 | 아님 | `BILL_ID`. `bill get --id`에 그대로 넣는다 |
| `bill_no` | 숫자 문자열 | 아님 | `BILL_NO`. 한 의안만 가리키지 않을 수 있다(assembly-interface.md 6절). 의안 식별은 `id`로 한다 |
| `assembly` | 정수 | 아님 | `ERACO`(`제21대` → 21) |
| `name` | 문자열 | 아님 | `BILL_NM` |
| `bill_kind` | 문자열 | 원천에 값이 없음 | `BILL_KND`(예: `법률안`) |
| `proposer` | `{kind, kind_name, name}` | 아님 | `kind`는 `PPSR_KND`를 `member`(`의원`), `government`(`정부`), `committee-chair`(`위원장`)로 바꾼 값이고, 그 밖의 값이면 `null`이다. `kind_name`은 `PPSR_KND` 원천 값, `name`은 `PPSR_NM`(예: `류성걸의원 등 14인`, `기획재정위원장`)이다. 원천에 값이 없으면 각각 `null`이다 |
| `proposed_date` | 날짜 | 원천에 값이 없음 | `PPSL_DT` |
| `committee` | 문자열 | 원천에 값이 없음 | `JRCMIT_NM`. 22대 안에서 이름이 바뀐 위원회는 의안마다 다른 이름으로 온다 |
| `plenary_result` | 문자열 | 본회의 결과가 없음 | `RGS_CONF_RSLT` 원천 값(예: `원안가결`, `수정가결`, `대안반영폐기`, `임기만료폐기`) |
| `plenary_decided_date` | 날짜 | 원천에 값이 없음 | `RGS_RSLN_DT` |
| `promulgation` | `{law_name, date, number}` | 세 값이 모두 없음(공포되지 않음) | `PROM_LAW_NM`, `PROM_DT`(날짜), `PROM_NO`(문자열). 일부만 있으면 객체로 두고 없는 값만 `null`이다. 공포 여부는 본회의 결과가 아니라 이 값으로 판단한다(2126666은 본회의에서 가결됐지만 공포 정보가 없다) |
| `detail_url` | 문자열 | 원천에 값이 없음 | `LINK_URL`. 의안정보시스템 화면 주소다. 이 프로그램은 따라가지 않는다 |

- 날짜는 2절의 날짜 구조다. `ALLBILLV2`의 날짜는 `YYYY-MM-DD`라 `value`와 `raw`가 같다.
- 문자열은 앞뒤 공백을 지우고, 지운 뒤 비면 `null`로 둔다(`RGS_CONF_NM`이 공백 한 칸으로 온 적이 있다).

`bill_document`의 필드:

| 필드 | 원천 | 값 |
|---|---|---|
| `bill` | `ALLBILLV2` | `bill_item` |
| `process` | `ALLBILLV2` | `{committee, judiciary_review, plenary, government_transfer_date}`. `committee`는 `{referred_date, presented_date, processed_date, result}`(`JRCMIT_CMMT_DT`, `JRCMIT_PRSNT_DT`, `JRCMIT_PROC_DT`, `JRCMIT_PROC_RSLT`), `judiciary_review`는 법사위 체계자구심사의 같은 네 값(`LAW_CMMT_DT`, `LAW_PRSNT_DT`, `LAW_PROC_DT`, `LAW_PROC_RSLT`)이다. `plenary`는 `{presented_date, decided_date, meeting_name, result}`(`RGS_PRSNT_DT`, `RGS_RSLN_DT`, `RGS_CONF_NM`, `RGS_CONF_RSLT`), `government_transfer_date`는 `GVRN_TRSF_DT`다. 값이 없으면 각각 `null`이다 |
| `report_links` | `ALLBILLV2` | `{review_reports: {hwp, pdf}, legal_review_reports: {hwp, pdf}}`. `review_reports`는 검토보고서·심사보고서(`HWP_URL1`, `PDF_URL1`), `legal_review_reports`는 체계자구검토보고서(`HWP_URL2`, `PDF_URL2`)다. 각 값은 주소 배열이다. 원천 칸 하나에 쉼표로 이어진 주소를 나눠 담고, 값이 없으면 `[]`다. 파일은 의안정보시스템에 있어 받지 않는다 |
| `proposal_reason` | `BPMBILLSUMMARY` | `include`에 `proposal-reason`이 없으면 `null`. 있으면 `{status, text}`. `status`는 `provided` 또는 `not_provided`이고, `text`는 `SUMMARY`를 줄 정리한 값이다(`not_provided`이면 `null`) |
| `meetings` | `BILLJUDGECONF` | `include`에 `meetings`가 없으면 `null`. 있으면 `{total, items[]}`. `items[]`는 `{meeting_name, date, result}`(`JRCMIT_CONF_NM`, `JRCMIT_CONF_DT`, `JRCMIT_CONF_RSLT`)이고 원천 순서다 |
| `merged_bills` | `TVBPMBILL11` | `include`에 `merged-bills`가 없으면 `null`. 있으면 `{total, items[]}`. `items[]`는 `{id, bill_no, name, proposer_kind_name, proposer_name, proposed_date, plenary_result}`(`BILL_ID`, `BILL_NO`, `BILL_NAME`, `PROPOSER_KIND`, `PROPOSER`, `PROPOSE_DT`, `PROC_RESULT_CD`)이고 원천 순서다 |

- 줄 정리: `\r\n`과 `\r`을 줄바꿈으로 보고, 줄마다 앞뒤 공백을 지우고 빈 줄을 뺀 뒤 `\n`으로 잇는다(위 부칙·개정문·제개정이유와 같은 규칙). 그 밖의 글자는 바꾸지 않는다. 원천의 깨진 문자도 그대로 둔다(17대 표본의 `？`).
- `proposal_reason`은 자르지 않는다. 실측한 원천 `SUMMARY`는 688~2,804자였다(줄 정리 전, 표본 5건).
- `meetings.total`과 `merged_bills.total`은 `items`의 건수다. 원천 `list_total_count`만큼 모두 받았을 때만 출력한다(cli-spec.md 8절). 결과 없음이면 `{total: 0, items: []}`다.
- 오류 상세(1.8부터):
  - 없는 의안은 `not_found`다. `target`은 `bill`이고 선택 키로 `id`를 넣는다.
  - 지원 대수 밖이거나 의안정보 통합 API에 없는 의안(본회의 수정안 등)은 `unsupported`다. `argument`는 `--id`, `value`는 입력, `supported_values`는 지원 대수 `"17"`~`"22"`, `issue`는 `null`이다. 두 경우는 `message`로 구분한다.
  - 열린국회정보 인증 오류는 `source_auth`다. `source`는 `open.assembly.go.kr`, `source_result`는 원천 코드(`ERROR-290`, `ERROR-990`, `INFO-300`), `source_message`는 원천 문구다.
  - 그 밖의 원천 오류(`ERROR-*`)는 `source_error`다. 1.8부터 `details`에 선택 키 `source_result`(원천 코드, 예: `ERROR-337`)를 넣는다.
- `capabilities`(1.8부터):
  - `commands[]`에 `bill search`, `bill get`이 들어간다. `source`는 `open.assembly.go.kr`이다. `constraints[]`에 인증키가 필요하다는 것과 `not cached; --no-cache is not accepted`를 적는다.
  - `config.assembly_key`를 더한다. 구조는 `config.law_oc`와 같다(`env` `["TAXSIFT_INGEST_ASSEMBLY_KEY"]`, `file` `~/.config/taxsift-ingest/config.json`, `file_key` `assembly.key`).
  - `bill`은 `--type`이 없어 `types[]`에 넣지 않는다.

## 8. 오류 (`kind`=`error`)

| 필드 | 타입 | 뜻 |
|---|---|---|
| `error.code` | 문자열 | 원인 코드(cli-spec.md 9절의 11개) |
| `error.exit_code` | 정수 | 프로세스 종료 코드와 같은 값 |
| `error.retryable` | 불리언 | 입력·설정을 바꾸지 않고 잠시 뒤 같은 명령을 다시 실행해 볼 만한지 |
| `error.message` | 문자열 | 무엇이 실패했는지. 한국어 한 문장 |
| `error.hint` | 문자열 | 어떻게 고치는지 |
| `error.suggested_commands` | 문자열 배열 | 바로 실행할 수 있는 명령. 없으면 `[]`. POSIX 셸(bash, zsh) 문법으로 인용한 문자열이다(필요하면 작은따옴표). Windows `cmd.exe`·PowerShell에 그대로 넣지 않는다. 다시 실행할 때는 POSIX 셸 규칙으로 낱말을 나눠 인자 배열로 실행한다 |
| `error.details` | 객체 | 원인 코드별 구조화된 정보(아래 표) |

`error.details`:

| 원인 코드 | 필수 키 | 선택 키 |
|---|---|---|
| `invalid_argument` | `argument`, `value`(값이 없으면 `null`) | `min`, `max`, `allowed_values`, `expected_format` |
| `unsupported` | `issue`(구현 이슈 번호. `null`이면 구현 계획이 없다), `supported_values`, 그리고 `command`와 `argument` 중 하나 이상 | `value` |
| `config_missing` | `sources_checked`(키를 찾아본 위치. 키 값은 넣지 않는다) | — |
| `not_found` | `target`(`document`, `law`, `article`, `version`. 1.7부터 `case`, 1.8부터 `bill`, 1.13부터 `admin_rule`) | 찾은 값: `id`, `number`, `law_id`, `article`, `as_of`. 1.13부터 `version_id`(`admrule get --version`) |
| `ambiguous` | `number`, `complete`, `candidates[]`(2건 이상). 1.7부터 `case`는 후보가 `case_item`(7절)이다 | — |
| `type_mismatch` | `expected_group`, `actual_group`, `candidates[]`(1건 이상) | — |
| `lookup_incomplete` | `number`, `checked[]`(`collection`, `rows`, `complete`), `candidates[]`(0건 이상). 1.7부터 `case`는 `collection`이 `prec` 또는 `detc`이고 후보가 `case_item`(7절)이다 | — |
| `source_auth` | `source`(`law.go.kr`. 1.8부터 `open.assembly.go.kr`), `source_result`, `source_message` | — |
| `source_error` | `source`, `source_message`(원천이 문구를 주지 않으면 `null`) | `source_result`(1.8부터. 열린국회정보 원천 코드) |
| `source_format` | `source`, `http_status`, `content_type`(모르면 `null`), `reason`(`http_status`, `not_json`, `unexpected_structure`) | — |
| `network` | `source`, `reason`(`timeout`, `connect`, `tls`, `budget_exceeded`) | — |

표에 없는 키는 넣지 않는다. 스키마가 원인 코드마다 `details`의 키와 타입을 검사한다.

`network`의 `reason`이 `budget_exceeded`이면 한 실행의 요청 한도(네트워크 시도 30회, 재시도 포함, 또는 경과 60초)를 다 쓴 것이다(cli-spec.md 12절). 종료 코드는 8이고 `retryable`은 `true`다. 이미 읽은 것은 캐시에 있으므로 같은 명령을 다시 실행하면 더 적은 요청으로 끝난다.

`candidates[]`의 항목은 `{id, document_number, group, type, type_code, title, produced_date, producing_org}`이다. `type`은 원천 코드가 3절 유형 표에 없으면 `null`이다. 사건번호가 같은 결정례·판례를 날짜와 기관으로 가릴 수 있게 1.3부터 생산일자(`DCM_RGT_DTM`, 날짜)와 생산기관(`NTST_DCM_SRCS_ORGN_CL_CD`, `{code, name}` 또는 `null`)을 넣는다. 에이전트는 후보의 `id`로 `get --id`를 부른다. 1.7부터 `case get --number`의 `ambiguous`와 `lookup_incomplete`는 이 구조 대신 `case_item`(7절)을 후보로 담고, 에이전트는 `case get --type <type> --id <id>`를 부른다. 스키마는 `candidates[]` 항목이 둘 중 하나에 맞으면 받는다.

`unsupported`의 `issue`가 `null`이면 구현 계획이 없다는 뜻이다. 문서구분 코드가 3절 유형 표에 없는 문서(예: 고시서면질의 `04`)를 `get --id`로 받았을 때 그렇다. 1.3부터 예정 상태인 명령과 유형이 없으므로 `issue`는 늘 `null`이다.

## 9. 종료 코드

| 종료 코드 | 원인 코드 | `retryable` | 에이전트가 할 일 |
|---|---|---|---|
| 0 | 성공(빈 결과 포함) | — | 결과를 쓴다 |
| 2 | `invalid_argument`, `unsupported` | false | 명령을 고친다 |
| 3 | `config_missing` | false | 사용자에게 키 설정을 요청한다 |
| 4 | `not_found` | false | 검색으로 다시 찾는다 |
| 5 | `ambiguous`, `type_mismatch`, `lookup_incomplete` | false | 후보 중에서 고르거나 다른 그룹으로 다시 부른다 |
| 6 | `source_auth` | false | 사용자에게 키와 IP 등록 확인을 요청한다 |
| 7 | `source_error`, `source_format` | true | 잠시 뒤 다시 시도한다. 계속되면 보고한다 |
| 8 | `network` | true | 잠시 뒤 다시 시도한다. `reason`이 `budget_exceeded`이면 바로 다시 실행해도 된다(읽은 것은 캐시에 있다) |

- 1은 쓰지 않는다. 예상하지 못한 내부 오류(패닉 등)로 1이 나오면 출력 계약을 지키지 못한 것이므로 버그로 본다.
- 종료 코드는 원인 코드보다 거칠다. 같은 종료 코드 안의 구분은 `error.code`로 한다.
- `--format text`에서도 종료 코드는 같다.

## 10. `capabilities` (`kind`=`capabilities`)

| 필드 | 뜻 |
|---|---|
| `cli_version` | CLI 버전 |
| `build` | 1.14부터. 실행 파일을 빌드한 소스. `commit`은 git 전체 해시, `dirty`는 빌드 입력(`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/`, `apps/`) 중 추적하는 파일에 커밋하지 않은 변경(스테이징 포함)이 있었는지다. 추적하지 않는 파일은 세지 않는다. 빌드할 때 git이 없거나, 소스 트리가 저장소가 아니거나, git이 찾은 저장소의 최상위가 소스 트리가 아니면(다른 저장소 안에 소스를 풀어 빌드한 경우) 둘 다 `null`이다. `GIT_DIR` 같은 저장소 위치 환경 변수는 무시한다. 커밋만 알면 `dirty`가 `null`이다 |
| `global_arguments[]` | 모든 명령에 쓰는 인자(`--format`, `--no-cache`, `--help`, `--version`) |
| `commands[]` | `name`, `status`(`supported`, `planned`), `issue`, `source`, `arguments[]`, `constraints[]` |
| `commands[].arguments[]` | `name`, `kind`(`positional`, `option`, `flag`), `value_type`(`string`, `integer`, `date`, `enum`, `none`), `required`, `default`, `min`, `max`, `values`, `status`, `issue` |
| `types[]` | 자료 유형 값마다 `group`, `value`, `code`, `name`, `status`, `issue` |
| `errors[]` | 원인 코드마다 `code`, `exit_code`, `retryable` |
| `config.law_oc` | 인증키를 읽는 환경 변수와 설정 파일. 키 값과 설정 여부는 넣지 않는다 |
| `config.assembly_key` | 1.8부터. 열린국회정보 인증키를 읽는 환경 변수와 설정 파일(`config.law_oc`와 같은 구조). 키 값과 설정 여부는 넣지 않는다 |
| `config.cache_dir` | 캐시 디렉터리를 정하는 `env`(환경 변수 이름 배열), 운영체제별 기본 위치 `defaults`(`macos`, `linux`, `windows` 문자열), 파일 이름 `file_name`. 해석한 실제 경로는 넣지 않는다. 1.2부터 필수 |

- `--type`의 `values`에는 그룹의 모든 값을 넣는다. 값마다 지원 여부는 `types[]`의 `status`로 확인한다.
- 문자열 인자의 `min`·`max`는 글자 수다.
- `constraints[]`는 인자 사이의 제약을 영어 한 문장으로 적는다. 기계가 해석할 형식은 1.0에서 정하지 않는다.
- `cache clear`와 `capabilities`는 `--no-cache`를 받지 않는다(`invalid_argument`). 읽을 원천이 없는 명령이기 때문이다. `constraints[]`에 `--no-cache is not accepted`로 적는다.

### 캐시 삭제 결과 (`kind`=`cache_result`)

`cache clear`의 출력이다. JSON만 지원하고 `--format text`는 `capabilities`처럼 `invalid_argument`로 거절한다. `source`, `request`, `retrieved_at`은 없다.

| 필드 | 타입 | 의미 |
|---|---|---|
| `action` | `"clear"` | 항상 `clear` |
| `path` | 문자열 또는 null | 캐시 파일 `cache.sqlite3`의 절대 경로. 캐시 디렉터리를 정할 수 없을 때만 `null` |
| `removed` | 불리언 | 캐시 파일이 있어서 지웠는지. `-wal`, `-shm` 보조 파일도 함께 지운다. 파일이 없었으면 `false` |
| `diagnostics` | 객체 | 위 "진단 정보". 항상 `requests` 0, `retries` 0, `cache` `none` |

## 11. 버전과 호환성

- `schema_version`은 `"major.minor"`다. 1.0에서 시작했고 지금은 1.15이다(변경 기록 참고).
- minor를 올리는 변경: 선택 필드나 객체 안의 키 추가, enum 값 추가(`kind`, `error.code`, 자료 유형 등), `null`만 오던 필드에 다른 타입 추가(`attachments`).
- major를 올리는 변경: 필드 삭제·이름 변경, 타입 변경, 필드 의미 변경, 종료 코드 대응 변경.
- 스키마는 이전 minor의 출력도 받아야 한다. minor로 더한 필드는 스키마에서 선택으로 두고, 그 버전 이상에서만 필수로 요구한다(루트 `allOf`의 `if`/`then`이 `schema_version`으로 가른다. 1.1의 `request.exclude`, `tax`, `date_field`, 1.2의 `config.cache_dir`, 1.3의 `decision_type_name`·`instance`, 1.4의 `request.related_offset`·`related_limit`와 `related_documents.offset`·`returned`·`next_offset`, 1.6의 법령 전문 `request.include`와 `supplementary_provisions`·`amendment_text`·`revision_reason`, 1.8의 `config.assembly_key`, 1.9의 국세 `attribution`, 1.10의 `case_document.prior_decisions`, 1.14의 `capabilities.build`, 1.15의 국세 검색 `items[].producing_org`가 이 경우다). 새 `kind`(1.5의 `law_version_list`, 1.7의 `case_search_result`·`case_document`, 1.8의 `bill_search_result`·`bill_document`, 1.11의 `law_article_history`, 1.12의 `law_delegation`)는 이전 출력에 없던 것이라 스키마가 `kind`와 버전 조합으로 거른다. 1.7의 두 `kind`는 1.0~1.6으로, 1.8의 두 `kind`는 1.0~1.7로, 1.11의 `kind`는 1.0~1.10으로, 1.12의 `kind`는 1.0~1.11로 표시한 문서에 오면 거절한다.
- 오류 상세에 더한 값은 `kind`와 달리 버전으로 거르지 않는다. 1.7의 `not_found.details.target` 값 `case`, `ambiguous`·`lookup_incomplete`의 `candidates[]`에 오는 `case_item`, `lookup_incomplete.checked[].collection` 값 `prec`·`detc`는 1.0~1.6으로 표시한 오류 문서에도 스키마가 받는다. 1.8의 `not_found.details.target` 값 `bill`, `source_auth`·`source_error`·`source_format`·`network`의 `source` 값 `open.assembly.go.kr`, `source_error.details.source_result`도 같다. enum 값과 후보 모양의 추가를 minor 변경으로 보는 위 정책을 따른 것이다. 버전으로 거르는 것은 새 `kind`뿐이다.
- 에이전트는 모르는 필드를 무시하고, 모르는 enum 값은 "알 수 없음"으로 처리한다. 모르는 `error.code`는 `exit_code`와 `retryable`로 판단한다.
- 스키마는 `additionalProperties: false`로 엄격하게 둔다. 구현이 계약에 없는 필드를 내보내면 #5의 검증 테스트가 실패해야 하기 때문이다. 필드를 추가할 때는 스키마와 이 문서를 함께 고치고 minor를 올린다.
- major 버전이 바뀌면 `schemas/`에 이전 버전을 남기지 않고 Git 기록으로 추적한다. 배포가 시작되면(#14) 이 방침을 다시 정한다.

### 변경 기록

| 버전 | 변경 |
|---|---|
| 1.0 | 첫 계약 |
| 1.1 | 국세 검색 필터와 정렬(#9). `request`에 `exclude`(문자열 배열), `tax`(세목 이름 배열), `date_field`(`produced`, `registered`)를 더하고, `request.sort`에 `produced-asc`, `registered-desc`, `registered-asc`를 더했다. `capabilities`에서 `ruling search`의 `--exclude`, `--tax`, `--date-field`가 `supported`가 되고 `--tax`의 `values`(세목 이름 15개), `--exclude`의 `min`·`max`(글자 수), `--date-field`의 `default`(`produced`), `--sort`의 `values`가 채워졌다. 새 `request` 필드 셋은 1.1 출력에 항상 들어 있어(`[]`, `[]`, `produced`) 스키마가 1.1 이상에서만 셋을 필수로 요구하고, 1.0 출력은 그대로 통과한다. 모르는 필드를 무시하는 1.0 소비자는 그대로 읽는다. 예시 파일은 모두 `"1.1"`이다 |
| 1.2 | 요청 한도·재시도·캐시(#10). 모든 문서에 선택 필드 `diagnostics`(`requests`, `retries`, `cache`, `elapsed_ms`)를 더했다. 스키마는 선택으로 두어 1.0·1.1 출력도 통과하고, 1.2 CLI는 읽기가 없는 문서에도 0과 `none`으로 항상 쓴다. 캐시는 국세법령정보시스템 읽기에만 쓰고 법령은 캐시하지 않으므로, 법령 출력의 `diagnostics.cache`는 `none`이다. 새 `kind` `cache_result`(`cache clear`의 출력: `action`, `path`, `removed`)를 더했다. `network` 오류의 `details.reason`에 `budget_exceeded`를 더했다. `capabilities`에 전역 인자 `--no-cache`, 명령 `cache clear`, `config.cache_dir`를 더하고, 법령 명령의 `constraints`에 `not cached; --no-cache is not accepted`를 더했다. `config.cache_dir`는 같은 조건부 패턴(`kind`가 `capabilities`이고 `schema_version`이 1.0·1.1이 아니면 필수)으로 1.2부터 필수로 요구한다. `retrieved_at`의 의미를 "원천 응답을 받은 시각"에서 "출력에 쓴 원천 자료를 원천에서 실제로 받은 가장 이른 시각"으로 분명히 했다. 캐시가 없던 1.1까지는 항상 요청 시각이었으므로 이미 나온 값의 의미는 바뀌지 않는다. 캐시 적중에서만 처음 받은 시각이 나온다. 예시 파일은 모두 `"1.2"`다 |
| 1.3 | 결정례·판례 지원(#12). `precedent search`·`precedent get`과 유형 `review`, `tribunal`, `court`가 `capabilities`에서 `supported`가 됐다(예정 명령·유형이 없어 모든 `status`가 `supported`, `issue`가 `null`이다). 국세 상세 `document`에 `decision_type_name`(결정구분 이름)과 `instance`(심급구분 `{code, name}`)를, `related_documents.items[]`에 `instance`를, 오류의 `candidates[]`에 `produced_date`와 `producing_org`를 더했다. 네 필드는 1.3 출력에 항상 들어 있어, 스키마가 `schema_version`이 1.0~1.2가 아닐 때만 필수로 요구한다(1.0~1.2 출력은 그대로 통과한다). `conclusion.status`의 `notice_only` 목록에 심사청구 안내 문장("결정내용은 붙임과 같습니다.")을 더했다. 이 문장은 1.2까지 `provided`로 나왔다. `type_mismatch`의 `expected_group`이 `precedent`일 수 있다. 예시 파일은 모두 `"1.3"`이다 |
| 1.4 | 관련 문서 쪽 나눔(#54). `ruling get`·`precedent get`에 `--related-offset`(기본 0)과 `--related-limit`(기본 20, 1~1,000)을 더했다. 국세 상세 `request`에 `related_offset`·`related_limit`를, `related_documents`에 `offset`·`returned`·`next_offset`을 더했다. 다섯 필드는 1.4 출력에 항상 들어 있어, 스키마가 `schema_version`이 1.0~1.3이 아닐 때만 필수로 요구한다. `related_documents.items`의 최대 건수를 20에서 1,000으로 올렸다. `truncated`의 정의를 "이번 쪽 뒤에 남은 항목이 있으면 `true`"로 넓혔다. 기본값에서는 1.3과 같은 값이 나와 기존 소비자의 해석은 바뀌지 않는다. `capabilities`의 두 `get` 명령에 새 인자 둘이 생겼다. 예시 `document-related-page.json`을 더했고, 예시 파일은 모두 `"1.4"`이다 |
| 1.5 | 시행본 목록(#53). 명령 `law versions --law-id`와 새 `kind` `law_version_list`(`request.law_id`, `total`, `items[]`)를 더했다. `items[]`는 기존 `law_version` 구조다. 새 `kind`라 이전 출력에는 영향이 없다. `capabilities`에 명령 `law versions`가 생겼다. 예시 `law-versions.json`을 더했고, 예시 파일은 모두 `"1.5"`이다 |
| 1.6 | 부칙·개정문·제개정이유(#52). `law get`에 반복 인자 `--include`(`supplementary-provisions`, `amendment-text`, `revision-reason`)를 더했다. `law_document`의 `request`에 `include`를, 결과에 `supplementary_provisions`(`{status, items[]}`), `amendment_text`·`revision_reason`(`{status, text}`)을 더했다. 요청하지 않은 항목은 `null`이고, `--include`가 없으면 1.5와 같은 값에 네 필드만 더해진다. 네 필드는 1.6 출력에 항상 들어 있어 스키마가 `schema_version`이 1.0~1.5가 아닐 때만 필수로 요구한다. 스키마는 `include`에 든 항목만 객체이고 나머지는 `null`인지도 확인한다. `capabilities`의 `law get`에 인자 `--include`와 제약 문장이 생겼다. 예시 `law-document-extras.json`을 더했고, 예시 파일은 모두 `"1.6"`이다 |
| 1.7 | 판례·헌재결정례(#60). 명령 `case search`, `case get`과 새 `kind` `case_search_result`(`request`, `pagination`, `items[]`), `case_document`(`request`, `case`, `holdings`, `summary`, `referenced_provisions`, `referenced_cases`, `target_provisions`, `full_text`)를 더했다. 두 `kind`는 최상위 `attribution`을 항상 담는다. `items[]`와 `case`는 새 구조 `case_item`이다. 새 `kind`라 이전 출력에는 영향이 없다. 오류 상세에서 `not_found.target`에 `case`를, `ambiguous`와 `lookup_incomplete`의 `candidates[]`에 `case_item`을(국세 후보 구조와 둘 중 하나), `lookup_incomplete.checked[].collection`에 `prec`·`detc`를 더했다. 국세 후보에 `produced_date`·`producing_org`를 요구하는 1.3 규칙은 국세 후보에만 걸린다. `capabilities`에 명령 `case search`, `case get`과 `types[]`의 그룹 `case`(`court`, `constitutional`)가 생겼다. 예시 `case-search.json`, `case-document.json`, `case-document-constitutional.json`, `error-case-ambiguous.json`을 더했고, 예시 파일은 모두 `"1.7"`이다 |
| 1.8 | 의안(#74). 명령 `bill search`, `bill get`과 새 `kind` `bill_search_result`(`request`, `pagination`, `items[]`), `bill_document`(`request`, `bill`, `process`, `report_links`, `proposal_reason`, `meetings`, `merged_bills`)를 더했다. 두 `kind`는 `source` `open.assembly.go.kr`과 최상위 `attribution` `"열린국회정보"`를 항상 담는다. `items[]`와 `bill`은 새 구조 `bill_item`이다. `bill get`의 `request.include`에 든 항목만 객체이고 나머지는 `null`인지 스키마가 확인한다. 새 `kind`라 이전 출력에는 영향이 없다. 오류 상세에서 `not_found.target`에 `bill`을, `source_auth.source`와 다른 원천 오류의 `source`에 `open.assembly.go.kr`을, `source_error`에 선택 키 `source_result`를 더했다. `capabilities`에 명령 `bill search`, `bill get`과 `config.assembly_key`가 생겼다. `config.assembly_key`는 1.8부터 필수다. `bill`은 `--type`이 없어 `types[]`는 그대로다. 예시 `bill-search.json`, `bill-document.json`, `bill-document-merged.json`, `error-bill-unsupported.json`을 더했고, 예시 파일은 모두 `"1.8"`이다 |
| 1.9 | 국세 출력의 출처 표시(#88). `search_result`와 `document`에 최상위 `attribution`(`"국세청 국세법령정보시스템"`)을 더했다. 1.9부터 필수이고 1.0~1.8 출력에는 없어도 된다. `--format text`의 국세 출력도 법령·의안처럼 마지막 줄에 출처를 쓴다. 오류, `capabilities`, `cache_result`는 바뀌지 않았다. 예시는 모두 `schema_version`을 1.9로 올렸고, 국세 예시 5개(`search-inquiry.json`, `search-empty.json`, `document-*.json`)에 `attribution`을 넣었다 |
| 1.10 | 판결문 머리의 전심 표지(#89). `case_document`에 `prior_decisions`를 더했다. 법원 판결은 배열(항목 `prior_decision`: `label`, `text`, `court`, `date`, `case_number`), 헌법재판소 결정은 `null`이다. 1.10부터 필수이고 1.7~1.9 출력에는 없어도 된다. 다른 `kind`는 바뀌지 않았다. 예시는 모두 `schema_version`을 1.10으로 올렸고, `case-document.json`에 항목 1개, `case-document-constitutional.json`에 `null`을 넣었다 |
| 1.11 | 조문 변경 이력(#92). 명령 `law history --law-id --article`과 새 `kind` `law_article_history`(`request`: `law_id`, `article`. 본문: `law`, `article`, `total`, `items[]`, `attribution`)를 더했다. `items[]`는 새 구조 `article_change`(`effective_date`, `law_serial_no`, `change_reason`, `promulgation_date`, `promulgation_no`, `revision_type`, `law_effective_date`, `law_kind`, `ministry`)다. 새 `kind`라 이전 출력에는 영향이 없고, 1.0~1.10으로 표시한 문서에 오면 스키마가 거절한다. `capabilities`에 명령 `law history`가 생겼다. 오류 상세는 바뀌지 않았다(`not_found`의 `law`·`article`을 그대로 쓴다). 예시는 모두 `schema_version`을 1.11로 올렸고, `law-history.json`을 더했다 |
| 1.12 | 위임조문 3단비교(#100). 명령 `law delegation --law-id [--article]`과 새 `kind` `law_delegation`(`request`: `law_id`, `article`(없으면 `null`). 본문: `law`, `available`, `articles[]`, `attribution`)을 더했다. `articles[]`는 새 구조 `delegating_article`(`article`, `decrees[]`, `direct_rules[]`)이고, 하위 조문은 `delegated_article`(`law_id`(`null` 가능), `law_name`, `number`, `branch`, `label`, `jo`)이다. 원천이 현행만 주므로 기준일 인자가 없다. `available`이 `false`이면 `articles`는 비어 있어야 한다. 새 `kind`라 이전 출력에는 영향이 없고, 1.0~1.11로 표시한 문서에 오면 스키마가 거절한다. `capabilities`에 명령 `law delegation`이 생겼다. 오류 상세는 바뀌지 않았다(`not_found`의 `law`·`article`, `invalid_argument`의 `--law-id`를 그대로 쓴다). 예시는 모두 `schema_version`을 1.12로 올렸고, `law-delegation.json`을 더했다 |
| 1.13 | 국세청 행정규칙(#106). 명령 `admrule search <QUERY> --type`, `admrule get --type --id [--version]`과 새 `kind` `admin_rule_search_result`(`request`: `type`, `query`, `page`, `limit`. 본문: `pagination`, `items[]`), `admin_rule_document`(`request`: `type`, `id`, `version`, `max_chars`, `offset`. 본문: `rule`, `version`, `versions[]`, `full_text`, `file_id`, `url`)를 더했다. 두 `kind`는 `source` `taxlaw.nts.go.kr`과 `attribution` `"국세청 국세법령정보시스템"`을 담는다. `items[]`는 새 구조 `admin_rule_item`, 판은 `admin_rule_version`이다. `law delegation`에 `--include admin-rules`를 더하고, `law_delegation`의 `request`에 `include`를, `delegating_article`에 `admin_rules`(`delegated_admin_rule`: `name`, `number`, `branch`, `label`. 요청하지 않으면 `null`)를 더했다. 두 필드는 1.13부터 필수이고 1.12 출력에는 없어도 된다. 스키마는 `include`에 `admin-rules`가 있을 때만 `admin_rules`가 배열인지 확인한다. 오류 상세에서 `not_found.target`에 `admin_rule`을, 선택 키 `version_id`를 더했다. `capabilities`에 명령 둘과 `law delegation`의 인자 `--include`가 생겼다. 예시는 모두 `schema_version`을 1.13으로 올렸고 `admrule-search.json`, `admrule-document.json`, `law-delegation-admin-rules.json`을 더했다 |
| 1.14 | `capabilities`의 빌드 커밋(#101). `capabilities`에 `build`(`commit`: git 전체 해시 또는 `null`, `dirty`: 불리언 또는 `null`)를 더했다. 빌드할 때 CLI crate의 `build.rs`가 git으로 정하며, `cargo install --git <저장소> --rev <커밋>`으로 만든 실행 파일도 그 커밋을 낸다. `dirty`는 빌드 입력 중 추적하는 파일의 변경만 센다. cargo가 git checkout에 만드는 `.cargo-ok`처럼 추적하지 않는 파일이 있어도 `false`다. 1.14부터 필수이고 1.0~1.13 출력에는 없어도 된다. 스키마는 `commit`이 `null`이면 `dirty`도 `null`인지 확인한다. 다른 `kind`는 바뀌지 않았다. 예시는 모두 `schema_version`을 1.14로 올렸고, `capabilities.json`에 `build`를 넣었다 |
| 1.15 | 국세 문서의 출처기관(#111). `search_result`의 `items[]`에 `producing_org`(`{code, name}` 또는 `null`)를 더했다. 1.15부터 필수이고 1.0~1.14 출력에는 없어도 된다. 출처기관 이름을 공개 공통코드 19425 전체로 넓혀, `document.producing_org`와 오류 `candidates[].producing_org`에서 지금까지 `null`이던 `02` 기획재정부, `06` 재정경제부, `51` 지방법원, `53` 고등법원 등에 이름이 붙는다. 코드와 필드 모양은 그대로다. 출처기관으로 거르는 검색 인자는 원천이 해석례 검색에서 지원하지 않아 더하지 않았다(source-interface.md 5절). 예시는 모두 `schema_version`을 1.15로 올렸고, `search-inquiry.json`의 두 항목에 `producing_org`를 넣었다 |

## 12. 예시

`output-examples/`의 파일이다. 값의 근거가 "실측"이면 #1·#2의 표본이나 2026-11-17의 조회 결과에서 가져왔다. "가상"은 원천에서 아직 보지 못한 경우를 표현하려고 만든 값이다.

| 파일 | 명령 | 스트림 | 종료 코드 | 근거 |
|---|---|---|---|---|
| `search-inquiry.json` | `ruling search 상속주택 --type inquiry --limit 2` | stdout | 0 | 실측(`search-inquiry-page1`). `retrieved_at`과 `diagnostics`(캐시 미스)는 예시 값 |
| `search-empty.json` | `ruling search zqxjv존재하지않는검색어 --type inquiry` | stdout | 0 | 실측(`search-inquiry-empty`) |
| `document-inquiry-truncated.json` | `ruling get --number 서면-2025-법규재산-4289 --max-chars 300` | stdout | 0 | 실측(2026-11-17 상세 조회 1회). 본문은 5절 규칙 초안으로 바꾼 값. `diagnostics`는 캐시 적중을 가정한 예시 값이라 `retrieved_at`은 처음 받은 시각이다 |
| `document-full-text-not-provided.json` | `ruling get --id 200000000000024072` | stdout | 0 | 가상. 같은 문서에서 본문만 없앴다 |
| `document-related-page.json` | `precedent get --number 심사-양도-2025-0010 --max-chars 200 --related-offset 20 --related-limit 5` | stdout | 0 | 실측(2026-11-23 11:12 KST, 검색 1회와 상세 1회). 출력 그대로다 |
| `law-search.json` | `law search "상속세 및 증여세법"` | stdout | 0 | 실측(`search-law`) |
| `law-document-truncated.json` | `law get --law-id 001561 --max-chars 300` | stdout | 0 | 실측(`get-eflaw-id`). 표본이 잘려 있어 `total_chars`는 예시 값 |
| `law-document-extras.json` | `law get --law-id 001561 --max-chars 300 --include supplementary-provisions --include amendment-text --include revision-reason` | stdout | 0 | 실측(2026-11-23 15:13 KST, 요청 2회). 부칙 63건 가운데 표본(`get-eflaw-id-extras`)과 같은 3건(첫째·둘째·마지막)만 남겼고 나머지는 출력 그대로다 |
| `law-article.json` | `law article --law-id 001561 --article 제1조` | stdout | 0 | 실측(`get-eflaw-id`의 제1조) |
| `law-versions.json` | `law versions --law-id 014989` | stdout | 0 | 실측(`versions-eflaw-lid-two-dates`, 2026-11-23 11:33 KST). 공포본 둘이 각각 시행일 두 개로 온 4건이다. `diagnostics`는 예시 값이다 |
| `law-history.json` | `law history --law-id 001586 --article 제30조` | stdout | 0 | 실측 표본(`jo-history-001586-003000-deleted`, 2026-12-05 15:39 KST). 삭제된 조문의 13건이다. 조문변경일 20120701 항목은 공포본의 시행일(`law_effective_date`)이 20120101이다 |
| `law-delegation.json` | `law delegation --law-id 001565 --article 제20조의3` | stdout | 0 | 실측 표본(`thdcmp-001565-knd2`, 2026-12-05 22:21 KST)과 이름 검색 표본(`search-law-income-decree`, `search-law-income`). 시행규칙 이름 검색은 "소득세법" 검색 표본의 같은 이름 행으로 대신했다. 시행령 제40조의2는 원천의 둘째 행 법령명이 빈 문자열인 경우이고, 시행규칙 조문 둘로 묶었다. `diagnostics`는 예시 값이다 |
| `law-delegation-admin-rules.json` | `law delegation --law-id 001565 --article 제12조 --include admin-rules` | stdout | 0 | 위임조문 표본(`thdcmp-001565-knd2`)과 인용조문 표본(`thdcmp-001565-knd1-admrule`, 2026-12-06 00:22 KST)의 제12조. 하위 법령 이름 검색은 `law-delegation.json`과 같은 표본이다. `admin_rules` 5건에는 국세법령정보시스템에 없는 다른 기관 규칙(한국표준산업분류 등)이 들어 있다. `diagnostics`는 예시 값이다 |
| `admrule-search.json` | `admrule search "간편장부 고시" --type notice` | stdout | 0 | 실측 표본 `admrule-search-gosi-ganpyeon2`(2026-12-06 00:23 KST). `diagnostics`는 예시 값이다 |
| `admrule-document.json` | `admrule get --type directive --id 100000000000037184 --max-chars 300` | stdout | 0 | 실측 표본 `admrule-history-pr03-hunryung`, `admrule-detail-pr02-hunryung`(앞 5행). `full_text.total_chars`는 표본 5행으로 만든 값이다. `diagnostics`는 예시 값이다 |
| `capabilities.json` | `capabilities` | stdout | 0 | cli-spec.md에서 만든 값. `cli_version`과 `build`는 예시 값(`build.commit`은 1.13 main 커밋 `3140c30`). `diagnostics`는 읽기 없음(0, `none`) |
| `cache-clear.json` | `cache clear` | stdout | 0 | 가상. 경로는 예시 값 |
| `case-search.json` | `case search 상속세 --type constitutional --scope body --limit 3` | stdout | 0 | 실측 표본(`detc-search-body-text`). `retrieved_at`은 예시 값이다. 두 번째 행의 `종국일자` `"0"`은 `value`가 `null`인 날짜의 예다 |
| `case-document.json` | `case get --type court --id 618305 --max-chars 100` | stdout | 0 | 실측 표본(`prec-get-supreme`). 판결요지·참조판례가 빈 문자열이라 `not_provided`이고 `target_provisions`는 `null`이다. `prior_decisions`는 본문 머리의 【원심판결】 1건이다. 본문은 표본에서 이미 줄였다 |
| `case-document-constitutional.json` | `case get --type constitutional --id 17614 --max-chars 120` | stdout | 0 | 실측 표본(`detc-get-tax`). `summary`는 `결정요지`, `target_provisions`는 `심판대상조문`이다 |
| `bill-search.json` | `bill search "상속세 및 증여세법" --assembly 21 --result passed` | stdout | 0 | 실측 표본(`allbill-result-passed`, 4건). `retrieved_at`은 예시 값이다 |
| `bill-document.json` | `bill get --id PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8 --include proposal-reason --include meetings --include merged-bills` | stdout | 0 | 실측 표본(`receipt-jongbu`, `allbill-jongbu`, `summary-jongbu`, `judge-conf-keyed`). 대안이 아니어서 반영된 의안은 결과 없음(`INFO-200`)으로 `{total: 0, items: []}`이다 |
| `bill-document-merged.json` | `bill get --id PRC_H2N1X1L1J2H9P1B8E5L5T2X2B3N2N5 --include merged-bills` | stdout | 0 | 실측 표본(`allbill-alternative`, `bill-search-alternative-ref`, 반영된 의안 18건). 접수(`BILLRCPV2`) 응답은 표본이 없어 시험에서 만든 행을 썼다 |
| `error-invalid-argument.json` | `ruling search 상속주택 --type inquiry --limit 500` | stderr | 2 | cli-spec.md 11절 |
| `error-unsupported.json` | `ruling get --id 200000000000024111`(원천 문서구분 코드가 `04`인 경우) | stderr | 2 | 가상. 표본(`detail-advance-ruling`)에서 문서구분 코드만 바꿨다 |
| `error-bill-unsupported.json` | `bill get --id PRC_K2C2I1Y2A2F3F1P6M3H1J0V4Z8Y3U0` | stderr | 2 | 실측 표본(`amendment-receipt-empty`, `detail-sangsok-amendment`). 의안정보 통합 API에 없는 본회의 수정안이다 |
| `error-config-missing.json` | `law search 상속세` (키 없음) | stderr | 3 | cli-spec.md 8절 |
| `error-not-found.json` | `ruling get --id 999999999999999999` | stderr | 4 | 실측(`detail-missing-id`) |
| `error-ambiguous.json` | `ruling get --number 서면-2025-법규재산-4289` | stderr | 5 | 가상. 두 번째 후보는 만든 값이다 |
| `error-case-ambiguous.json` | `case get --type court --number 2021두55364` | stderr | 5 | 실측 표본(`prec-search-nb`)의 두 행이 모두 일치하는 경우를 보였다. 실제 `court` 요청은 `datSrcNm=대법원`으로 거르므로 이런 목록이 오는지는 확인하지 못했다 |
| `error-type-mismatch.json` | `ruling get --id 200000000000023931` | stderr | 5 | 실측 값(`search-tribunal`)으로 만든 오류 |
| `error-lookup-incomplete.json` | `ruling get --number 서면-2025-법규재산-4289` | stderr | 5 | 가상. 한도에 걸린 경우를 가정했다 |
| `error-source-auth.json` | `law search 상속세` (IP 미등록) | stderr | 6 | 실측(`error-auth-failed`) |
| `error-source-format.json` | `law get --law-id 001561 --as-of 2023-01-02` | stderr | 7 | 실측(`error-html-page`) |
| `error-network.json` | `ruling search 상속주택 --type inquiry` (시간 초과, 세 번 시도 뒤) | stderr | 8 | 가상. `diagnostics`는 예시 값 |
| `error-network-budget-exceeded.json` | `ruling search 상속주택 --type inquiry` (요청 한도 초과) | stderr | 8 | 가상. 한도를 다 쓴 경우를 가정한 예시 값 |

#4 완료 조건의 일곱 경우는 성공(`search-inquiry`, `document-inquiry-truncated`), 빈 검색(`search-empty`), 상세 없음(`error-not-found`), 원문 미제공(`document-full-text-not-provided`), 복수 후보(`error-ambiguous`), 통신 오류(`error-network`), 파싱 실패(`error-source-format`)다.

`error-source-format.json`은 원천이 JSON이 아닌 HTML을 돌려준 경우다. `--as-of`가 시행일이 아닌 날짜이면 이 응답이 온다(#2 8절). 다만 cli-spec.md 8절의 흐름은 시행본 목록에서 시행일을 골라 요청하므로, 정상 흐름에서는 이 요청을 보내지 않는다. 예시는 원천이 예상과 다르게 응답한 경우를 보여 준다.

## 13. 검증

- 이 PR에서 한 검증: 모든 스키마와 예시 파일을 JSON으로 파싱했다. 문서의 필드 표, 스키마의 `required`·`null` 허용, 예시를 리뷰에서 서로 대조했다.
- 예시를 스키마로 검증하는 자동 테스트는 #5에서 만든다. Rust workspace와 테스트 도구를 그 이슈에서 정하기 때문이다.
- 정보 손실 점검: 18자리 문서 ID와 6자리 법령ID는 문자열이라 앞의 0이 남는다. 문서번호와 한글은 강조 표시만 지운다. 날짜는 `raw`를 함께 둔다. 첨부만 있는 문서는 1.0에서 본문 미제공으로 나오며, 첨부 정보는 잃는다(4절).

## 14. 후속 이슈에 넘기는 것

- #5: `output-examples/*.json`을 `schemas/output.schema.json`으로 검증하는 테스트.
- #6·#7·#8: 이 계약대로 출력한다. 본문 텍스트 변환 규칙(5절)을 테스트로 확정한다. 안내 문장 목록(`notice_only`)을 둔다.
- #12(완료): 판례·심사청구의 안내 문장은 `notice_only`, 심판청구의 주문은 `provided`로 확인했다(2026-11-21 실측).
- #19: 법령 출력. 현행 조문의 `effective_date`를 `eflaw` 기준으로 채운다(7절).
- 예정: 원문 HTML을 그대로 출력하는 옵션, 첨부 정보(`attachments`).
