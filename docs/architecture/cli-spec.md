# taxsift-ingest CLI 명세

이 문서는 이슈 #3의 결과다. `taxsift-ingest`의 명령 문법, 옵션의 의미·기본값·최댓값, 입력 검증, MVP 범위를 정한다. 출력 JSON의 필드, 오류 JSON의 형식, 종료 코드 번호는 #4의 [출력 계약](output-contract.md)에서 정한다. 이 문서는 오류의 종류와 발생 조건만 정한다.

원천 동작은 [국세법령정보시스템 조사](source-interface.md)(#1), [국가법령정보 조사](law-interface.md)(#2), [열린국회정보 의안 Open API 조사](assembly-interface.md)(#56, #61)에서 "실측"으로 표시한 항목만 근거로 쓴다.

## 1. 설계 기준

이 CLI의 주 사용자는 AI 에이전트다. 사람도 쓸 수 있지만, 판단이 갈리면 에이전트가 쓰기 쉬운 쪽을 고른다.

| 기준 | 정한 동작 |
|---|---|
| 기계가 읽는 출력 | 기본 출력 형식은 JSON이다. 사람이 읽을 때만 `--format text`를 준다 |
| 비대화형 | 입력을 기다리지 않는다. stdin을 읽지 않고, 프롬프트·페이저·색상·진행 표시가 없다. 터미널에서 실행하든 파이프로 실행하든 출력이 같다 |
| 자기 설명 | `taxsift-ingest capabilities`가 명령, 옵션, 허용 값, 기본값·최댓값, 지원 상태를 JSON으로 출력한다. 에이전트는 `--help` 문장을 해석하지 않아도 된다 |
| 조용한 무시 금지 | 모르는 옵션, 원천이 지원하지 않는 값, 아직 구현하지 않은 옵션은 요청을 보내기 전에 거절한다 |
| 추측 금지 | 결과가 여럿이면 첫 결과를 고르지 않는다. 후보 목록을 오류로 돌려준다 |
| 고칠 방법 제시 | 모든 오류에 원인 코드와 고칠 방법을 넣는다. 다시 실행할 명령을 알 수 있으면 명령 문자열을 넣는다 |
| 이어지는 호출 | 검색 결과의 `id`는 그대로 `get --id`에 넣을 수 있다. 다음 페이지와 본문 이어 읽기에 쓸 값을 출력에 넣는다 |
| 엄격한 입력 | 옵션은 긴 이름만 쓴다(`-h`, `-V` 제외). 자료 유형은 영문 이름으로, 날짜는 `YYYY-MM-DD`로만 받는다 |

## 2. 이름 규칙

| 항목 | 값 |
|---|---|
| 실행 파일 | `taxsift-ingest` (Windows `taxsift-ingest.exe`) |
| crate | `taxsift-ingest-core`(라이브러리), `taxsift-ingest-cli`(실행 파일) |
| 환경 변수 접두사 | `TAXSIFT_INGEST_` |
| HTTP User-Agent | `taxsift-ingest/<버전> (+https://github.com/b-raindrop/taxsift-ingest)`. 브라우저 UA를 흉내 내지 않는다 |
| 원천 이름(`source`) | `taxlaw.nts.go.kr`, `law.go.kr`, `open.assembly.go.kr`(`bill`, #74) |

조사 때 쓴 User-Agent `taxsift-ingest-research/0.1`은 조사 전용이고, 제품에서는 위 값을 쓴다. 세 원천 모두 연구용 UA로 거부되지 않았다(실측).

## 3. 명령 구성

```text
taxsift-ingest ruling search <QUERY> --type <TYPE> [검색 옵션]
taxsift-ingest ruling get (--id <ID> | --number <NUMBER>) [본문 옵션]
taxsift-ingest precedent search <QUERY> --type <TYPE> [검색 옵션]
taxsift-ingest precedent get (--id <ID> | --number <NUMBER>) [본문 옵션]
taxsift-ingest law search <QUERY> [--page <N>] [--limit <N>]
taxsift-ingest law get --law-id <LAW_ID> [--as-of <DATE>] [--include <PART>]... [본문 옵션]
taxsift-ingest law article --law-id <LAW_ID> --article <ARTICLE> [--as-of <DATE>]
taxsift-ingest law versions --law-id <LAW_ID>
taxsift-ingest law history --law-id <LAW_ID> --article <ARTICLE>
taxsift-ingest law delegation --law-id <LAW_ID> [--article <ARTICLE>] [--include admin-rules]
taxsift-ingest admrule search <QUERY> --type <notice|directive> [--page <N>] [--limit <N>]
taxsift-ingest admrule get --type <notice|directive> --id <ID> [--version <VERSION_ID>] [--max-chars <N>] [--offset <N>]
taxsift-ingest case search <QUERY> --type <court|constitutional> [--scope <name|body>] [--page <N>] [--limit <N>]
taxsift-ingest case get --type <court|constitutional> (--id <ID> | --number <CASE_NUMBER>) [--max-chars <N>] [--offset <N>]
taxsift-ingest bill search <QUERY> --assembly <N> [--proposer-kind <member|government|committee-chair>] [--result <passed|passed-original|passed-amended>] [--page <N>] [--limit <N>]
taxsift-ingest bill get --id <BILL_ID> [--include <PART>]...
taxsift-ingest cache clear
taxsift-ingest capabilities
taxsift-ingest --help | -h
taxsift-ingest --version | -V
```

명령 그룹은 원천의 자료 묶음을 따른다. 한 그룹은 한 원천만 쓰고, 실패해도 다른 원천으로 대신 조회하지 않는다.

| 그룹 | 자료 | 원천 |
|---|---|---|
| `ruling` | 해석례: 사전답변, 질의회신, 과세기준자문 | 국세법령정보시스템, 컬렉션 `question,question_gr` |
| `precedent` | 결정례·판례: 심사청구, 심판청구, 법원 판례 | 국세법령정보시스템, 컬렉션 `precedent,precedent_gr` |
| `admrule` | 국세청 행정규칙: 고시, 훈령 | 국세법령정보시스템 `/action.do`. 7절 "국세청 행정규칙" |
| `law` | 법률·시행령·시행규칙, 조문, 시행본 | 국가법령정보 Open API |
| `case` | 법원 판결(대법원·하급심), 헌법재판소 결정 | 국가법령정보 Open API(`target=prec`의 데이터출처 `대법원`, `target=detc`). 8절 "판례·헌재결정례" |
| `bill` | 국회 의안(법률안): 처리 경과, 공포 법률, 제안이유, 심사 회의 이력, 대안에 반영된 의안 | 열린국회정보 Open API. 8절 "의안" |

`--format <json|text>`는 `capabilities`와 `cache clear`를 뺀 모든 명령에 쓸 수 있고 기본값은 `json`이다. `capabilities`와 `cache clear`는 JSON만 출력하며 `--format text`는 `invalid_argument`로 거절한다.

`--no-cache`는 원천을 읽는 모든 명령에 붙일 수 있는 전역 플래그다. 캐시 읽기를 건너뛰고 원천에서 새로 읽으며, 새로 받은 결과는 캐시에 쓴다(12절). 읽을 원천이 없는 `capabilities`와 `cache clear`에 주면 `invalid_argument`(`--no-cache`)로 거절한다.

### 자료 유형 (`--type`)

| 그룹 | 값 | 원천 코드 | 자료 | 조사 근거 | 지원 상태 |
|---|---|---|---|---|---|
| `ruling` | `inquiry` | `02` | 질의회신 | 검색·상세 실측 | MVP |
| `ruling` | `advance-ruling` | `01` | 사전답변 | 검색·상세 실측(2026-11-17, 2026-11-21 재확인) | 지원(#11) |
| `ruling` | `standard-advice` | `03` | 과세기준자문 | 검색·상세 실측(2026-11-17, 2026-11-21 재확인) | 지원(#11) |
| `precedent` | `review` | `07` | 심사청구 | 검색·상세 실측(2026-11-17, 2026-11-21 재확인) | 지원(#12) |
| `precedent` | `tribunal` | `08` | 심판청구(조세심판원) | 검색·상세 실측(2026-11-17, 2026-11-21 재확인) | 지원(#12) |
| `precedent` | `court` | `09` | 판례(법원) | 검색·상세 실측(2026-11-17, 2026-11-21 재확인). 결론은 안내 문장이고 판결 내용은 본문에 있다 | 지원(#12) |

조사에서 상세를 확인하지 못한 유형(고시서면질의 `04`, 과세적부 `05`, 이의신청 `06`, 헌재 `10`, 세법해석정비 `31`)은 값으로 두지 않는다. 확인한 뒤 별도 이슈로 추가한다.

`--type`은 `search`에서 반드시 줘야 한다. 기본값을 두면 유형이 늘어난 뒤에도 에이전트가 어떤 유형을 검색했는지 명령만으로 알 수 없기 때문이다.

결정례·판례는 국세법령정보시스템에 수록된 자료만 찾는다. 전국 모든 결정·판결을 담고 있다고 보장하지 않는다. 같은 검색어 "부당행위계산부인"으로 2026-11-21에 심판청구 2,056건, 판례 1,114건, 심사청구 411건이 나왔다. 국세법령정보시스템에 없는 법원 판결과 헌재 결정은 `case` 그룹으로 찾는다(8절). 두 그룹은 서로 다른 자료 유형이라 같은 사건이 양쪽에 나올 수 있다.

## 4. MVP 범위

MVP는 `ruling search --type inquiry`, `ruling get`, `capabilities`, `--help`, `--version`이다. 구현은 #6(검색), #7(상세·문서번호), #8(CLI 연결)에서 한다.

| 명령 | MVP | 구현 이슈 | 원천 요청 | 조사 근거 |
|---|---|---|---|---|
| `ruling search --type inquiry` | 지원 | #6, #8 | `ASIPDI002PR01`, `dcmClCdCtl=["001_02"]` | #1 4·5절 |
| `ruling get --id` | 지원(해석례 세 유형) | #7, #8, #11 | `ASIQTB002PR01` | #1 6절 |
| `ruling get --number` | 지원(해석례 세 유형) | #7, #8, #11 | 문서번호로 검색한 뒤 상세 조회 | #1 7절 |
| `capabilities` | 지원 | #8 | 없음(네트워크를 쓰지 않음) | — |
| `cache clear` | 지원 | #10 | 없음(캐시 파일만 지움) | — |
| `ruling search`·`get`의 사전답변·과세기준자문 | 지원 | #11 | 질의회신과 같다. 검색은 `dcmClCdCtl=["001_01"]`·`["001_03"]` | #1 4절 |
| `precedent search`·`get` | 지원 | #12 | 해석례와 같다. 컬렉션 `precedent,precedent_gr`, 검색은 `dcmClCdCtl=["001_07"]`·`["001_08"]`·`["001_09"]` | #1 4절 |
| `law search` | 지원 | #19 | `lawSearch.do?target=law` | #2 5절 |
| `law get` | 지원 | #19 | `lawService.do?target=eflaw` | #2 6·8절 |
| `law article` | 지원 | #19 | `lawService.do?target=law&JO=` 또는 `target=eflaw&MST=&efYd=&JO=` | #2 7·8절 |
| `law versions` | 지원 | #53 | `lawSearch.do?target=eflaw&LID=&nw=1,2,3&sort=efdes` | law-interface.md 8절 |
| `law history` | 지원 | #92 | `lawService.do?target=lsJoHstInf&ID=&JO=` | law-interface.md 14절 |
| `law delegation` | 지원 | #100 | `lawService.do?target=thdCmp&knd=2&ID=`, 하위 법령ID는 `lawSearch.do?target=law&query=` | law-interface.md 15절 |
| `case search`, `case get` | 지원 | #60 | `lawSearch.do?target=prec&datSrcNm=대법원`·`target=detc`, `lawService.do?target=prec`·`detc` | law-precedent-interface.md |
| `bill search`, `bill get` | 지원 | #74 | `ALLBILLV2`, `BILLRCPV2`, `BILLINFODETAIL`, `BPMBILLSUMMARY`, `BILLJUDGECONF`, `TVBPMBILL11` | assembly-interface.md |

`law`·`ruling`·`precedent`·`case`·`bill`에는 예정 상태인 명령이 없다(`case`는 #60, `bill`은 #74, `law history`는 #92, `law delegation`은 #100으로 지원). 두 그룹은 `capabilities`에 나온다.

## 5. 검색 (`ruling search`, `precedent search`)

| 인자·옵션 | 형식 | 기본값 | 범위·검증 | 원천 매핑 | 상태 |
|---|---|---|---|---|---|
| `<QUERY>` | 문자열 | 없음(필수) | 앞뒤 공백을 지운 뒤 1자 이상 200자 이하 | `icldVcbCtl=[QUERY]` | MVP |
| `--type` | 3절의 값 | 없음(필수) | 그룹에 맞는 값만 | `dcmClCdCtl=["001_<코드>"]` | MVP는 `inquiry` |
| `--page` | 정수 | `1` | 1 이상 1,000 이하 | `startCount`(1부터 시작하는 페이지 번호) | MVP |
| `--limit` | 정수 | `10` | 1 이상 50 이하 | `viewCount` | MVP |
| `--sort` | `produced-desc`, `produced-asc`, `registered-desc`, `registered-asc` | `produced-desc` | 이 값만 허용 | `sortField=DCM_RGT_DTM/DESC`, `DCM_RGT_DTM/ASC`, `FRS_RGT_DTM/DESC`, `FRS_RGT_DTM/ASC` | MVP |
| `--from`, `--to` | `YYYY-MM-DD` | 없음(제한 없음) | 6절 | `bltnStrtDt`, `bltnEndDt`. 기준 날짜는 `--date-field` | MVP |
| `--date-field` | `produced`, `registered` | `produced` | `--from`이나 `--to` 없이 직접 주면 `invalid_argument` | `schDtBase=DCM_RGT_DTM`(`produced`, 생산일자), `FRS_RGT_DTM`(`registered`, 등록일자) | MVP |
| `--exclude` | 문자열, 여러 번 | 없음(`[]`) | 앞뒤 공백을 지운 뒤 값마다 1자 이상 50자 이하, 값은 10개 이하(입력한 개수로 센다). 같은 값은 처음 것만 남긴다 | `exclVcbCtl`(주어진 순서) | MVP |
| `--tax` | 세목 이름, 여러 번 | 없음(`[]`) | 15개 이름만 허용: 국세기본, 국세징수, 법인세, 종합소득세, 부가가치세, 양도소득세, 상속증여세, 조세특례, 국제조세, 종합부동산세, 원천세, 소비세, 주세, 교육세, 기타. 같은 값은 처음 것만 남긴다 | `ntstTlawClCdList`(코드 301, 302, 303, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314, 315, 999) | MVP |

- `<QUERY>`는 원천에 문자열 하나로 넘긴다. `|` 같은 검색 연산은 해석하지 않는다. 원천의 연산 규칙을 확인하지 않았기 때문이다(#1 5절). 제외는 `--exclude`로 한다.
- 필터·정렬 실측(2026-11-18 23:36~23:38 KST, 질의회신 "상속주택" 기준 15회 요청, 요청 사이 3초). 기준 총건수는 6,636건이다. `exclVcbCtl=["증여"]`는 3,470건이고 첫 20행에 증여가 든 행이 없었다(기준은 2행). `["증여","양도"]`는 323건이고 20행 모두 두 낱말이 없었다. `ntstTlawClCdList=["307"]`은 4,629건이고 20행 모두 `NTST_TLAW_CL_CD=307`이었다. `["307","308"]`은 5,912건으로 한 세목보다 많아 합집합(OR)이다. 2025년 범위는 `schDtBase=FRS_RGT_DTM`에서 89건, `DCM_RGT_DTM`에서 63건이고 첫 20행의 해당 날짜가 모두 2025년이었다. `sortField`는 `DCM_RGT_DTM/ASC`(1985-01-07부터), `FRS_RGT_DTM/DESC`, `FRS_RGT_DTM/ASC`(1991-07-01부터)가 모두 정렬대로 왔고 총건수는 그대로였다. `startCount=2`는 1쪽과 겹치지 않는 20행을, `startCount=10000`은 0행과 총건수를 돌려줬다. 세목 코드표(`cmnClsfCd` 19387)는 `ACMCMA001MR01`로 조회했고 `/pd/USEPDI001M.do`의 검색 화면이 `cdVval`이 3으로 시작하는 코드와 999, 15개를 보여 준다(source-interface.md 5절).
- `--date-field`는 범위를 거는 날짜만 바꾼다. 결과의 `produced_date`는 항상 생산일자이고, 정렬은 `--sort`가 정한다. 범위 없이 기준만 주면 아무 일도 하지 않는 요청이므로 무시하지 않고 `invalid_argument`로 알린다. 안 주면 `produced`로 동작한다.
- `--tax`를 여러 번 주면 합집합(OR)이다. 세목마다 따로 요청해 합치지 않는다.
- `--sort`의 다른 값은 받지 않는다. 원천은 잘못된 정렬 값에도 오류 없이 0건을 돌려주므로(#1 5절), 검증하지 않은 값을 보내면 "결과 없음"과 "요청 오류"를 구별할 수 없다.
- `--limit`은 이 요청 한 번에 돌려받을 최대 건수이고, 원천 페이지 크기(`viewCount`)와 같다. 여러 번 요청해 합치지 않는다. 상한 50은 실측 값이다. 2026-11-17 23:10 KST에 질의회신 "상속주택" 검색을 `viewCount=50`으로 1회 요청했고, `status=SUCCESS`와 서로 다른 문서 50건(응답 243KB)을 받았다. 50보다 큰 값은 시험하지 않았다.
- 쪽 검증: 원천이 요청한 `--limit`보다 많은 행을 보내면 `source_format`(`unexpected_structure`)이다. 한 쪽 안에서 `DOC_ID`가 같은 행은 처음 것만 남기고 `items`와 `returned`는 남은 행 수다. 다만 `total`을 모를 때 `has_more`와 `next_page`는 원천이 보낸 행 수로 정해서 중복 제거가 페이지 넘김을 일찍 끝내지 않는다(output-contract.md 6절). 같은 문서가 서로 다른 쪽에 나오는 것은 CLI가 한 번에 한 쪽만 요청하므로 알 수 없다. 쪽을 이어 읽는 쪽(에이전트)이 `id`로 거른다.
- 페이지는 `--limit`이 같을 때만 이어진다. 출력에는 다음 페이지 번호와 이번에 쓴 `--limit`을 넣는다(필드 이름은 #4). 다음 페이지가 없으면 그 값은 없음으로 표시한다.
- `--limit`과 `--page`를 여러 번 바꿔 가며 쓰는 일괄 수집 기능은 두지 않는다. 여러 건을 받는 방식은 12절 "여러 건 조회"의 권고를 본다.
- 빈 결과는 오류가 아니다. 성공으로 끝내고 빈 목록을 출력한다.
- 한 요청에는 한 컬렉션만 쓴다. 컬렉션을 섞으면 컬렉션마다 `viewCount`건이 와서 `--limit`의 의미가 깨진다(#1 5절).

## 6. 날짜

| 규칙 | 동작 |
|---|---|
| 형식 | `YYYY-MM-DD`만 받는다. `20250101`, `2025/01/01`, `2025-1-1`은 `invalid_argument`로 거절하고, 고친 형식을 오류에 넣는다 |
| 유효성 | 달력에 없는 날짜(`2025-02-30`)는 거절한다. 1900-01-01 이전도 거절한다 |
| 기준 | 검색의 `--from`·`--to`는 생산일자(`DCM_RGT_DTM`)다. 법령의 `--as-of`는 시행일이다 |
| 양끝 포함 | `--from`과 `--to`는 그날을 포함한다(실측: 시작일과 끝일을 같은 날로 주면 그날 문서가 나온다) |
| 한쪽만 지정 | `--from`만 주면 그날 이후 전체, `--to`만 주면 그날 이전 전체다. 비운 쪽은 원천에 빈 문자열로 보낸다 |
| 순서 | `--from`이 `--to`보다 늦으면 요청 전에 `invalid_argument`로 거절한다. 같은 날은 허용한다 |
| 시간대 | 날짜는 원천의 날짜(한국 날짜) 그대로 쓴다. 시간대 변환을 하지 않는다 |
| 미래 날짜 | 거절하지 않는다. 결과가 없으면 빈 결과다 |

## 7. 상세 (`ruling get`, `precedent get`)

| 옵션 | 형식 | 기본값 | 검증 | 상태 |
|---|---|---|---|---|
| `--id` | 숫자 문자열 | — | 숫자만. 앞의 `0`을 지킨다. 실측한 ID는 모두 18자리였지만 길이로 거절하지 않는다 | MVP |
| `--number` | 문서번호 | — | 앞뒤 공백을 지운 뒤 1자 이상 | MVP |
| `--max-chars` | 정수 | `20000` | 1 이상 200,000 이하 | MVP |
| `--offset` | 정수 | `0` | 0 이상 | MVP |
| `--related-offset` | 정수 | `0` | 0 이상. 0보다 크면 관련 문서 전체 건수보다 작아야 한다 | #54 |
| `--related-limit` | 정수 | `20` | 1 이상 1,000 이하 | #54 |

`--id`와 `--number`는 둘 중 하나만 줘야 한다. 둘 다 주거나 둘 다 빠지면 `invalid_argument`다.

### `--id`

- `ntstDcmId`로 상세를 조회한다.
- 원천이 `dcmDVO=null`을 돌려주면 `not_found`다(#1 6절).
- 문서가 있지만 그룹이 다르면 `type_mismatch`다. 예를 들어 `ruling get --id`로 심판청구 문서를 조회하면 오류에 `taxsift-ingest precedent get --id <ID>`를, `precedent get --id`로 해석례를 조회하면 `taxsift-ingest ruling get --id <ID>`를 넣는다. 다른 그룹의 결과를 대신 출력하지 않는다.
- 그룹의 유형은 모두 그대로 출력한다. 해석례 세 유형은 상세 응답의 구조가 같다(2026-11-21 재확인: 결정유형 `ZZ`, 생산기관 `01`, HTML 본문과 회신 문장). 결정례·판례 세 유형도 같은 액션과 구조다. 결정·판결 유형(`decision_type_code`, 이름은 공통코드 19375)과 심급(`instance`, 공통코드 19374)을 함께 낸다. 결론은 심판청구가 주문 문장(`provided`), 심사청구와 판례가 안내 문장(`notice_only`)이고 내용은 본문에 있다. 본문은 심사청구 HTML이 313KB까지 왔다(2026-11-21). `--max-chars`·`--offset`으로 나눠 읽는다. 문서구분 코드가 3절 유형 표에 없으면 `unsupported`(`issue` `null`, `supported_values`는 그 그룹의 유형)다. ID만으로는 유형을 알 수 없으므로, 이 판정은 상세 응답을 받은 뒤에 한다.
- 첨부: 확인한 결정례·판례 상세 3건 모두 첨부 목록(`fleDVOList`)이 `null`이고 본문은 HTML로 왔다. 출력의 `attachments`는 계속 `null`(해석하지 않음)이고, 본문 HTML이 없으면 `full_text.status`가 `not_provided`다. 추출하지 않은 첨부를 본문으로 내지 않는다.

### `--number`

원천에는 문서번호로 바로 조회하는 요청이 없다(#1 7절). 그래서 다음 순서로 찾는다.

1. 해당 그룹의 컬렉션을 문서번호로 검색한다. 문서 유형 필터는 걸지 않는다. 한 페이지는 50행이고, 최대 2페이지(100행)까지 본다. 받은 행이 50보다 적은 페이지가 나오면 그 컬렉션은 끝까지 확인한 것이다.
2. 결과의 문서번호에서 강조 표시 `<!HS>`·`<!HE>`를 지운다.
3. 입력과 결과에서 공백과 `-`를 지운 뒤 같은지 비교한다. 하이픈형(`서면-2025-법규재산-4289`)과 압축형(`서면2025법규재산4289`)이 같은 문서를 찾는다(실측). 결과의 문서번호가 비었거나 지운 뒤 빈 행(실측: 문서구분 `31`)은 어느 입력과도 일치로 보지 않는다. 그 행도 확인한 행 수에는 넣는다(#1 7절, #64).
4. 해당 그룹에서 일치가 없고 끝까지 확인했으면, 국세법령정보시스템의 다른 컬렉션(`ruling`이면 `precedent,precedent_gr`, `precedent`이면 `question,question_gr`)을 같은 방법으로 검색한다. 거기서 일치가 나오면 `type_mismatch`다. 한 요청에 한 컬렉션만 쓴다는 5절 규칙을 지킨다.
5. 일치가 정확히 1건이고 그 컬렉션을 끝까지 확인했을 때만 그 `id`로 상세를 조회한다. 상세에는 `--id`와 같은 규칙(`type_mismatch`, `unsupported`)을 적용한다.

| 경우 | 결과 |
|---|---|
| 해당 그룹에서 일치 1건, 끝까지 확인함 | 상세 출력 |
| 해당 그룹에서 일치 2건 이상 | `ambiguous`. 후보마다 `id`, 문서번호, 유형, 제목을 넣는다. 끝까지 확인하지 못했으면 후보가 더 있을 수 있다는 표시도 넣는다. 첫 건을 고르지 않는다 |
| 해당 그룹에서 일치 1건, 확인 한도에 걸림 | `lookup_incomplete`. 찾은 후보의 `id`와 `get --id` 명령을 넣는다. 확인하지 못한 행에 같은 번호가 더 있을 수 있어서 유일하다고 확정하지 않는다 |
| 해당 그룹에서 일치 0건, 다른 컬렉션에서 일치 | `type_mismatch`. 후보와 맞는 그룹의 `get --id` 명령을 넣는다 |
| 두 컬렉션 모두 일치 0건, 모두 끝까지 확인함 | `not_found` |
| 일치 0건, 어느 한 컬렉션이라도 확인 한도에 걸림 | `lookup_incomplete`. 컬렉션별로 확인한 행 수를 넣는다 |

원천 검색은 낱말 단위라 다른 문서가 함께 걸린다(#1 7절). 그래서 확인 한도에 걸린 경우를 `not_found`나 상세 출력으로 보고하지 않고 `lookup_incomplete`로 따로 구분한다. 한 번의 `--number` 조회는 검색 요청 최대 4회와 상세 요청 1회를 보낸다. 쪽 검증(요청한 행 수 초과 거절, 같은 `DOC_ID` 제거)은 검색과 같은 함수를 쓴다(5절). 확인한 행 수와 쪽이 가득 찼는지는 중복을 빼기 전의 행 수로 센다.

### 본문 크기

상세 본문은 실측 6.6KB~111KB였다(#1 6절). 에이전트의 컨텍스트를 한 번에 채우지 않도록 기본 상한을 둔다.

- `--max-chars`는 본문(#4에서 정하는 본문 필드)에 넣을 최대 글자 수다. 글자는 Unicode 문자 단위로 센다.
- `--offset`은 본문 앞에서 건너뛸 글자 수다.
- 본문이 잘렸으면 출력에 잘렸다는 표시, 전체 글자 수, 이어 읽을 `--offset` 값을 넣는다(필드 이름은 #4). 에이전트는 같은 명령에 그 값을 `--offset`으로 줘서 이어 읽는다.
- `--offset`의 기본값 0은 본문이 비어 있거나 원천이 본문을 주지 않은 문서에서도 허용한다. 이때는 메타데이터와 본문 미제공 상태를 출력한다(상태 표현은 #4). 0보다 큰 `--offset`이 전체 글자 수 이상이면 `invalid_argument`다.
- 본문 외의 메타데이터(문서번호, 제목, 요지 등)는 자르지 않는다. 관련 문서 목록만 아래 규칙으로 나눠 받는다.
- 같은 문서를 이어 읽는 요청은 TTL 안에서 캐시에서 채운다(12절). 원천에 다시 요청하지 않고, `--no-cache`를 주면 새로 읽는다.

### 관련 문서 목록

관련 문서(`trilPsagList`)는 한 문서에 1,826건까지 왔다(2026-11-23, 심사청구 `심사-양도-2025-0010`과 과세기준자문 `기준-2025-법규재산-0116`). 원천은 상세 응답 한 번에 목록 전체를 주고 목록만 따로 받는 요청이 없다(source-interface.md 6절).

- `--related-offset`은 목록 앞에서 건너뛸 건수이고, `--related-limit`은 출력에 넣을 최대 건수다. 기본값(0, 20)이면 1.3까지와 같은 앞 20건이 나온다.
- 뒤에 남은 항목이 있으면 출력의 `related_documents.next_offset`에 다음 `--related-offset` 값을 넣는다(필드는 output-contract.md 4절). 에이전트는 같은 명령에 그 값을 주어 다음 쪽을 받는다. 상세 응답이 캐시에 있으므로 원천 요청은 늘지 않는다.
- `--related-limit`이 범위를 벗어나면 요청 전에 `invalid_argument`다. 0보다 큰 `--related-offset`이 전체 건수 이상이면 응답을 받은 뒤 `invalid_argument`다.
- 최댓값 1,000은 실측한 최대 1,826건을 두 번에 받는 크기다. 한 번에 전부 내지 않아 출력 크기가 묶인다.

### 국세청 행정규칙 (`admrule`, #106)

국세청 고시·훈령의 목록과 본문을 국세법령정보시스템에서 읽는다(source-interface.md 12절). 인증키가 없어도 된다. 국가법령정보의 행정규칙 API는 쓰지 않는다.

| 명령·옵션 | 형식 | 기본값 | 검증 | 원천 매핑 |
|---|---|---|---|---|
| `--type` | `notice`(고시), `directive`(훈령) | 필수 | 그 밖의 값은 `invalid_argument`(허용 값 안내) | `ntarClCd` `01`, `03` |
| `admrule search <QUERY>` | 문자열 | 필수 | 앞뒤 공백을 지운 뒤 1자 이상 200자 이하 | `ASISTF001MR01`의 `searchKeyword`. `ntstSjtClCd`는 항상 `All` |
| `admrule search --page` | 정수 | `1` | 1 이상 1,000 이하 | `pageIndex` |
| `admrule search --limit` | 정수 | `10` | 1 이상 100 이하 | `recordCountPerPage` |
| `admrule get --id` | 숫자 문자열 | 필수 | 숫자만. 앞의 `0`을 지킨다 | `ntarBscId` |
| `admrule get --version` | 숫자 문자열 | 없음(최신 판) | 숫자만 | `ntarBrkdId` |
| `admrule get --max-chars`, `--offset` | 위 표와 같음 | 위 표와 같음 | 위 "본문 크기"와 같음 | — |

- `admrule search`는 이름 부분 일치다(실측: 고시 "기준시가" 14건). 결과를 원천 순서(발령일 내림차순으로 보였다) 그대로 낸다. `total`은 `recordCount`다. 행의 `ntarClCd`가 요청한 유형과 다르거나, 요청한 `--limit`보다 많은 행이 오거나, `ntarBscId`·`ntarNm`·`ntarPmgDt`가 없거나 형식이 다르면 `source_format`(`unexpected_structure`)이다.
- 세 액션 모두 행 목록 필드(`notcFeldDVOList`, `ntarHsryInqrCtlDVOList`, `mndtAmstRuleDetailDVOList`)가 배열이어야 한다. 원천은 결과가 없어도 빈 배열을 줬다(실측). 필드가 없거나 `null`이면 빈 결과나 `not_found`로 보지 않고 `source_format`(`unexpected_structure`)이다. 값이 없어도 되는 필드(`ntstJrsdDnoNm`, `ntstSjtClCd`, `ntstSjtClNm`, `ntarPmgNo`, `ntarEnfrDt`, `fleId`)도 없음·`null`·빈 문자열만 "값 없음"으로 보고, 문자열이 아닌 값이 오면 `source_format`(`unexpected_structure`)이다.
- `admrule get`은 연혁(`ASISTA011PR03`, `ntarBscId`, `ntarClCd`)을 받아 판 목록을 만들고, 고른 판의 상세(`ASISTA011PR02`, `ntarBscId`, `ntarBrkdId`)를 받는다. 원천 읽기는 2회다.
- 연혁이 빈 목록이면 `not_found`(`admin_rule`)다. 원천은 없는 ID와 유형을 틀린 요청에 같은 빈 목록을 준다(실측). 그래서 안내에 다른 `--type`으로 다시 부르는 명령을 넣는다.
- `--version`이 없으면 발령일(`ntarPmgDt`)이 가장 늦은 판을 고른다. 같은 날 판이 여럿이면 발령번호(`ntarPmgNo`, 숫자로 비교)가 가장 큰 판이다. 그래도 둘 이상이거나 발령일이 없거나 형식이 다르면 `source_format`(`unexpected_structure`)이다. 고른 판은 "최신 발령 판"이고 시행 중인지는 판정하지 않는다. 최신 판의 시행일이 비어 오고 `ntarEnfrCl`이 모든 판에서 `N`이었기 때문이다(source-interface.md 12절).
- `--version`이 있으면 연혁에 그 `ntarBrkdId`가 있어야 한다. 없으면 상세를 요청하지 않고 `not_found`(`version`)다.
- 연혁 행은 `ntarBscId`가 요청과 같고, `ntarBrkdId`가 숫자이며 서로 다르고, `ntarPmgDt`가 날짜로 읽히는 8자리여야 한다. 아니면 `source_format`(`unexpected_structure`)이다. 상세 첫 행의 `fleId`가 있는데 숫자가 아닐 때도 같다.
- 상세가 빈 목록이면 `source_format`(`unexpected_structure`)이다. 연혁에 있는 판이기 때문이다. 행의 `ntarBscId`·`ntarBrkdId`가 요청과 다를 때도 같다.
- 본문은 행 순서대로 `ntarTextCntn`을 output-contract.md 5절 "국세 본문의 텍스트 변환"으로 바꿔 줄을 바꿔 잇는다. 1 MiB 상한도 같다. 장 제목 행도 넣는다. `ntarTextCntn`이 문자열이나 `null`이 아니면 `source_format`(`unexpected_structure`)이다. 모든 행의 `ntarTextCntn`이 비어 있으면(실측: 간편장부 고시는 첨부 파일뿐) `full_text.status`가 `not_provided`다. 첨부 파일은 `fleId`만 내고 내려받지 않는다. 내려받는 경로를 확인하지 못했다.
- 응답은 캐시한다(12절). 같은 판을 `--offset`으로 이어 읽으면 원천 요청이 늘지 않는다.
- `--format text`는 규칙 이름, 유형, 판(발령일·발령번호), 본문, 출처 줄을 쓴다. 검색은 항목마다 `<id> <발령일> <이름> (<소관 부서>)` 한 줄이다.
- 법률 조문에서 위임 행정규칙을 찾는 방법은 8절 `law delegation --include admin-rules`다. 그 이름으로 `admrule search`를 부르고 `name`이 같은 항목을 고른다. 국세법령정보시스템 안에는 법령에서 행정규칙으로 가는 자료가 없다(source-interface.md 12절).

## 8. 법령 (`law`)

법령 명령은 국가법령정보 인증키가 있어야 한다. 키는 `TAXSIFT_INGEST_LAW_OC` → `LAW_OC` → `~/.config/taxsift-ingest/config.json`의 `law.oc` 순서로 읽는다. 셋 다 없으면 요청을 보내기 전에 `config_missing`으로 끝낸다. `ruling`·`precedent` 명령은 키를 읽지 않고, 키가 없어도 동작한다. `case` 명령(아래 "판례·헌재결정례")도 같은 키를 같은 순서로 읽는다.

| 명령·옵션 | 형식 | 기본값 | 검증 | 원천 매핑 |
|---|---|---|---|---|
| `law search <QUERY>` | 문자열 | 필수 | 1자 이상 200자 이하 | `lawSearch.do?target=law&query=` (현행 법령) |
| `law search --page` | 정수 | `1` | 1 이상 1,000 이하 | `page` |
| `law search --limit` | 정수 | `10` | 1 이상 100 이하 | `display`(가이드 최대 100, 실측 100) |
| `--law-id` | 6자리 숫자 문자열 | 필수 | 숫자 6자리. `1561`처럼 0을 뺀 값은 거절하고 `001561`을 오류에 넣는다 | `ID` |
| `--as-of` | `YYYY-MM-DD` | 없음(현행) | 6절 | #2 8절의 흐름 |
| `law article --article` | 아래 문법 | 필수 | 아래 문법 | `JO` 6자리 |
| `law get --max-chars`, `--offset` | 7절과 같음 | 7절과 같음 | 7절과 같음 | — |
| `law get --include` | `supplementary-provisions`, `amendment-text`, `revision-reason` | 없음 | 그 밖의 값은 `invalid_argument`(허용 값 안내). 여러 번 쓸 수 있고 같은 값은 한 번으로 친다 | 같은 전문 응답의 `부칙`, `개정문`, `제개정이유` (#52) |
| `law versions --law-id` | 위 `--law-id`와 같음 | 필수 | 위와 같음 | `lawSearch.do?target=eflaw&LID=&nw=1,2,3&sort=efdes` (#53) |
| `law history --law-id` | 위 `--law-id`와 같음 | 필수 | 위와 같음 | `ID` |
| `law history --article` | 아래 "조문 번호" 문법 | 필수 | `law article`과 같음 | `JO` 6자리 |
| `law delegation --law-id` | 위 `--law-id`와 같음 | 필수 | 위와 같음. 법률이 아닌 법령ID는 응답을 받은 뒤 거절한다(아래) | `ID` |
| `law delegation --article` | 아래 "조문 번호" 문법 | 없음(모든 조문) | `law article`과 같음 | 원천에 조문 인자가 없어 CLI가 고른다 |
| `law delegation --include` | `admin-rules` | 없음 | 그 밖의 값은 `invalid_argument`(허용 값 안내). 같은 값은 한 번으로 친다 | 인용조문 3단비교(`knd=1`)의 `위임행정규칙목록` (#106) |

- `law search`는 법령명 부분 일치다. "상속세 및 증여세법"으로 검색하면 법률, 시행령, 시행규칙 3건이 나온다(실측). 이름이 같은 법령을 고르지 않고 결과를 모두 출력한다. 에이전트가 결과의 법령ID로 `law get`을 부른다.
- `law search`의 정렬, 본문 검색(`search=2`), 시행일·공포일 범위는 조사에서 확인하지 않아 두지 않는다.
- `--as-of`가 없으면 현행 시행본을 조회한다(`target=eflaw&ID=`). 현행 시행일은 이 응답의 시행일자로 판단한다(#2 6절). 법령일련번호는 전문에 없어서 현행 시행본 목록(`target=eflaw&LID=&nw=3`)에서 시행일자가 같은 행을 찾는다. 원천 읽기는 2회다.
- `--as-of`가 있으면 시행본 목록(`target=eflaw&LID=&nw=1,2,3`, `law versions`와 같은 요청)에서 시행일자가 기준일 이하인 가장 늦은 시행본을 고르고, 그 시행본의 법령일련번호와 시행일자로 조회한다(#2 8절). 그 시행일자의 행이 둘 이상이면 공포일자, 다음으로 공포번호가 가장 늦은 행을 고른다. 목록의 행 순서로 고르지 않는다. 그 행들의 공포일자·공포번호가 없거나 가장 늦은 값이 같은 행이 둘 이상이면 `source_format`이다(#65, law-interface.md 8절). 기준일 이하 시행본이 없으면 `not_found`(`version`), 목록이 0건이면 `not_found`(`law`)다. 현행 전문은 읽지 않는다(#69). 원천 읽기는 목록 쪽 수에 선택한 시행본 1회를 더한 것이다.
- 두 경우 모두 시행본 목록은 `law versions`와 같은 규칙으로 받는다. 끝까지 받지 못하거나, 쪽이 어긋나거나, 다른 법령의 행이 오면 일부로 고르지 않고 `source_format`이다.
- `law get --include`는 전문 응답에 든 부칙(`supplementary-provisions`), 개정문(`amendment-text`), 제개정이유(`revision-reason`)를 별도 필드로 함께 낸다(output-contract.md 7절). 요청한 항목만 해석하고, 원천 요청은 늘지 않는다. `--as-of`와 함께 쓰면 고른 시행본의 값이다. `--max-chars`·`--offset`은 본문에만 걸리고 요청한 항목은 모두 낸다. 원천에 그 항목이 없으면 `not_provided`이고, 형식이 다르면 `source_format`이다.
- `law versions`는 법령ID 하나의 시행본(연혁·현행·시행예정)을 원천 순서인 시행일자 내림차순으로 모두 낸다. 원천 목록을 100행씩 넘기며 받고, 받은 서로 다른 행 수가 첫 쪽의 `totalCnt`와 정확히 같을 때만 출력한다. 빈 쪽, 같은 쪽 반복, 20쪽 상한, 요청한 100행보다 많은 행, 쪽마다 다른 `totalCnt`, `totalCnt`보다 많은 행이면 일부만 내지 않고 `source_format`으로 끝낸다. 완전히 같은 행이 두 번 오면 한 항목으로 세므로 원천이 그 행을 건수에 넣었다면 같은 이유로 실패한다. 같은 공포본이 시행일만 다른 두 행으로 오면 두 항목으로 낸다. 항목의 시행일자를 `law get --as-of`에 넣으면 그 시행본을 읽는다. 다만 같은 시행일자에 공포본이 둘 이상인 날이 있다(law-interface.md 8절). 이런 날의 `--as-of`는 위 규칙대로 가장 늦게 공포된 시행본을 고른다.
- `law history`(#92)는 조문 하나의 변경 이력, 곧 그 조문이 바뀐 시행본 목록을 낸다(law-interface.md 14절). 원천은 `lawService.do?target=lsJoHstInf&ID=&JO=&display=100&page=<N>`이다. 인자 검증은 키를 읽기 전에 끝낸다.
  - 쪽 넘김은 `law versions`와 같은 규칙이다. 100행씩 받고, 받은 서로 다른 행 수가 첫 쪽의 `totalCnt`와 정확히 같을 때만 출력한다. 빈 쪽, 같은 쪽 반복, 20쪽 상한, 요청한 100행보다 많은 행, 쪽마다 다른 `totalCnt`, `totalCnt`보다 많은 행이면 일부만 내지 않고 `source_format`(`unexpected_structure`)이다. 완전히 같은 행이 두 번 오면 한 항목으로 센다. `page`는 실측으로 확인했다(2026-12-05: 국세기본법 제26조의2를 `display=10`으로 받으면 1쪽과 2쪽이 50행의 1~10행, 11~20행이었다). 마지막 쪽 뒤의 쪽은 행 없이 `totalCnt`가 `"0"`으로 온다. 첫 쪽의 `totalCnt`만큼 받으면 멈추므로 그 쪽은 요청하지 않는다. 실측한 조문 4개는 12~50행이라 한 쪽이었다.
  - 행마다 `조문정보.조문번호`가 요청한 `JO`와 같고, 응답 최상위 `법령ID`가 요청한 법령ID와 같아야 한다. 다르면 `source_format`(`unexpected_structure`)이다. `법령정보.법령일련번호`(숫자 문자열), `조문정보.조문변경일`(날짜로 읽히는 8자리), `법령정보.공포일자`, `법령정보.공포번호`가 없거나 형식이 달라도 같다. 이 넷은 시행본을 가리키고 개정 사건을 잇는 데 쓰기 때문이다.
  - 항목 순서는 원천 순서가 아니다. 조문변경일, 공포일자, 공포번호(숫자로 비교) 오름차순으로 정렬하고, 셋이 같으면 원천 순서를 지킨다. 원천은 대체로 공포일자 오름차순이라 조문변경일 순서가 아니다(실측: 19940101 행 다음에 19931231 행).
  - 같은 조문변경일의 행이 여럿이면(같은 날 시행된 공포본이 여럿) 모두 낸다. 같은 공포본이 조문변경일 둘로 오는 행(늦춘 시행)도 두 항목이다. 국세기본법 제26조의2 50행은 (`law_serial_no`, `effective_date`)이 모두 시행본 목록의 (법령일련번호, 시행일자)와 맞았다. 다만 제정 행의 조문변경일이 공포일자인 예(법령ID `001971` 제5조의 19990208)가 있어, 시행본 목록에 없는 쌍이 올 수 있다. CLI는 시행본 목록과 대조하지 않는다.
  - 응답의 `조문링크`는 내지 않는다. `OC` 자리에 `test`가 왔지만 다른 법령 응답의 상세 링크처럼 키가 들어갈 수 있는 값이기 때문이다.
  - 항목의 `effective_date`를 `law article --as-of`에 넣으면 그 날짜에 시행 중인 조문을 읽는다. 같은 날 시행된 공포본이 여럿이면 `--as-of`는 가장 늦게 공포된 시행본을 고르므로(위 `--as-of` 규칙), 행마다 공포본을 지정해 읽을 수는 없다. 그 날짜에 시행 중인 조문 본문은 하나라서 쟁점 당시의 조문을 고르는 데는 문제가 없다(law-interface.md 14절 "시행본 조문과 대조"의 20250101 두 행은 본문이 같았다). 공포본마다 제개정이유·부칙을 고르는 조회는 이 명령에 넣지 않는다.
  - 시행예정 시행본도 이력에 나온다(실측: 개별소비세법 제20조의 시행일 20280101 행). 삭제된 조문의 이력에는 삭제한 공포본의 행이 `변경사유` `조문변경`으로 온다(실측: 국세기본법 제30조. 삭제를 따로 표시하지 않는다). 삭제 여부는 그 날짜의 조문 본문(`law article --as-of`)으로 확인한다.
  - 행이 0건이면(`totalCnt` `"0"`, 행 키 없음) 법령ID가 없는 경우와 조문이 없는 경우의 응답이 같다(실측). 그래서 시행본 목록(`law versions`와 같은 요청)을 `display=1`로 한 번 더 받아 0건이면 `not_found`(`law`), 1건 이상이면 `not_found`(`article`)다. 이때 원천 읽기는 2회다.
  - 원천 읽기는 이력 쪽 수(1~20회)이고, 이력이 0건이면 2회다. 응답은 캐시하지 않는다.
- `law delegation`(#100)은 법률 조문이 위임한 시행령·시행규칙 조문, 곧 위임조문 3단비교를 낸다(law-interface.md 15절). 원천은 `lawService.do?target=thdCmp&knd=2&ID=&type=JSON`이다. 인자 검증은 키를 읽기 전에 끝낸다.
  - **현행만 준다.** 원천이 현행 법률의 비교만 준다(과거 공포본의 `MST`를 넣어도 현행이 왔다). 그래서 `--as-of`가 없고 `MST`도 보내지 않는다. 하위 조문은 현행 조문을 가리킨다. `capabilities`의 `constraints[]`에도 이 제약을 적는다.
  - 원천은 법령 하나 전체를 준다. `--article`이 있으면 그 조문만, 없으면 모든 조문을 원천 순서대로 낸다. 연결이 없는 조문도 빈 목록으로 낸다. 원천의 법률조문 표에 `--article`의 조문이 없으면 `not_found`(`article`)다.
  - 원천 행은 (법률 조문, 시행령 조문, 시행규칙 조문) 짝이다. 같은 법률 조문의 행을 모아, 시행령 조문마다 그 조문이 위임한 시행규칙 조문을 묶고, 시행령 조문 없이 온 시행규칙 조문은 법률이 직접 위임한 조문으로 따로 둔다(output-contract.md 7절). 같은 조문은 처음 나온 자리에 한 번만 둔다.
  - `시행령조문.법령명`이 빈 문자열이면 바로 앞 행과 같은 시행령 조문이고, 그 조문의 법령명을 쓴다(실측 46행 모두. 빈 행이 이어져도 같다). 앞 행에 시행령 조문이 없거나, 앞 행이 같은 법률 조문이 아니거나, 시행령 조문 번호가 다르면 `source_format`(`unexpected_structure`)이다. `시행규칙조문.법령명`은 앞 행에서 이어받지 않는다. 비어 있으면 `source_format`(`unexpected_structure`)이다(실측 231행은 모두 값이 있었다).
  - 행마다 법률 조문과 하위 조문의 `조번호`(4자리 숫자, `0000` 아님)와 `조가지번호`(2자리 숫자)가 있어야 하고, 같은 법률 조문의 행은 이어서 와야 한다. 아니면 `source_format`(`unexpected_structure`)이다. `기본정보.법령ID`가 요청한 법령ID와 같아야 하고, `기본정보`의 `법령일련번호`·`공포일자`·`공포번호`·`시행일자`가 없거나 형식이 달라도 같다. `삼단비교존재여부`는 `Y`나 `N`이어야 한다. `Y`인데 `법률조문`이 없거나 빈 배열이어도 `source_format`이다(`--article`이 있어도 `not_found`로 보지 않는다).
  - 응답의 `기준법령명`이 있고 `기본정보.법령명`과 다르면 결과를 내지 않고 `invalid_argument`(`--law-id`)다. 시행령의 법령ID를 넣으면 그 시행령에 위임한 법률 가운데 하나(소득세법 시행령은 법인세법)의 비교가 오기 때문이다(실측). 안내에 법률의 법령ID를 넣으라고 쓴다.
  - `삼단비교존재여부`가 `N`이면 성공으로 내고 `available` `false`, 조문 목록은 비어 있다(실측: 대한민국헌법). 이때 `--article`의 조문이 있는지는 확인하지 않는다.
  - 본문이 비어 있으면(없는 법령ID의 실측 응답은 0바이트) 시행본 목록을 `display=1`로 한 번 더 받아 0건이면 `not_found`(`law`), 1건 이상이면 `source_format`(`unexpected_structure`)이다.
  - 하위 법령의 법령ID는 원천이 주지 않는다. 출력에 넣을 서로 다른 하위 법령 이름마다 현행법령 검색(`lawSearch.do?target=law&query=<이름>&display=100`)을 한 번 하고, `법령명한글`이 이름과 정확히 같은 행이 1건이면 그 법령ID를 쓴다. 그 행의 법령ID가 6자리 숫자가 아니면 `source_format`(`unexpected_structure`)이다. 0건이거나 2건 이상이거나 `totalCnt`가 받은 행보다 많으면 `law_id`는 `null`이다. 검색 요청이 실패하면 일부를 내지 않고 그 오류로 끝낸다.
  - 응답의 `위임3단비교상세링크`, 장·절·관 제목(법률 조문의 `조내용`), 하위 조문의 `조제목`·`조내용`은 내지 않는다. 시행령 조문의 제목은 원천이 비워 주어 조문마다 값이 고르지 않기 때문이다. 하위 조문은 `law article --law-id <law_id> --article <label>`로 읽는다.
  - 원천 읽기는 3단비교 1회에 하위 법령 이름 수를 더한 것이다(소득세법 전체는 3회). `--include admin-rules`가 있고 `available`이 `true`이면 1회를 더한다(아래). 본문이 비면 2회다. 응답은 캐시하지 않는다.
  - `--include admin-rules`(#106)이면 인용조문 3단비교(`lawService.do?target=thdCmp&knd=1&ID=&type=JSON`)를 한 번 더 받아, 법률 조문마다 `위임행정규칙목록.위임행정규칙`(객체나 배열)의 규칙 이름과 조번호를 낸다(output-contract.md 7절 `admin_rules`). 위임조문 응답(`knd=2`)과 같은 규칙으로 `기본정보.법령ID`가 요청과 같고 `삼단비교존재여부`가 `Y`여야 한다. 응답 최상위 키는 `ThdCmpLawXService`다(`knd=2`는 `LspttnThdCmpLawXService`). 같은 법률 조문의 행이 여럿이면 처음 나온 순서로 같은 (이름, 조번호, 가지 번호)를 한 번만 둔다.
  - `위임행정규칙명`이 빈 문자열이거나, `위임행정규칙조번호`(4자리 숫자, `0000` 아님)·`위임행정규칙조가지번호`(2자리 숫자)가 없거나 형식이 다르면 `source_format`(`unexpected_structure`)이다. `--article`이 없을 때 위임 행정규칙이 있는 법률 조문이 `knd=2`의 법률 조문에 없어도 같다(2026-12-06 소득세법 실측: 두 응답의 법률 조문 325개가 같았다). `--article`이 있으면 행마다 조번호·가지번호 형식만 보고, 규칙 목록은 그 조문 것만 확인한다. 출력하지 않는 조문의 값으로 실패하지 않게 하려는 것이다.
  - 조번호가 시행령·시행규칙·법률 가운데 어느 조문인지는 원천이 밝히지 않아 그대로 낸다(source-interface.md 12절: 소득세법 34항목 가운데 시행령 조문 25, 시행규칙 조문 3, 법률 조문 자신 6).
  - 원천이 규칙 ID를 주지 않으므로 국세법령정보시스템 문서와 잇지 않는다. 한 명령은 한 원천만 쓴다(3절). 이름으로 `admrule search`를 따로 부른다(7절 "국세청 행정규칙"). 다른 기관의 규칙(예: 한국표준산업분류)도 이름이 그대로 나오고, 국세법령정보시스템에서 찾지 못한다.
  - `--include`가 없으면 `knd=1`을 요청하지 않고 `admin_rules`는 `null`이다.
  - `--format text`는 법률 이름과 법령ID, "현행" 표시, 조문마다 `제20조 → 소득세법 시행령(003956) 제38조 → 소득세법 시행규칙(007507) 제15조의4` 꼴의 줄을 쓰고 마지막 줄에 출처를 쓴다. `--include admin-rules`이면 위임 행정규칙을 조문마다 `제160조 ⇒ 간편장부 고시 (제208조)` 꼴로 더 쓴다.
- 법령ID가 없으면 `not_found`, 요청한 조문이 없으면 `not_found`다. 오류에 어느 쪽이 없는지 넣는다.

### 조문 번호 (`--article`)

| 입력 | `JO` | 허용 |
|---|---|---|
| `18` | `001800` | 예 |
| `18의2` | `001802` | 예 |
| `제18조` | `001800` | 예 |
| `제18조의2` | `001802` | 예 |
| `18-2`, `18조의2`, `제18조 의2` | — | 아니요. 허용 형식을 오류에 넣는다 |
| `제18조제1항` | — | 아니요. 항·호·목 단위 조회는 확인하지 않았다(#2 4절) |

조 번호는 1~9999, 가지 번호는 1~99다. 조 번호는 4자리, 가지 번호는 2자리로 0을 채워 `JO`를 만든다(#2 7절). 원천이 요청과 다른 조문을 돌려주면 출력하지 않고 원천 응답 오류로 처리한다(#2 7절, #19).

### 판례·헌재결정례 (`case`)

법원 판결과 헌법재판소 결정을 국가법령정보 Open API에서 찾고 원문을 읽는다(#60, 조사 law-precedent-interface.md). 국세법령정보시스템에 수록된 판례(`precedent --type court`)와 다른 자료 유형이다. 법령 명령과 같은 인증키를 쓰고, 키가 없으면 요청 전에 `config_missing`이다. 응답은 캐시하지 않는다(12절).

| `--type` | 자료 | 목록 요청 | 본문 요청 |
|---|---|---|---|
| `court` | 법원 판결. 데이터출처명 `대법원` 행만 쓴다. 하급심 판결도 이 출처에 들어 있고 법원으로 거르지 않는다 | `lawSearch.do?target=prec&datSrcNm=대법원` | `lawService.do?target=prec&ID=` |
| `constitutional` | 헌법재판소 결정 | `lawSearch.do?target=detc` | `lawService.do?target=detc&ID=` |

| 인자·옵션 | 형식 | 기본값 | 검증 | 원천 매핑 |
|---|---|---|---|---|
| `--type` | `court`, `constitutional` | 없음(필수) | 이 두 값만 | 위 표 |
| `case search <QUERY>` | 문자열 | 필수 | 앞뒤 공백을 지운 뒤 1자 이상 200자 이하 | `query` |
| `case search --scope` | `name`, `body` | `name` | 이 두 값만 | `name`은 `search`를 보내지 않는다(응답 `section` `evtNm`, 사건명). `body`는 `search=2`(`section` `bdyText`, 본문). 실측: `court`(`datSrcNm=대법원`과 함께)와 `constitutional` 모두 두 값으로 결과가 왔다 |
| `case search --page` | 정수 | `1` | 1 이상 1,000 이하 | `page`. 실측: `court`(`datSrcNm=대법원`과 함께)에서 `page=1`·`page=2`가 서로 다른 행을 줬고, `constitutional`은 `page=2`에 3행이 왔다 |
| `case search --limit` | 정수 | `10` | 1 이상 100 이하 | `display`. 실측 100(`court`는 `name`·`body` 범위 모두, `constitutional`은 `body` 범위). 100보다 큰 값은 시험하지 않았다 |
| `case get --id` | 숫자 문자열 | `--number`와 둘 중 하나 | 숫자 1자 이상 10자 이하. 앞의 0을 지우지 않는다. 실측 일련번호는 5~6자리이고 10자는 입력 검증용 상한이다 | `ID`(`판례일련번호`, `헌재결정례일련번호`) |
| `case get --number` | 사건번호 | `--id`와 둘 중 하나 | 공백을 모두 지운 뒤 1자 이상 50자 이하 | `nb`(아래 흐름) |
| `case get --max-chars`, `--offset` | 7절과 같음 | 7절과 같음 | 7절과 같음 | `판례내용`, `전문`에만 건다 |

- 목록의 데이터출처: 국세법령정보시스템 출처 행은 본문을 받을 수 없고, 지방세법령정보시스템 출처 행은 같은 사건이 `대법원` 출처에도 있어서 뺀다(law-precedent-interface.md 5·11절). `constitutional`에는 출처 조건이 없다.
- `--number` 흐름: `nb=<사건번호>`로 목록을 한 번 요청한다(`display=100`, `court`는 `datSrcNm=대법원`도 함께). 응답 행의 `사건번호`에서 공백을 지운 값이 입력과 같은 행만 일치로 본다. 원천 `totalCnt`만큼 받았으면 "끝까지 확인함"이다. 결과는 다음과 같다.
  - 일치 1건이고 끝까지 확인했으면 그 일련번호로 본문을 조회한다.
  - 일치 2건 이상이면 `ambiguous`다. 첫 건을 고르지 않는다. `complete`는 끝까지 확인했는지다. 같은 사건번호가 법원마다 겹치는지는 확인하지 못했다(2026-11-24 `상속세` 목록 100행에는 겹친 번호가 없었다).
  - 일치 0건이고 끝까지 확인했으면 `not_found`다.
  - 끝까지 확인하지 못했고 일치가 2건 미만이면 `lookup_incomplete`다. `checked[]`는 `{collection: "prec" 또는 "detc", rows: 받은 행 수, complete: false}` 하나다.
- 사건번호 입력은 `2021두55364`, `2009헌바146`처럼 법원·재판소 이름 없이 준다. `대법원` 출처의 하급심 행도 사건번호에 법원 이름이 없다(실측 `2024구합56313` 서울행정법원, `2024누50423` 서울고등법원). 법원 이름이 붙은 `서울행정법원2025구합53359`는 국세법령정보시스템 출처 행에서 본 형식이고 이 유형에는 나오지 않는다. `대법원 2021두55364`처럼 이름을 붙이면 공백을 지운 값(`대법원2021두55364`)이 응답 사건번호와 같지 않아 `not_found`가 된다. 오류의 `hint`에 이 형식을 적는다.
- `--id`는 원천 일련번호로 본문을 바로 읽는다. 본문 응답에는 `데이터출처명`이 없어 출처를 확인하지 못한다. 그래서 `case search`나 `--number`가 낸 `id`(`court`는 `대법원` 출처 행)를 넣는 것을 전제로 한다. 다른 출처 행의 일련번호를 넣으면 그 행이 나올 수 있다. 지방세법령정보시스템 출처 행은 본문이 오고(형식이 다르다), 국세법령정보시스템 출처 행은 원천이 본문을 주지 않아 `not_found`다(law-precedent-interface.md 6절). 출처를 확인하려고 요청을 더 보내지 않는다. 일련번호로 출처를 거르는 목록 요청이 없다.
- 응답 판정:

| 경우 | 결과 |
|---|---|
| 검색 결과 없음(`totalCnt` `"0"`, 행 키 없음) | 성공, 빈 목록 |
| 행이 1개라 배열이 아닌 객체로 옴 | 배열과 같이 처리한다 |
| 본문 응답의 최상위 키가 `Law`(없는 일련번호) | `not_found`(`target` `case`) |
| 본문이 0바이트 | `source_format`(`not_json`) |
| 최상위 키나 필수 필드가 다름(판례 `PrecService`, 헌재 `DetcService`가 아님 등) | `source_format`(`unexpected_structure`) |
| 인증 실패 | `source_auth`(law-interface.md 10절과 같은 판정) |

- 본문: `판시사항`, `판결요지`(헌재 `결정요지`), `참조조문`, `참조판례`, 헌재의 `심판대상조문`을 따로 낸다. 판결문 전문(`판례내용`, 헌재 `전문`)은 `full_text`로 내고 `--max-chars`·`--offset`을 적용한다. `<br/>`는 줄바꿈으로 바꾸고, 줄마다 앞뒤 공백을 지우고 빈 줄을 뺀다. 그 밖의 글자는 바꾸지 않는다.
- 법원 판결은 본문 머리의 전심 표지(【원심판결】, 【원심결정】, 【제1심판결】, 【환송 전 당심판결】 등 이름이 `판결`·`결정`으로 끝나는 표지)를 `prior_decisions`로 나눠 낸다(#89, output-contract.md 7절). 표지 뒤 글자를 법원·날짜·사건번호로 나누지 못하면 원문만 낸다. 헌재 결정은 읽지 않는다(`null`). 상급심을 가리키는 표지는 원천에 없다(law-precedent-interface.md 13절).
- 응답에 든 상세 링크(`판례상세링크`, `헌재결정례상세링크`)에는 `OC` 값이 들어 있어 출력하지 않는다.
- 출력에는 출처(법제처 국가법령정보센터)를 남긴다. 판결문·결정문은 「저작권법」 제7조의 보호받지 못하는 저작물이다(law-precedent-interface.md 2절).

### 의안 (`bill`)

국회 의안(법률안)을 열린국회정보 Open API에서 찾고 읽는다(#74, 조사 [assembly-interface.md](assembly-interface.md)). 법령·`case`와 원천이 다르다(`source` `open.assembly.go.kr`). 이 절에 함께 둔 것은 인증키를 쓰는 원천이기 때문이다. 응답은 캐시하지 않는다(12절). 의안정보시스템(likms.assembly.go.kr)은 robots.txt가 막아 요청하지 않고, 응답에 든 그쪽 주소는 링크로만 낸다.

인증키는 `TAXSIFT_INGEST_ASSEMBLY_KEY` → `~/.config/taxsift-ingest/config.json`의 `assembly.key`(Windows `%APPDATA%\taxsift-ingest\config.json`) 순서로 읽는다. 둘 다 없으면 요청 전에 `config_missing`이다. 키 없는(sample) 호출로 대신하지 않는다. 키 없이 부르면 쪽당 5행만 와서 목록이 잘리기 때문이다(assembly-interface.md 2절). 요청에는 `KEY`, `Type=json`, `pIndex`, `pSize`와 서비스별 인자를 넣는다.

| 인자·옵션 | 형식 | 기본값 | 검증 | 원천 매핑 |
|---|---|---|---|---|
| `bill search <QUERY>` | 문자열 | 필수 | 앞뒤 공백을 지운 뒤 1자 이상 200자 이하 | `ALLBILLV2`의 `BILL_NM`. 부분 일치(실측) |
| `bill search --assembly` | 정수 | 없음(필수) | 17 이상 22 이하 | `ERACO=제<N>대`. `ALLBILLV2`의 필수 인자(명세서) |
| `bill search --proposer-kind` | `member`, `government`, `committee-chair` | 없음(모두) | 이 세 값만 | `PPSR_KND` `의원`, `정부`, `위원장`(실측) |
| `bill search --result` | `passed`, `passed-original`, `passed-amended` | 없음(모두) | 이 세 값만 | `RGS_CONF_RSLT` `가결`, `원안가결`, `수정가결`. `가결`은 부분 일치라 원안가결과 수정가결이 함께 온다(실측) |
| `bill search --page` | 정수 | `1` | 1 이상 1,000 이하 | `pIndex` |
| `bill search --limit` | 정수 | `10` | 1 이상 100 이하 | `pSize`. 실측 100(명세서 상한 1,000) |
| `bill get --id` | 의안ID | 필수 | `PRC_`, `ARC_`, `GOV_` 가운데 하나로 시작하고 뒤에 영문 대문자·숫자 30자(모두 34자)이거나, 숫자 1자 이상 10자 이하(15·16대 표본의 형식. 아래 흐름에서 지원 대수 밖이면 `unsupported`) | 아래 흐름 |
| `bill get --include` | `proposal-reason`, `meetings`, `merged-bills` | 없음 | 그 밖의 값은 `invalid_argument`(허용 값 안내). 여러 번 쓸 수 있고 같은 값은 한 번으로 친다 | 아래 표 |

- 지원 대수는 17~22대다(2026-11-29 결정). 15·16대 자료는 같은 행이 반복되고 의안ID가 숫자이며, 15대는 공포 정보가 비어 있었다(assembly-interface.md 5절). 17·20·21·22대는 요청해 보았고 18·19대는 요청하지 않았다. 23대(2028-05-30 시작)가 시작되면 최댓값을 올린다.
- `bill search`는 원천 읽기 1회다. 결과는 원천 순서 그대로 낸다(실측에서 의안번호 내림차순). 각 행의 `ERACO`가 요청한 대수와 다르면 `source_format`(`unexpected_structure`)이다. `BILL_NM`이 부분 일치라 이름에 검색어가 든 다른 법률의 의안도 나올 수 있다.
- `bill get` 흐름:
  1. `BILLRCPV2`(`BILL_ID`)로 그 의안의 대수(`ERACO`)를 찾는다. `ALLBILLV2`는 `ERACO`가 필수이고 의안의 대수와 맞아야 하기 때문이다. 다른 대수를 주면 결과가 없다(실측).
     - `BILL_ID`가 입력과 같은 행이 정확히 1개여야 한다. 아니면 `source_format`(`unexpected_structure`)이다. `ERACO`가 `제<N>대` 형식이 아니어도 같다.
     - 대수가 17~22 밖이면 `unsupported`다.
     - 결과가 없으면(`INFO-200`) `BILLINFODETAIL`(`BILL_ID`)을 한 번 더 부른다. 거기에도 없으면 `not_found`(`target` `bill`)이고, 있으면 `unsupported`다. 본회의 수정안처럼 의안정보 통합 API에 없는 의안이 여기에 해당한다(assembly-interface.md 6절, 2026-11-29 결정).
  2. `ALLBILLV2`(`ERACO`, `BILL_ID`)로 상세를 받는다. `BILL_ID`가 입력과 같은 행이 정확히 1개여야 한다. 0개(결과 없음 포함)이면 의안정보 통합 API에 없는 의안이므로 1단계와 같은 `unsupported`이고, 2개 이상이면 `source_format`(`unexpected_structure`)이다.
  3. `--include`로 고른 것만 더 부른다.

| `--include` | 원천 | 결과 |
|---|---|---|
| `proposal-reason` | `BPMBILLSUMMARY`(`BILL_NO`) | `BILL_ID`가 입력과 같은 행의 `SUMMARY`. 같은 의안번호에 행이 여럿일 수 있어(본회의 수정안) `BILL_ID`로 고른다. 그 행이 없거나 `SUMMARY`가 `null`이거나 줄 정리 뒤 비면 `not_provided` |
| `meetings` | `BILLJUDGECONF`(`BILL_ID`) | 소관위원회 심사 회의 이력. 결과 없음(`INFO-200`)은 빈 목록이다 |
| `merged-bills` | `TVBPMBILL11`(`AGE=<N>`, `BILL_ID_REF`) | 이 의안(위원장 대안)에 반영되어 폐기된 의안 목록. 대안이 아니면 결과 없음이고 빈 목록이다(실측) |

- 포함 목록(`meetings`, `merged-bills`)은 `pSize=100`으로 받고, 원천 `list_total_count`만큼 받을 때까지 쪽을 넘긴다. 5쪽(500행)을 넘거나, 빈 쪽, 쪽마다 다른 `list_total_count`, 요청한 100행보다 많은 행이 오면 일부만 내지 않고 `source_format`(`unexpected_structure`)이다(`law versions`와 같은 방식). 실측한 최대는 반영된 의안 18건이다.
- 원천 읽기 수: `bill get`은 2회(`BILLRCPV2`, `ALLBILLV2`. 없는 의안은 `BILLRCPV2`, `BILLINFODETAIL`)에 `--include` 값마다 1회 이상을 더한다. 셋을 모두 주고 목록이 각각 5쪽이면 13회다.
- 법령에서 의안을 찾는 명령(`law bills`), 반영된 의안에서 대안을 찾는 역방향, 소관위원회 필터는 두지 않는다(2026-11-29 결정). 소관위원회 이름은 22대 안에서 바뀌어 같은 법률의 의안도 이름이 갈린다(assembly-interface.md 4절). 법령에서 의안으로 갈 때는 공포일이 속한 대수와 바로 앞 대수에서 `bill search`를 부르고, 결과의 공포 법률(공포번호, 공포일)을 대조한다(assembly-interface.md 6절).
- 응답 판정:

| 경우 | 결과 |
|---|---|
| 본문이 JSON이 아님 | `source_format`(`not_json`) |
| 최상위 `RESULT.CODE`가 `INFO-200`(결과 없음) | `bill search`는 빈 목록. `bill get`의 `BILLRCPV2`·`BILLINFODETAIL`·`ALLBILLV2`는 위 흐름, 포함 목록은 빈 목록, `proposal-reason`은 `not_provided` |
| `ERROR-290`(인증키 무효), `ERROR-990`(인증서 폐기), `INFO-300`(관리자가 키 사용을 제한) | `source_auth` |
| 그 밖의 `ERROR-*`(`ERROR-337` 일별 호출 한도 초과, `ERROR-300` 필수 값 누락, `ERROR-500` 서버 오류 등) | `source_error`. 원천 코드와 문구를 오류에 넣는다 |
| 최상위 키가 부른 서비스 이름이 아니거나 `head`·`row` 구조가 다르거나, `head`의 결과 코드가 `INFO-000`이 아님 | `source_format`(`unexpected_structure`) |
| 응답에 키 값이 들어 있음 | `source_format`(12절 "캐시 동작"과 같은 검사) |

- 성공과 오류 모두 HTTP 200, `Content-Type: text/html;charset=UTF-8`로 온다(실측). `Content-Type`이 아니라 본문으로 판단한다. HTTP 200이 아니면 12절 재시도 뒤 `source_format`(`http_status`)이다.
- 응답 행의 의안ID(`ALLBILLV2`·`TVBPMBILL11`의 `BILL_ID`)가 `bill get --id` 형식이 아니면 `source_format`(`unexpected_structure`)이다. 의안ID는 다음 요청의 인자와 오류의 제안 명령에 들어가기 때문이다. 같은 행의 의안번호(`BILL_NO`)가 숫자 문자열이 아니어도 같다(output-contract.md 7절, 다음 요청 `BPMBILLSUMMARY`의 인자). `ALLBILLV2` 행의 필수 칸(`BILL_ID`, `BILL_NO`, `BILL_NM`, `ERACO`)이 비었거나, 한 쪽에 `list_total_count`나 요청한 `pSize`보다 많은 행이 와도 같다.
- 인증키 반사는 응답 JSON을 해석한 뒤 모든 문자열·숫자 값과 키 이름에서 본다(그대로, 퍼센트 인코딩, `\uXXXX` 이스케이프). 들어 있으면 오류 문구에도 남기지 않고 `source_format`(`unexpected_structure`)이다.
- `ERROR-337`이면 그날은 더 부를 수 없다(명세서). 오류의 `hint`에 다음 날 다시 실행하라고 적는다. 명세서의 요청제한횟수 200000의 단위는 확인하지 못했다(assembly-interface.md 2절).
- 출력에는 출처 `열린국회정보`를 남긴다(이용약관 제7조). 의안 서비스의 이용허락조건은 공공누리 제1유형(출처표시)이다. 보고서·의안원문 파일은 내려받지 않고 주소만 낸다(output-contract.md 7절).

## 9. 출력과 오류

### stdout과 stderr

| 상황 | stdout | stderr | 종료 코드 |
|---|---|---|---|
| 성공(빈 결과 포함), `json` | JSON 문서 1개 | 비어 있음 | 0 |
| 실패, `json` | 비어 있음 | 오류 JSON 문서 1개 | 0이 아님(#4) |
| 성공, `text` | 사람이 읽는 텍스트 | 비어 있음 | 0 |
| 실패, `text` | 비어 있음 | 사람이 읽는 오류 문장 | 0이 아님(#4) |
| `--help`, `--version` | 도움말, `taxsift-ingest <버전>` | 비어 있음 | 0 |

- JSON은 줄바꿈 없이 한 줄로 쓰고 끝에 줄바꿈 하나를 붙인다. 들여쓰기는 토큰만 늘린다.
- 출력 인코딩은 UTF-8, 줄 끝은 LF다.
- JSON 모드의 stderr에는 오류 JSON만 쓴다. 경고나 진단 로그를 섞지 않는다. 로그 옵션은 MVP에 두지 않는다.
- 응답에 들어 있는 `OC` 값(예: `법령상세링크`)은 출력과 오류에서 가린다(#2 3절). 입력자 내부 식별값(`INPT_OPTR_*`, `*UserId`)은 출력하지 않는다(#1 5·6절).
- 국세·법령·의안 출력에는 출처를 남긴다. 국세는 `국세청 국세법령정보시스템`(#88), 법령·`case`는 `법제처 국가법령정보센터`, `bill`은 `열린국회정보`다. `--format text`는 마지막 줄에 `출처: <값>`을 쓴다. 법령 본문은 고쳐 쓰지 않는다(#2 2절).
- 모든 JSON 출력의 마지막 최상위 키로 `diagnostics`(요청 수, 재시도 수, 캐시 사용, 경과 시간)를 쓴다. 로그가 아니라 출력 계약의 필드다(output-contract.md 2절). `--format text`에는 없다.

### 오류 종류

오류 JSON에는 원인 코드, 설명, 고칠 방법을 넣는다. 다시 실행할 명령을 알 수 있으면 그 명령도 넣는다. 필드 이름과 종료 코드 번호는 #4에서 정한다.

| 원인 코드 | 발생 조건 | 고칠 방법의 예 |
|---|---|---|
| `invalid_argument` | 형식이 틀린 값, 범위 밖 값, 함께 쓸 수 없는 옵션, 필수 값 누락, 모르는 옵션 | 허용 형식이나 범위 |
| `unsupported` | 유형 표에 없는 문서구분 코드의 문서(구현 계획 없음). `bill get`의 의안이 지원 대수(17~22대) 밖이거나 의안정보 통합 API에 없음(본회의 수정안 등) | 그 그룹에서 쓸 수 있는 유형, `bill`은 `bill search`로 찾은 의안 |
| `config_missing` | 법령·`case`·`bill` 명령에 인증키가 없음 | 키를 읽는 순서 |
| `not_found` | 문서·법령·조문·시행본·판례·헌재결정례·의안·행정규칙이 없음 | 검색 명령 |
| `ambiguous` | 문서번호(`case`는 사건번호)가 해당 그룹·유형에서 2건 이상과 일치 | 후보별 `get --id` 명령 |
| `type_mismatch` | 문서는 있지만 다른 그룹의 자료(`--id`는 상세 응답, `--number`는 다른 컬렉션 검색으로 판정) | 맞는 그룹의 명령 |
| `lookup_incomplete` | 문서번호(`case`는 사건번호) 확인 한도에 걸려 유일성이나 부재를 확정하지 못함 | 찾은 후보의 `get --id` 명령, 또는 `search`로 직접 찾기 |
| `source_auth` | 법령 인증 실패(키 또는 IP 미등록, #2 10절). 열린국회정보 인증키 무효·폐기·사용 제한(`ERROR-290`, `ERROR-990`, `INFO-300`) | 키와 서버 IP 등록 확인 |
| `source_error` | 원천이 실패를 알림(`status!=SUCCESS`, 최상위 `result`, 열린국회정보 `ERROR-*` 등) | 잠시 뒤 재시도. 열린국회정보 `ERROR-337`은 다음 날 |
| `source_format` | 원천 응답이 JSON이 아니거나 구조가 다름 | 재시도, 계속되면 이슈 보고 |
| `network` | 연결 실패, 시간 초과, 실행당 요청 한도 초과(12절) | 재시도 |

형식·정적 범위의 `invalid_argument`(옵션 조합, 값의 형식, 고정된 최솟값·최댓값), `config_missing`, 명령·옵션·`--type` 값만 보고 알 수 있는 `unsupported`는 원천에 요청을 보내기 전에 판정한다. 응답을 받아야 알 수 있는 오류는 응답을 받은 뒤에 판정한다. 상세 응답의 문서 유형으로 정해지는 `unsupported`와 `type_mismatch`(7절), 본문 길이를 넘는 `--offset`의 `invalid_argument`(7절)가 여기에 해당한다. 입력이나 설정을 바꾸지 않고 같은 명령을 잠시 뒤 다시 실행해 볼 만한 오류는 `source_error`, `source_format`, `network`뿐이다. #4는 이 구분을 출력에서 알 수 있게 한다.

## 10. `capabilities`

네트워크를 쓰지 않고 다음 내용을 JSON으로 출력한다.

- CLI 버전과 이 출력의 스키마 버전
- 명령마다 지원 상태(`supported`, `planned`)와 구현 이슈 번호
- 옵션마다 이름, 형식, 필수 여부, 기본값, 최솟값·최댓값, 허용 값, 지원 상태
- 자료 유형 값과 원천 코드, 원천 이름
- 오류 원인 코드 목록
- 법령·`case`·`bill` 명령이 읽는 인증키의 환경 변수와 설정 파일 위치. 키 값과 키가 설정되어 있는지 여부는 넣지 않는다
- 캐시 디렉터리를 정하는 환경 변수, 운영체제별 기본 위치, 파일 이름. 실제로 해석한 경로는 넣지 않는다

`--format text`는 받지 않는다. 사람이 읽는 설명은 `--help`가 맡는다. `capabilities`와 `--help`는 같은 명령 정의에서 만들어서 둘이 어긋나지 않게 한다. 출력 필드는 #4의 계약에 함께 넣는다.

## 11. 명령 예시

| 명령 | 결과 |
|---|---|
| `taxsift-ingest ruling search "상속주택" --type inquiry` | 성공. 질의회신 최대 10건, 생산일자 내림차순 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --page 2 --limit 20 --from 2025-01-01` | 성공. 2025-01-01 이후 21~40번째 |
| `taxsift-ingest ruling search "존재하지않는검색어" --type inquiry` | 성공. 빈 목록 |
| `taxsift-ingest ruling get --id 010000000000017476` | 성공 또는 `type_mismatch`(해석례가 아니면) |
| `taxsift-ingest ruling get --number 기준-2026-법규재산-0089` | 성공. 과세기준자문 |
| `taxsift-ingest ruling get --number 서면-2025-법규재산-4289` | 성공. 압축형 `서면2025법규재산4289`도 같다 |
| `taxsift-ingest ruling get --id 999999999999999999` | `not_found` |
| `taxsift-ingest ruling get --id 010000000000017476 --number 서면-2025-법규재산-4289` | `invalid_argument`. 둘 중 하나만 |
| `taxsift-ingest ruling search "상속주택"` | `invalid_argument`. `--type` 누락, 허용 값 안내 |
| `taxsift-ingest ruling search "상속주택" --type tribunal` | `invalid_argument`. `tribunal`은 `precedent`의 값 |
| `taxsift-ingest ruling search "상속주택" --type advance-ruling` | 성공. 사전답변 최대 10건 |
| `taxsift-ingest ruling search "상속주택" --type standard-advice` | 성공. 과세기준자문 최대 10건 |
| `taxsift-ingest precedent search "부당행위계산부인" --type tribunal` | 성공. 심판청구 최대 10건 |
| `taxsift-ingest precedent get --number 조심-2026-서-2119` | 성공. 압축형 `조심2026서2119`도 같다 |
| `taxsift-ingest precedent get --number 서울행정법원-2025-구합-55962` | 성공. 사건번호가 같은 판결이 둘 이상이면 `ambiguous`이고 후보마다 생산일자·생산기관을 낸다 |
| `taxsift-ingest precedent get --number 심사-양도-2025-0010 --related-offset 20 --related-limit 5` | 성공. 관련 문서 1,826건 가운데 21~25번째, `next_offset` 25 |
| `taxsift-ingest ruling get --id 200000000000024072 --related-limit 0` | `invalid_argument`. 1 이상 1,000 이하 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --limit 500` | `invalid_argument`. 최댓값 50 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --from 2025-13-01` | `invalid_argument`. 없는 날짜 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --from 2025-12-31 --to 2025-01-01` | `invalid_argument`. 시작일이 끝일보다 늦음 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --sort relevance` | `invalid_argument`. 허용 값 `produced-desc`, `produced-asc`, `registered-desc`, `registered-asc` |
| `taxsift-ingest ruling search "상속주택" --type inquiry --exclude 증여 --tax 양도소득세` | 성공. 증여를 뺀 양도소득세 질의회신 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --tax 양도소득세 --tax 상속증여세 --sort produced-asc` | 성공. 두 세목의 합집합, 오래된 것부터 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --date-field registered --from 2025-01-01 --to 2025-12-31` | 성공. 등록일자가 2025년인 문서 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --date-field registered` | `invalid_argument`. `--from`이나 `--to`가 없다 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --tax income` | `invalid_argument`. 허용 값 15개 세목 이름 |
| `taxsift-ingest law article --law-id 001561 --article 제18조의2` | 키가 없으면 `config_missing`, 있으면 성공 |
| `taxsift-ingest law versions --law-id 001561` | 성공. 시행본 95건(2026-11-23 실측, 현행 1건, 연혁 94건) |
| `taxsift-ingest law history --law-id 001586 --article 제26조의2` | 성공. 국세기본법 제26조의2의 변경 이력 50건(2026-12-01 원천 실측). 조문변경일 오름차순 |
| `taxsift-ingest law history --law-id 001586 --article 26-2` | `invalid_argument`. `--article` 허용 형식 |
| `taxsift-ingest law delegation --law-id 001565 --article 제20조` | 성공. 소득세법 제20조 → 소득세법 시행령(`003956`) 제38조 → 소득세법 시행규칙(`007507`) 제15조의4(2026-12-05 원천 실측) |
| `taxsift-ingest law delegation --law-id 001565 --article 제160조 --include admin-rules` | 성공. 위임 행정규칙 `간편장부 고시`(조번호 제208조). 원천 읽기는 3단비교 2회와 하위 법령 이름 검색 |
| `taxsift-ingest admrule search "간편장부 고시" --type notice` | 성공. 고시 1건 `100000000000035013`(2026-12-06 원천 실측) |
| `taxsift-ingest admrule get --type directive --id 100000000000037184` | 성공. 원천징수사무처리규정 최신 판(2026-09-21 발령, 제2764호) 본문 |
| `taxsift-ingest admrule get --type directive --id 100000000000035013` | `not_found`(`admin_rule`). 고시의 ID라 훈령 연혁이 비어 온다. 안내에 `--type notice` 명령을 넣는다 |
| `taxsift-ingest admrule search 기준시가` | `invalid_argument`. `--type` 누락, 허용 값 `notice`, `directive` |
| `taxsift-ingest law delegation --law-id 001565` | 성공. 소득세법 조문 325개의 위임 연결. 원천 읽기 3회 |
| `taxsift-ingest law delegation --law-id 003956` | `invalid_argument`(`--law-id`). 소득세법 시행령의 법령ID라 법인세법의 비교가 온다 |
| `taxsift-ingest law delegation --law-id 001444` | 성공. `available` `false`, 조문 목록이 비어 있다(대한민국헌법) |
| `taxsift-ingest law delegation --law-id 001565 --as-of 2024-01-01` | `invalid_argument`. 모르는 옵션. 3단비교는 현행만 준다 |
| `taxsift-ingest law get --law-id 001561 --include supplementary-provisions --include revision-reason` | 성공. 부칙 63건과 제개정이유를 본문과 함께 낸다(2026-11-23 실측). `amendment_text`는 `null` |
| `taxsift-ingest law get --law-id 001561 --include appendix` | `invalid_argument`. 허용 값 `supplementary-provisions`, `amendment-text`, `revision-reason` |
| `taxsift-ingest law versions --law-id 1561` | `invalid_argument`. 추천 명령 `taxsift-ingest law versions --law-id 001561` |
| `taxsift-ingest case get --type court --number 2021두55364` | 성공. 데이터출처 `대법원` 행 `618305`의 판결문(#60) |
| `taxsift-ingest case get --type constitutional --number 2009헌바146` | 성공. 헌재결정례 `17614`(#60) |
| `taxsift-ingest case search 상속세 --type court --scope body --limit 20` | 성공. 본문에 "상속세"가 든 법원 판결 최대 20건(#60) |
| `taxsift-ingest case get --type court --id 608773` | `not_found`. 국세법령정보시스템 출처 행이라 원천이 본문을 주지 않는다(#60) |
| `taxsift-ingest case search 상속세` | `invalid_argument`. `--type` 누락, 허용 값 `court`, `constitutional`(#60) |
| `taxsift-ingest bill search "상속세 및 증여세법" --assembly 21 --result passed` | 성공. 의안 4건(원안가결 3건, 수정가결 1건). 공포번호 19932, 19195, 18591, 17654(#74, 2026-11-29 실측) |
| `taxsift-ingest bill search 법인세법 --assembly 22 --result passed-original` | 성공. 정부안 2건, 그중 2203526의 공포번호 20613(#74) |
| `taxsift-ingest bill get --id ARC_H2X2A0T9Z0A1J1J1P1F1G5F4V4Y0C0 --include proposal-reason` | 성공. 정부안 2117152, 공포번호 19195와 제안이유(#74) |
| `taxsift-ingest bill get --id PRC_H2N1X1L1J2H9P1B8E5L5T2X2B3N2N5 --include merged-bills` | 성공. 기획재정위원장 대안 2113613에 반영된 의안 18건(#74) |
| `taxsift-ingest bill get --id PRC_K2C2I1Y2A2F3F1P6M3H1J0V4Z8Y3U0` | `unsupported`. 본회의 수정안은 의안정보 통합 API에 없다(#74) |
| `taxsift-ingest bill search 법인세법 --assembly 16` | `invalid_argument`. 17 이상 22 이하(#74) |
| `taxsift-ingest bill search 법인세법` | `invalid_argument`. `--assembly` 누락(#74) |
| `taxsift-ingest capabilities` | 성공. 명령·옵션 목록 JSON |
| `taxsift-ingest cache clear` | 성공. `cache_result` JSON(`removed`로 파일이 있었는지 알린다) |
| `taxsift-ingest cache clear --no-cache` | `invalid_argument`. `--no-cache`는 원천을 읽는 명령에만 쓴다 |
| `taxsift-ingest capabilities --no-cache` | `invalid_argument`. 같은 이유 |
| `taxsift-ingest ruling search "상속주택" --type inquiry --no-cache` | 성공. 캐시를 읽지 않고 새로 받은 결과를 캐시에 쓴다. `diagnostics.cache`는 `bypass` |

## 12. 요청 한도·재시도·캐시

원천 요청을 줄이고 일시적인 실패에서 회복하기 위한 규칙이다. 출력의 `diagnostics`(output-contract.md 2절)로 에이전트가 결과를 확인할 수 있다. "원천 읽기"는 국세법령정보시스템 `action.do` 요청 하나, 법령 `lawSearch.do`·`lawService.do` 호출 하나, 또는 열린국회정보 `/portal/openapi/<서비스>` 호출 하나다. 법령 현행 조회(`law get`, `law article`)는 읽기 2회(전문, 현행 시행본 목록)이고, `--as-of`는 시행본 목록 쪽 수에 선택한 시행본 1회를 더한 것이다(8절). 재시도·실행당 한도·요청 간격은 세 원천에 같게 적용하고, 캐시는 국세법령정보시스템 응답에만 쓴다. 법령·`case`·`bill`은 인증키를 쓰는 원천이라 캐시하지 않는다. 저장하지 않으면 키가 디스크에 남을 길이 없다. `case get --number`는 읽기 2회(목록, 본문)다. `bill get`은 2회 이상이다(8절 "의안").

### 재시도

전송 수준에서 같은 요청을 다시 보낸다.

| 항목 | 규칙 |
|---|---|
| 재시도하는 것 | 전송 오류 `timeout`, `connect`(`tls`는 아님), HTTP 응답 429, 500, 502, 503, 504 |
| 재시도하지 않는 것 | 그 밖의 4xx, JSON·구조·파싱 오류, 원천 봉투 실패(`status!=SUCCESS`), 인증 오류 |
| 횟수 | 한 요청에 시도 최대 3회(재시도 최대 2회) |
| 대기 | 1초부터 두 배로 늘리는 지수 백오프(1초, 2초). 대기 시간은 0부터 그 값까지의 무작위 값(full jitter) |
| `Retry-After` | 초 단위(delta-seconds)면 그 값만큼 정확히 기다린다(지터 없음). HTTP 날짜 형식은 무시하고 백오프를 쓴다 |
| 포기 | 기다릴 시간이 30초를 넘거나 남은 실행 시간 예산보다 길면 재시도를 멈추고 마지막 결과를 돌려준다. 실행당 시도 횟수가 남지 않았으면 기다리지 않고 바로 `budget_exceeded`로 끝낸다(보낼 수 없는 재시도를 위해 기다리지 않는다) |

포기했을 때 429·5xx 응답은 이전처럼 `source_format`(`http_status`)으로, 전송 오류는 `network`로 나온다.

### 실행당 한도

한 번의 CLI 실행은 네트워크 시도를 30회(재시도 포함)까지, 경과 시간을 60초까지 쓴다. 경과 시간은 단조 시계로 센다(벽시계가 뒤로 가도 늘지 않는다). 시도하기 전에 매번 검사하고, 간격 파일 잠금을 기다리는 동안과 실제로 보내기 직전에 시간을 한 번 더 검사한다. 다음 허용 시각이 남은 시간 안에 들지 않으면 기다리지 않고 바로 끝낸다(다른 프로세스가 먼 미래의 시각을 적어 두어도 실행 시간이 늘지 않는다). 시도의 전송 제한 시간은 남은 시간을 넘지 않는다. 넘으면 `network`(`reason`=`budget_exceeded`, 종료 코드 8, `retryable` true)로 끝낸다. 재시도 횟수(`diagnostics.retries`)는 한도가 허락해 실제로 보낸 재시도만 센다. 이미 끝난 국세 읽기는 캐시에 남으므로 같은 명령을 다시 실행하면 더 적게 요청한다. 법령 `--as-of`는 최대 21회(목록 20쪽과 선택한 시행본), `law versions`와 `law history`는 최대 20회(`law history`는 이력이 0건이면 2회)가 필요해서 한도 안에 든다.

### 요청 간격

원천 요청은 국세법령정보시스템 3초, law.go.kr(법령·`case`) 2초, open.assembly.go.kr(`bill`) 3초 간격을 둔다. 열린국회정보는 공개된 초당 한도가 없어 조사 때 쓴 3초를 쓴다. 앞 요청이 끝난 시각부터 센다. 그래서 두 요청의 실제 시작 사이도 적어도 그만큼 벌어진다. 캐시 폴더에 원천별 간격 파일(`throttle-taxlaw.nts.go.kr.lock`, `throttle-law.go.kr.lock`, `throttle-open.assembly.go.kr.lock`)을 두고, 시도마다(재시도 포함) 다음 순서를 따른다.

1. 간격 파일을 배타 잠금으로 잡는다. 다른 프로세스가 잡고 있으면 50밀리초씩 다시 시도한다. 실행 시간 예산(단조 시계)이 끝날 때까지만 기다린다.
2. 파일에 적힌 다음 허용 시각을 읽고 그 시각까지 기다린다(잠금을 쥔 채로).
3. 보내기 직전에 "시작 시각 + 이 요청의 제한 시간(최대 20초) + 간격"을 적는다. 전송 중에 프로세스가 죽으면 끝난 시각이 남지 않으므로, 다음 프로세스는 그 요청이 끝날 수 있는 가장 늦은 때부터 센다.
4. 잠금을 쥔 채 보낸다. 응답(또는 오류)이 오면 "끝난 시각 + 간격"을 적고 잠금을 놓는다.

시각을 읽은 뒤 실제 전송까지 프로세스가 멈춰도 다른 프로세스는 그 전송이 끝나기 전에 보내지 못한다. 다음 허용 시각도 끝난 시각부터 세므로 실제 시작 사이가 간격보다 짧아지지 않는다. 같은 캐시 폴더를 쓰는 별도 프로세스끼리도 간격이 지켜진다(Unix, Windows). 간격 파일을 쓸 수 없으면 같은 규칙을 한 프로세스 안에서만 지키고 `diagnostics.cache`에 `unavailable`을 남긴다. 쓸 수 없는 경우는 캐시 위치가 없을 때, 간격 파일이 링크가 하나뿐인 일반 파일이 아닐 때(심볼릭 링크·재분석 지점, FIFO 같은 특수 파일, 하드 링크), 입출력 오류가 날 때다. 간격 파일은 SQLite 캐시와 따로라서 캐시 파일의 크기·잠금과 상관없다.

적힌 다음 허용 시각이 "지금 + 실행 시간 예산(60초) + 간격"보다 뒤이면 버리고 지금부터 다시 센다. 어떤 실행도 자기 마감 뒤로 미루지 않으므로 그런 값은 시계가 뒤로 돌아갔거나 기록이 손상된 경우다. 버리지 않으면 이후 모든 실행이 `budget_exceeded`로 끝난다.

한계: `TAXSIFT_INGEST_CACHE_DIR`을 다르게 주면 간격 파일이 따로 있어 프로세스 사이의 보장이 없다.

### 캐시 위치

캐시는 SQLite 파일 하나(`cache.sqlite3`, WAL 모드라 `-wal`, `-shm` 보조 파일이 생긴다)다. 같은 폴더에 복구 잠금 파일(`cache.lock`)과 원천별 간격 파일이 생긴다.

| 우선순위 | 위치 |
|---|---|
| 1 | 환경 변수 `TAXSIFT_INGEST_CACHE_DIR`(비어 있지 않을 때). 상대 경로는 현재 작업 폴더 기준 절대 경로로 바꾼다 |
| 2 macOS | `~/Library/Caches/taxsift-ingest` |
| 2 Linux | `$XDG_CACHE_HOME/taxsift-ingest`(`XDG_CACHE_HOME`이 비어 있지 않을 때), 아니면 `~/.cache/taxsift-ingest` |
| 2 Windows | `%LOCALAPPDATA%\taxsift-ingest` |

위치를 정할 수 없으면(`HOME`·`LOCALAPPDATA` 없음) 캐시 없이 동작하고 읽기의 `diagnostics.cache`는 `unavailable`이다. `cache clear`는 `path`를 `null`, `removed`를 `false`로 출력한다.

### 캐시 유효 기간(TTL)

| 읽기 | TTL |
|---|---|
| 국세 검색(`--number` 조회의 검색 포함) | 1시간 |
| 국세 상세 | 7일 |
| 국세청 행정규칙 검색, 연혁 | 1시간 |
| 국세청 행정규칙 상세(판 하나) | 7일 |
| 법령(검색, 전문, 조문, 시행본 목록, 3단비교), `case`(검색, 본문), `bill`(검색, 상세, 포함 항목) | 캐시하지 않는다 |

만료된 항목은 쓰지 않는다. 원천이 실패해도 낡은 항목으로 대신하지 않는다. 만료는 캐시 파일을 연 뒤(점검·잠금 대기 뒤)의 시각으로 판정한다.

### 캐시 동작

- 키는 `"<캐시 형식 버전>|<crate 버전>|<원천>|<action>|<정규화한 매개변수>"` 문자열이다. 매개변수는 키를 정렬한 `paramData` JSON이다. 그래서 crate 버전이 바뀌면 이전 항목은 쓰이지 않는다.
- 법령·`case`·`bill` 응답은 저장하지 않는다. 인증키를 쓰는 원천의 응답을 저장하면, 원천이 키를 어떤 형태로든(인코딩, 숫자, 쓰지 않는 칸) 되돌려 보냈을 때 그것이 디스크에 남을 수 있다. 법령·`case`·`bill` 명령은 `--no-cache`를 받지 않는다(`invalid_argument`). 할 일이 없는 옵션을 무시하지 않고 거절한다.
- 법령·`case`·`bill` 오류 출력(`source_result`, `source_message`, `content_type`)에 키가 들어 있으면 비운다. 그대로 든 키, 퍼센트 인코딩(대소문자 모두, `+` 포함), JSON `\uXXXX` 이스케이프로 쓴 키를 찾는다. 퍼센트 인코딩은 최대 4번 풀고, 그래도 더 풀리는 값은 끝까지 확인하지 못한 것이므로 키가 들어 있는 것으로 보고 비운다. 법령·`case`·`bill` 결과 값에 키가 있으면 결과를 돌려주지 않고 `source_format`이다. `bill`의 키는 열린국회정보 `KEY` 값이다.
- `Content-Type`은 `application/json`, `text/json`, `text/plain`, `text/html`과 `charset` 매개변수만, 100자 이하일 때 저장한다. 그 밖의 값은 저장하지 않는다.
- 봉투·JSON 검사를 통과하고 명령이 그 응답을 끝까지 해석해 성공한 뒤에만 저장한다. 실패, 5xx, 일시 오류, 파싱 오류, 구조가 예상과 다른 응답(`unexpected_structure`), `status!=SUCCESS`는 저장하지 않는다. 문서가 없는 상세(`dcmDVO`가 `null`)도 저장하지 않는다. 적중하면 저장된 본문에 같은 검사를 다시 한다.
- `--no-cache`(국세 명령만): 캐시 읽기를 건너뛰고 새로 받은 결과는 쓴다. `diagnostics.cache`는 `bypass`다.
- `retrieved_at`은 출력에 쓴 자료를 원천에서 실제로 받은 가장 이른 시각이다. 받은 시각은 성공한 시도를 보낸 시각(요청 간격·재시도 대기 뒤)이고, 저장 시각과 TTL도 이 시각부터 센다. 적중하면 저장 시각이 나온다(output-contract.md 2절).
- `cache clear`: 우리 캐시 파일(아래 "우리 파일 확인"의 표시가 있거나 0바이트)과 그 `-wal`, `-shm` 파일을 지우고 `cache_result`를 출력한다. 표시가 없는 파일은 다른 프로그램의 파일일 수 있어 아무것도 지우지 않고 `config_missing`(종료 코드 3, "taxsift-ingest 캐시가 아니어서 지우지 않았다")으로 알린다. 캐시 파일이 없으면 같은 이름의 `-wal`, `-shm`도 남의 것일 수 있어 지우지 않고 `removed`는 `false`다. 간격 파일과 복구 잠금 파일은 지우지 않는다(내용은 다음 허용 시각 하나뿐이다). `--no-cache`는 받지 않는다. 캐시 폴더가 없으면 만들지 않고 `removed`는 `false`다. 파일이 있는데 지우지 못하면(권한 등) 설정한 캐시 위치의 문제라서 `config_missing`(`details.sources_checked`에 경로)으로 알린다. 원인 코드를 새로 만들지 않았다.
- 크기 상한 200 MB: 쓴 뒤 실제 파일 크기(데이터베이스 쪽 수 × 쪽 크기 + WAL 파일)가 넘으면 만료된 항목과 저장 시각이 가장 오래된 항목부터 지워 상한의 90 % 이하로 줄인다. 지운 뒤 `incremental_vacuum`과 `wal_checkpoint(TRUNCATE)`로 디스크 공간을 돌려준다. 지워도 크기가 줄지 않으면 더 지우지 않는다. 항목 크기에는 키·본문·`Content-Type`을 모두 센다. 쓰기 전에도 크기를 보고, 이미 상한을 넘었는데 줄이지 못하면(다른 프로세스의 긴 읽기가 WAL 정리를 막는 등) 쓰지 않는다. 쓰기 실패는 치명적이지 않다(아래).
- 우리 파일 확인: 우리 캐시는 `PRAGMA application_id`에 표시(`0x54534943`, "TSIC")를 둔다. 새 파일의 첫 쓰기로 둔다(WAL 모드로 바꾸기 전, 본 파일 머리말). 이미 있는 비어 있지 않은 `cache.sqlite3`은 SQLite로 열지 않고 머리말 72바이트만 읽어 표시를 확인한다. SQLite는 읽기 전용으로 열어도 남의 `-shm`을 다시 쓸 수 있기 때문이다. 표시가 있는 파일만 우리 것으로 보고 아래처럼 점검하고, 옮기거나 지운다. 표시가 없으면(SQLite가 아니거나, 다른 프로그램의 데이터베이스이거나, 머리말까지 손상된 경우) 건드리지 않는다. 이번 실행은 캐시 없이 간다(`unavailable`). 표시를 확인한 뒤의 손상(스키마 쪽 포함)은 점검에서 걸려 복구한다.
- 열기: 우리 파일(데이터베이스 + WAL)이 상한의 110 %를 넘거나 `auto_vacuum=INCREMENTAL`이 아니면 점검하지 않고 지운 뒤 새로 만든다. 버려도 되는 캐시라 `VACUUM`(파일 전체를 다시 씀)이나 큰 파일의 점검에 시간을 쓰지 않는다. 그래서 여는 시간이 상한 크기에 묶인다. 그 밖의 우리 파일은 `PRAGMA quick_check`로 점검한다.
- 복구: 점검에 걸린 우리 파일과 위의 지울 파일은 캐시 폴더의 `cache.lock`을 배타 잠금으로 잡은 뒤, 잠금 안에서 다시 확인하고 손댄다. 손상된 파일은 `cache.sqlite3.corrupt-<unix_ms>`로 옮긴다. 옮길 이름이 이미 있으면 덮어쓰지 않고 `-1`, `-2`…를 붙인다. 지울 파일은 지운 다음 새로 만든다. 다른 프로세스가 먼저 다시 만들었으면 그 새 파일을 그대로 쓴다. 다른 프로세스가 잠금을 잡고 있으면 기다리지 않고 이번 실행은 캐시 없이 간다(`unavailable`). 그것도 실패하면 캐시 없이 실행한다.
- 캐시 폴더 신뢰 검사(Unix, #37): 캐시 폴더 경로를 `/`부터 구성요소 하나씩 따라가며 링크를 직접 풀고, 거치는 모든 것을 본다. 거치는 폴더는 root나 현재 사용자 소유여야 하고, 그룹·다른 사용자가 쓸 수 있으면 sticky 비트가 있어야 한다(/tmp처럼). 거치는 링크는 링크 자체가 root나 현재 사용자 소유여야 한다(sticky 폴더 안의 링크는 소유자가 바꿀 수 있다). 링크 대상도 같은 방식으로 따라가므로 이어진 링크의 중간 폴더도 검사된다. 마지막 구성요소가 링크면 거부한다. 경로를 다 푼 뒤 실제로 도착한 캐시 폴더(`..`나 `/`로 끝나는 경로 포함)는 현재 사용자 소유이고 그룹·다른 사용자가 쓸 수 없어야 한다. macOS에서는 거치는 폴더와 캐시 폴더의 ACL도 본다. 이름을 만들거나 지우거나 권한·소유자를 바꾸는 권한을 주는 허용 항목이 있으면, 누구에게 주는지와 상관없이 거부한다. 홈 폴더의 `group:everyone deny delete`처럼 거부 항목만 있으면 통과한다. 리눅스 POSIX ACL은 mask가 그룹 권한 비트에 나타나므로 mode 검사에 걸린다. 그래서 macOS의 /var → /private/var처럼 다른 사용자가 바꿀 수 없는 링크는 따라가고, 다른 사용자가 바꿀 수 있는 폴더나 링크를 거치는 경로는 거부한다. 없는 구성요소는 하나씩 0700으로 만든다. `mkdir`은 이미 있는 이름(링크 포함)을 따라가지 않으므로, 그 사이 다른 사용자가 이름을 먼저 만들었으면 만든 뒤의 검사에서 거부된다. 기준에 맞지 않으면 캐시를 쓰지 않고(`unavailable`), 간격 파일도 쓰지 않으며(프로세스 안에서만), `cache clear`와 복구는 아무것도 지우지 않는다(`cache clear`는 `config_missing`). Windows에서는 소유자·권한(ACL)을 검사하지 않고 캐시 폴더가 링크인지만 본다.
- 링크와 특수 파일: `cache.sqlite3`, `-wal`, `-shm`, `-journal`(SQLite 롤백 저널, 남아 있으면 SQLite가 열어 읽는다), `cache.lock`, 간격 파일은 링크가 하나뿐인 일반 파일이어야 한다. 심볼릭 링크, FIFO 같은 특수 파일(여는 데서 멈출 수 있다), 하드 링크(쓰기가 다른 이름의 파일에 닿는다)이면 쓰지 않는다. Unix에서는 이 파일들도 현재 사용자 소유이고 그룹·다른 사용자가 쓸 수 없어야 하며, macOS에서는 쓰기를 주는 ACL 허용 항목이 없어야 한다(폴더를 지켜도 파일 권한이 열려 있으면 다른 사용자가 내용을 바꿀 수 있다). 거치는 링크도 macOS에서는 링크 자체의 ACL을 본다. 그때 캐시는 `unavailable`이고 간격은 프로세스 안에서만 지킨다. Unix에서 잠금·간격 파일은 0600으로 만들고, 잠금·간격 파일과 표시 확인용 열기는 `O_NOFOLLOW | O_NONBLOCK`으로 열어, 마지막 이름이 링크면 열지 않고 FIFO에서 기다리지 않는다. Windows에서는 `FILE_FLAG_OPEN_REPARSE_POINT`로 링크(재분석 지점) 자체를 열고, 연 핸들의 속성과 링크 수(`GetFileInformationByHandle`)를 보아 재분석 지점이나 하드 링크면 쓰지 않는다(#39). 이미 있는 캐시 파일과 보조 파일도 속성만 읽는 핸들을 같은 방식으로 열어 본다. 연 핸들로도 일반 파일인지 다시 확인한다. SQLite는 링크를 모두 푼 실제 경로와 `SQLITE_OPEN_NOFOLLOW`로 연다(Unix). 손상된 파일은 이미 있는 이름을 덮어쓰지 않는 이름 바꾸기로 옮긴다(macOS `renamex_np(RENAME_EXCL)`, 리눅스 `renameat2(RENAME_NOREPLACE)`). 이를 지원하지 않는 파일시스템과 그 밖의 플랫폼에서는 하드 링크로 새 이름을 만든 뒤 원래 이름을 지운다. 복구와 `cache clear`는 `-journal`도 지운다. `cache clear`도 그런 파일과 대상을 건드리지 않고 `config_missing`으로 알린다. 캐시 폴더를 새로 만들 때 Unix에서는 권한을 0700으로 둔다.
- 캐시 오류(잠금 대기 5초 초과, 입출력 오류, 상한 초과로 쓰기 거절)는 치명적이지 않다. 명령은 실패하지 않고 `diagnostics.cache`가 `unavailable`이 된다.

### 한계

- 프로세스 사이의 요청 간격 보장은 같은 캐시 폴더를 쓸 때 성립한다(위 "요청 간격").
- 간격 기록(3단계)은 "시작 시각 + 그 요청의 제한 시간 + 간격"이다. 기록 뒤 실제 전송까지 그 요청의 제한 시간보다 오래 멈췄다가 요청을 보내고, 끝난 시각을 적기 전에 비정상 종료한 프로세스가 있으면 다음 프로세스가 기록된 시각에 보내 두 요청 사이가 간격보다 짧아진다. 요청 제한 시간은 최대 20초이고, 남은 실행 시간이 그보다 짧으면 그만큼으로 줄어든다. 그래서 20초는 상한이며, 필요한 정지 시간은 그보다 짧을 수 있다. 이 위험은 받아들인다(#40, 2026-11-21 결정). 이유는 다음과 같다.
  - 기록 방식으로는 막을 수 없다. 기록과 실제 전송은 한 번에 할 수 없고, 기록을 전송 뒤로 옮겨도 "전송 뒤, 기록 전"에 죽는 같은 틈이 생긴다. 쓰는 HTTP 클라이언트(ureq 3.5)의 `Middleware`는 교환 전체를 감싸서 전송 시점을 알려 주지 않는다. 비안정 API(`unversioned::transport`)로 전송 계층을 직접 감쌀 수는 있지만, 그래도 기록과 전송 사이의 틈은 남고 ureq 판이 바뀔 때마다 따라가야 한다.
  - 막는 방법은 있다. 간격 파일 잠금을 잡은 뒤 기록과 상관없이 항상 간격만큼 더 기다리고 보내면 된다. 죽은 프로세스의 잠금은 그 전송 뒤에 풀리므로 두 요청 사이가 간격 이상 벌어진다. 하지만 원천이 쉬고 있을 때도 실행마다 첫 요청이 국세 3초·법령 2초를 더 기다린다. 에이전트는 한 번 조회할 때마다 실행을 새로 띄우므로, 드문 경우의 한 번 짧은 간격을 막으려고 모든 조회를 늦추지 않는다.
  - 이 틈이 열리려면 위처럼 오래 멈춘 직후 그 프로세스가 비정상 종료해야 한다. 정상 응답과 오류 응답 뒤에는 "끝난 시각 + 간격"을 적는다.
  - 결과는 두 요청 사이가 간격보다 한 번 짧아지는 것이다. 요청 수 한도나 재시도 규칙은 바뀌지 않는다.
  - 전송을 별도 감시 프로세스로 넘기는 방식은 프로세스 관리와 플랫폼별 코드가 생긴다. 드문 경우 한 번의 간격 단축에 비해 비용이 크다.
- 간격 파일 쓰기가 실패하면(`diagnostics.cache` `unavailable`) 파일에 기록이 남지 않을 수 있다(쓰기 전에 파일을 비운다). 그때도 요청은 계속 보낸다. 같은 프로세스 안의 간격은 메모리의 다음 허용 시각으로 지키지만, 다른 프로세스는 간격보다 일찍 보낼 수 있다. 쓰기 실패로 요청을 막으면 캐시 폴더의 문제 하나로 모든 원천 명령이 실패하므로 막지 않는다.
- 캐시가 앞서 말한 TTL 동안 원천의 갱신을 가린다. 최신이 필요하면 `--no-cache`를 쓴다.
- 국세 `--number` 조회처럼 읽기가 여러 번인 명령은 일부만 적중할 수 있다(`partial`).
- 신뢰 검사를 통과한 경로는 어느 구성요소도 다른 사용자가 바꿀 수 없으므로, 검사한 뒤 같은 경로로 여는 사이에 다른 사용자가 끼어들 틈이 없다. 같은 사용자의 다른 프로세스는 틈을 이용할 수 있지만, 같은 사용자는 캐시 파일을 직접 고칠 수도 있으므로 위협으로 보지 않는다. SQLite의 `NOFOLLOW`는 열기 전 `lstat`로 확인하므로 같은 사용자 사이에는 틈이 있다. 덮어쓰지 않는 이름 바꾸기를 지원하지 않는 파일시스템에서 하드 링크를 만든 직후 비정상 종료하면, 원본이 하드 링크로 남아 다음 실행부터 캐시를 쓰지 않는다(`.corrupt-*` 파일이나 원본을 손으로 지운다). 하드 링크도 만들 수 없으면 손상 파일을 옮기지 않고, 원본을 그대로 둔 채 그 캐시는 쓰지 않는다(`unavailable`). ACL은 macOS(확장 ACL)와 리눅스(POSIX ACL, mode로 반영)만 다룬다. 그 밖의 Unix ACL(FreeBSD NFSv4 ACL 등)은 검사하지 않는다.
- Windows에서는 링크·재분석 지점·하드 링크만 보고, 캐시 폴더와 그 상위 폴더, 캐시 파일의 소유자·권한(ACL)은 검사하지 않는다. 그래서 Unix의 신뢰 검사가 주는 보장이 Windows에는 없다. 다른 사용자가 캐시 경로의 어느 구성요소라도 바꿀 수 있으면, 검사한 뒤 SQLite가 여는 사이에 그 사용자가 캐시 파일이나 보조 파일을 링크로 바꿔 SQLite가 다른 파일에 쓰게 할 수 있다(SQLite는 Windows에서 링크를 따라간다). 잠금·간격 파일은 연 핸들을 다시 확인하므로 이 틈이 없다. 기본 위치(`%LOCALAPPDATA%`)는 그 사용자만 쓸 수 있다. 캐시 경로와 상위 폴더를 다른 사용자가 바꿀 수 없을 때만 `TAXSIFT_INGEST_CACHE_DIR`로 지정한다.

### 여러 건 조회 (#83)

taxsift-loom이 판결·결정·해석례를 미리 모을 때(loom `docs/plan.md` 안건 A2, 3단계 10건, 5단계 100~200건) 쓰는 방식이다.

원천별 조건:

| 원천 | 자동 조회·재이용 | 출처 표시 | 근거 |
|---|---|---|---|
| 국세법령정보시스템(`ruling`, `precedent`) | 시스템의 첫 화면, 누리집 이용안내, 상세 팝업에서 이용약관과 저작권 정책을 찾지 못했다(그 밖의 화면은 확인하지 않았다). 국세청 저작권정책은 국세청이 저작재산권 전부를 가진 저작물의 자유이용을 허용하고, 공공누리가 없는 자료는 사전 협의를 요구한다. 판결·심판 결정은 「저작권법」 제7조의 보호받지 못하는 저작물이다. 저작권자는 이 원천을 공개된 공공데이터로 보고 출처를 표시해 쓰기로 정했다(2026-12-01). robots.txt는 `/action.do`를 막지 않는다 | 기관명과 누리집 URL. 출력 필드는 #88 | source-interface.md 2절(2026-11-17, 2026-12-02) |
| 국가법령정보(`law`, `case`) | 영리 목적을 포함해 자유롭게 활용할 수 있다. 트래픽 초과로 부하가 생기면 이용이 제한될 수 있다(공개 수치 없음). 판결문·헌재 결정문은 제7조 대상이다 | 법제처 출처 표시가 필수다(`attribution` `"법제처 국가법령정보센터"`) | law-interface.md 2절(2026-11-17, 2026-12-02), law-precedent-interface.md 2절(2026-11-24) |
| 열린국회정보(`bill`) | 의안 서비스는 공공누리 제1유형(출처표시)이다. 일별 호출 한도가 있다(`ERROR-337`. 명세서의 "요청제한횟수 200000"은 단위를 확인하지 못했다) | 이용약관 제7조(`attribution` `"열린국회정보"`) | assembly-interface.md 2절(2026-11-24, 2026-11-29). 2026-12-02에 [Open API 이용약관](https://open.assembly.go.kr/portal/policy/openUserAgreementPage.do) 제7조(출처표시 의무)와 [저작권 정책](https://open.assembly.go.kr/portal/policy/copyRightPage.do)의 공공누리 제1유형 문구를 다시 확인했다 |

명령별 원천 요청 수(재시도 없음, 캐시 적중 없음):

| 명령 | 요청 수 | 간격 |
|---|---|---|
| `ruling get --id`, `precedent get --id` | 1 | 3초 |
| `ruling get --number`, `precedent get --number` | 2(검색 1, 상세 1). 검색이 쪽(50행)을 채우거나 다른 컬렉션까지 보면 검색이 늘어 최대 5(7절) | 3초 |
| `case get --id` | 1 | 2초 |
| `case get --number` | 2(목록 1, 본문 1) | 2초 |
| `bill get --id` | 2에 `--include` 값마다 1 이상(8절 "의안") | 3초 |

간격은 앞 요청이 끝난 시각부터 세므로(위 "요청 간격") 요청 R회는 적어도 (R − 1) × 간격이 걸리고, 여기에 응답 시간이 더해진다. 한 건에 위 최소 요청 수를 쓸 때의 하한이다.

| 방식 | N=10 | N=200 |
|---|---|---|
| `precedent get --number` | 20회, 57초 이상 | 400회, 1,197초(약 20분) 이상 |
| `precedent get --id` | 10회, 27초 이상 | 200회, 597초(약 10분) 이상 |
| `case get --number` | 20회, 38초 이상 | 400회, 798초(약 13분) 이상 |
| `case get --id` | 10회, 18초 이상 | 200회, 398초(약 7분) 이상 |
| `bill get --id`(`--include` 없음) | 20회, 57초 이상 | 400회, 1,197초(약 20분) 이상 |

- 건별 호출은 명령마다 새 실행이라 실행당 한도(30회, 60초)가 한 건에만 걸린다. 위 표의 최소 요청 수로는 한 건이 시도 한도 안에 든다. 시간 한도는 응답 시간과 다른 프로세스의 대기에 따라 넘을 수 있다. `bill get`에 `--include` 셋을 모두 주고 목록이 각각 5쪽이면 13회(간격만 36초)다. 한도를 넘으면 `budget_exceeded`로 끝나고, 같은 명령을 다시 실행한다(국세는 캐시된 읽기를 다시 보내지 않는다).
- 같은 캐시 폴더를 쓰는 프로세스끼리는 간격 파일이 원천별 간격을 지킨다. 간격 파일을 쓸 수 없으면 같은 프로세스 안에서만 지킨다(위 "요청 간격", "한계"). 간격 파일이 쓰이는 동안에는 같은 원천에 여러 프로세스를 동시에 띄워도 요청이 빨라지지 않는다. 원천이 다르면 간격 파일이 달라 따로 센다.
- 국세 상세는 7일, 검색은 1시간 캐시한다. 같은 문서를 다시 받으면 원천에 요청하지 않는다. 법령·`case`·`bill`은 캐시하지 않는다.
- 같은 일을 한 실행 안에서 하는 일괄 명령은 실행당 한도에 걸린다. `precedent get --number` 10건은 간격만 57초이고 응답 20회의 시간이 더해져 60초를 넘을 수 있다(#85의 CLI 실측에서 국세 상세 1회가 0.54초였다). `case get --number`는 16건(32회)부터 시도 한도 30회를 넘는다. 일괄 명령을 두려면 실행당 한도와 부분 실패 처리를 새로 정해야 한다.

권고(#83, 저작권자가 PR에서 확인한다):

- 세 원천 모두 건별 호출로 받는다. loom은 대상 목록을 정하고 `get`을 한 건씩 차례로 부른다. loom D-06의 3단계(10건) 방식을 5단계(100~200건)에도 쓴다. 목록 검색으로 원천 ID를 이미 얻었으면 `--id`를 써서 요청을 줄인다.
- 일괄 조회 명령은 두지 않는다. 건별 호출로도 N=200을 받을 수 있고(간격만 원천마다 7~20분이며 실제로는 응답 시간만큼 더 걸린다), 일괄 명령은 위 한도와 부분 실패 처리를 새로 정해야 하기 때문이다. 그래서 후속 구현 이슈를 만들지 않는다.
- 프로젝트 `AGENTS.md`는 "대량 수집을 하지 않는다"고 정한다. 원천 간격을 지킨 N=200 건별 호출이 이 규칙 안에 드는지는 저작권자가 정한다.

## 13. 후속 이슈에 넘기는 것

- #4: 성공·오류 JSON 필드, 다음 페이지와 본문 이어 읽기 필드, 종료 코드 번호, `capabilities` 출력 필드. 9절의 원인 코드를 그대로 쓴다.
- #7: `--number` 확인 한도와 `lookup_incomplete`(7절).
- #8: `capabilities`, 예정 명령의 `unsupported` 처리, 날짜·옵션 사전 검증.
- #19: `law` 명령 전체와 `--article` 변환.
