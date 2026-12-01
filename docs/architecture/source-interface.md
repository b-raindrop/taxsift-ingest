# 국세법령정보시스템 공개 조회 인터페이스 조사

이슈 #1의 결과다. 후속 이슈(#3 CLI 명세, #4 출력 계약, #5 이후 구현)는 이 문서의 "실측" 항목만 근거로 쓴다.

## 1. 조사 조건

| 항목 | 값 |
|---|---|
| 확인 일자 | 2026-11-17 (KST) |
| 대상 | https://taxlaw.nts.go.kr/ |
| 요청 수 | `action.do` 23회, 화면 HTML·JS·robots.txt GET 9회(리다이렉트 포함) |
| 요청 간격 | `action.do`는 요청마다 3초, GET은 2~3초 |
| User-Agent | `taxsift-ingest-research/0.1 (+https://github.com/b-raindrop/taxsift-ingest)` (브라우저 UA를 흉내 내지 않음) |
| 참고 문서 | korean-taxlaw-mcp `docs/INVESTIGATION.md` (커밋 `a91872f`, 2026-08-19 조사). 이 문서의 표에서 "참고"로 표시한 값은 다시 확인하지 않은 것이다 |
| 추가 참고 프로젝트 | UpstageAI/korean-tax-mcp, taxwoong/nts-tax-mcp, heritage-tax/taxlaw-nts-mcp (모두 MIT). 이 조사에는 쓰지 않았고 구현 단계에서 참고한다. 목록과 고지는 `THIRD_PARTY_NOTICES.md`에 있다 |

로그인, CAPTCHA, 접근 제한은 만나지 않았고 우회하지 않았다.

## 2. 접근 경로와 조건

### 공식 API

- 국세청이 국세법령정보시스템 자료를 Open API로 제공하는지 찾지 못했다. 사이트 첫 화면과 이용안내(`/br/USEBRA001M.do`)에 API 안내가 없다.
- 공공데이터포털에는 법제처가 제공하는 "국세청 법령해석 목록 조회" API가 있다. 이 API는 법제처 해석례(문서구분 41) 목록만 다루고 인증키가 필요하다. 질의회신, 심판례, 판례는 다루지 않는다.
- 그래서 화면이 쓰는 공개 조회 통로(`/action.do`)를 선택한다. 공식 API가 새로 확인되면 이 선택을 다시 검토한다.

### 자동 조회와 재이용 조건

| 항목 | 결과 | 근거 |
|---|---|---|
| robots.txt | `/is/USEISA001M.do`, `/is/USEISA003M.do`만 Disallow. `/action.do`와 자료 화면은 막지 않음 | 실측. 파일이 `User-agent : *`처럼 콜론 앞에 공백이 있는 비표준 형식이다 |
| 이용약관·저작권 정책 | **확인하지 못함.** 첫 화면에는 개인정보처리방침(홈택스 링크)만 있고, 이용안내 페이지 본문에서도 자동 조회·재이용 조항을 찾지 못함 | 실측 |
| 세션·쿠키·로그인 | 필요 없음. 쿠키 없이 `action.do`가 200과 정상 결과를 반환함 | 실측 |
| CSRF 토큰, CAPTCHA | 만나지 않음 | 실측 |
| 요청 빈도 제한 | 23회(3초 간격)에서 차단이나 지연이 없었음. 서버가 정한 한도는 알 수 없음 | 실측 |

## 3. 요청 형식

모든 자료 조회는 한 엔드포인트로 간다(실측: `/js/common/common.js`의 `Req.doAction`이 `/action.do`로 POST한다).

```text
POST https://taxlaw.nts.go.kr/action.do
Content-Type: application/x-www-form-urlencoded; charset=UTF-8
X-Requested-With: XMLHttpRequest

actionId=<액션 ID>&paramData=<JSON 문자열>
```

응답은 HTTP 200과 `application/json`이고 다음 형태다.

```json
{ "status": "SUCCESS", "message": null, "data": { "<액션 ID>": { ... } } }
```

없는 액션 ID를 보내면 HTTP 200에 `{"status":"FAIL","message":"ActionID를 확인하여 주세요.","data":null}`이 온다(실측). HTTP 상태만으로는 실패를 알 수 없으므로 `status`를 반드시 확인한다.

재현 예(질의회신에서 "상속주택" 검색, 2건):

```bash
curl -sS -A 'taxsift-ingest-research/0.1' \
  -H 'X-Requested-With: XMLHttpRequest' \
  --data-urlencode 'actionId=ASIPDI002PR01' \
  --data-urlencode 'paramData={"startCount":1,"viewCount":2,"schDtBase":"DCM_RGT_DTM","bltnStrtDt":"","bltnEndDt":"","collectionName":"question,question_gr","dcmClCdCtl":["001_02"],"icldVcbCtl":["상속주택"],"exclVcbCtl":[],"ntstTlawClCdList":[],"sortField":"DCM_RGT_DTM/DESC"}' \
  https://taxlaw.nts.go.kr/action.do
```

## 4. 자료 유형별 지원 표

문서구분 코드는 공통코드 19378(`ACMCMA001MR01`)에서 실측한 값이다.

| 자료 | 코드 | 컬렉션 | 검색 (`ASIPDI002PR01`) | 상세 (`ASIQTB002PR01`) | 문서번호 예 | 판정 |
|---|---|---|---|---|---|---|
| 사전답변 | 01 | `question,question_gr` | 실측 | 실측 | `사전-2026-법규재산-1381` | 지원 |
| 질의회신 | 02 | `question,question_gr` | 실측 | 실측 | `서면-2025-법규재산-4289` | 지원 (MVP) |
| 과세기준자문 | 03 | `question,question_gr` | 실측 | 실측 | `기준-2025-법규재산-0116` | 지원 |
| 심사청구 | 07 | `precedent,precedent_gr` | 실측 | 실측 | `심사-증여-2026-0022` | 지원 |
| 심판청구(조세심판원) | 08 | `precedent,precedent_gr` | 실측 | 실측 | `조심-2026-서-2119` | 지원 |
| 판례(법원) | 09 | `precedent,precedent_gr` | 실측 | 실측 | `서울행정법원-2025-구합-56591` | 지원. 본문은 6절 참고 |
| 과세적부, 이의신청, 헌재 | 05, 06, 10 | `precedent,precedent_gr` | 건수만 실측(검색 응답의 `categoryMap`) | 미확인 | — | 미확인 |
| 고시서면질의 | 04 | `question,question_gr` | 미확인 | 미확인 | — | 미확인 |
| 세법해석정비 | 31(`002_01`) | `question,question_gr` | 건수만 실측 | 미확인 | — | 미확인 |
| `003_01` | — | `precedent,precedent_gr` | 건수만 실측 | 미확인 | — | 미확인. 어떤 자료인지 모름 |
| 감사원 심사청구, 쟁점별 사례, 납세자보호위원회 | 11, 13, 14 | 별도 액션 | 미확인 (참고: 전용 액션 사용) | 미확인 | — | 범위 밖. 필요하면 별도 이슈 |

실측한 공통코드 19378 전체: `01` 사전답변, `02` 질의회신, `03` 과세기준자문, `04` 고시서면질의, `05` 과세적부, `06` 이의신청, `07` 심사청구, `08` 심판청구, `09` 판례, `10` 헌재, `11` 감사, `12` 부실, `13` 쟁점, `14` 납세자보호위원회심의사례, `20` 주요대법원판결, `21` 주요세법해석사례, `31` 해석정비, `32` 해석유보, `41` 법제처해석례, `ZZ` 해당없음. 참고 문서에는 `12`와 `ZZ`가 없었다.

## 5. 검색 (`ASIPDI002PR01`)

### 요청 파라미터

| 키 | 실측 의미 |
|---|---|
| `startCount` | **1부터 시작하는 페이지 번호.** `viewCount=2`로 1·2페이지를 요청하면 서로 다른 2건씩 온다 |
| `viewCount` | 페이지 크기. 최댓값은 확인하지 못했다(큰 값은 부하 때문에 시험하지 않음) |
| `collectionName` | 해석례는 `question,question_gr`, 결정례·판례는 `precedent,precedent_gr` |
| `dcmClCdCtl` | `["001_<코드>"]` 형식의 문서구분 필터 |
| `icldVcbCtl` | 포함 검색어 배열. 문서번호도 이 필드로 찾는다 |
| `exclVcbCtl` | 제외 검색어 배열. NOT으로 동작한다(실측, 아래) |
| `ntstTlawClCdList` | 세목 코드 필터. 여러 개면 합집합이다(실측, 아래). 코드는 세목 코드표에서 온다 |
| `schDtBase` | 날짜 필터 기준. 화면 라벨은 `DCM_RGT_DTM`이 "생산일자", `FRS_RGT_DTM`이 "등록일자"다. 둘 다 범위가 먹는다(실측, 아래) |
| `bltnStrtDt`, `bltnEndDt` | `YYYYMMDD`. 빈 문자열은 제한 없음. 시작일과 끝일을 같은 날로 주면 그날 문서가 나오므로 **양끝을 포함한다**(실측, `DCM_RGT_DTM` 기준) |
| `sortField` | `DCM_RGT_DTM/DESC`, `DCM_RGT_DTM/ASC`, `FRS_RGT_DTM/DESC`, `FRS_RGT_DTM/ASC`가 정상. `RANK/DESC`는 오류 없이 0건(실측) |

이 CLI가 쓰는 검색 필터와 정렬의 동작은 아래와 같다(2026-11-18 23:36~23:38 KST 실측, 질의회신 "상속주택" 15회 요청, 기준 총건수 6,636건).

- **제외어(`exclVcbCtl`)는 NOT이다.** `["증여"]`는 3,470건이고 첫 20행의 제목·요지에 증여가 없었다(기준은 2행). `["증여","양도"]`는 323건이고 20행 모두 두 낱말이 없었다. 배열 원소가 늘수록 줄어든다.
- **세목 코드(`ntstTlawClCdList`)는 합집합(OR)이다.** `["307"]`은 4,629건이고 20행 모두 `NTST_TLAW_CL_CD=307`이었다. `["307","308"]`은 5,912건으로 한 세목보다 많다.
- **`schDtBase=FRS_RGT_DTM`도 범위가 먹는다.** 2025-01-01~2025-12-31이 89건이고 20행의 `FRS_RGT_DTM`이 모두 2025년이었다. `DCM_RGT_DTM`은 같은 범위에서 63건이고 `DCM_RGT_DTM`이 모두 2025년이었다.
- **정렬 값 4개가 모두 된다.** `DCM_RGT_DTM/ASC`는 가장 오래된 것(19850107…)부터, `FRS_RGT_DTM/DESC`는 등록일시 내림차순, `FRS_RGT_DTM/ASC`는 오름차순(19910701…)으로 왔고 총건수는 그대로(6,636건)였다.
- **쪽 이동.** `startCount=2`는 1쪽과 겹치지 않는 20행을 줬다. `startCount=10000`은 0행이고 `top`의 총건수는 그대로였다.

포함 검색어(`icldVcbCtl`) 안의 `|` 같은 연산은 확인하지 않았다. CLI는 `<QUERY>`를 문자열 하나로 보낸다(cli-spec.md 5절).

### 세목 코드표(`ACMCMA001MR01`)

`{"cmCodeDVOList":[{"cmnClsfCd":"19387"}]}`로 조회한다(`source-samples/codes-tax-19387`). 79개 코드가 오고, 검색 화면(`/pd/USEPDI001M.do`)은 `cdVval`이 3으로 시작하는 코드와 999, 15개만 세목 필터로 보여 준다. 필터 값(`ntstTlawClCdList`)은 이 `cdVval`이고, 이름은 `cdVvalKrnNm`이다. CLI의 `--tax`와 상세의 세목 이름이 이 표를 쓴다.

| `cdVval` | 이름 | `cdVval` | 이름 | `cdVval` | 이름 |
|---|---|---|---|---|---|
| 301 | 국세기본 | 302 | 국세징수 | 303 | 법인세 |
| 305 | 종합소득세 | 306 | 부가가치세 | 307 | 양도소득세 |
| 308 | 상속증여세 | 309 | 조세특례 | 310 | 국제조세 |
| 311 | 종합부동산세 | 312 | 원천세 | 313 | 소비세 |
| 314 | 주세 | 315 | 교육세 | 999 | 기타 |

304는 표에 없다. 상세 응답은 세목 이름을 주지 않아 이 표에서 찾고, 표에 없는 코드는 이름을 `null`로 둔다(output-contract.md 4절). 검색 결과는 원천이 주는 `NTST_TLAW_CL_NM`을 그대로 쓴다.

### 응답

| 경로 | 내용 |
|---|---|
| `top[0].categoryMap.SUB_ID_CATEGORY` | `[{name:"001_02", count:"6636"}, …]`. 같은 검색어에 대한 **컬렉션 안 문서구분별 전체 건수**다. `dcmClCdCtl`로 거른 구분의 총건수는 해당 `name`의 `count`로 얻는다. 건수는 문자열이다 |
| `body[].dcm` | 결과 행. 필드 71개(대문자 스네이크) |
| `body[].dcm.smlrDcmClCtl` | 유사 문서 목록(행 안에 다른 문서 행이 들어 있음) |
| `wnSessionUuid` | 검색 엔진 세션 값. 조회에 쓰지 않는다 |

주요 필드(실측):

| 필드 | 의미 |
|---|---|
| `DOC_ID` | 문서 ID(18자리 숫자 문자열). 상세 조회의 `ntstDcmId` |
| `NTST_DCM_DSCM_CNTN` | 문서번호. **강조 표시 `<!HS>…<!HE>`가 들어갈 수 있다.** 빈 문자열일 수 있다(7절, 문서구분 `31`) |
| `TTL`, `GIST_CNTN` | 제목, 요지. 강조 표시가 들어갈 수 있다 |
| `NTST_DCM_CL_CD`, `LBL1_TTL` | 문서구분 코드, 이름 |
| `NTST_TLAW_CL_CD`, `NTST_TLAW_CL_NM` | 세목 코드, 이름 |
| `DCM_RGT_DTM`, `NTST_DCM_RGT_DT` | 생산일자. `YYYYMMDD000000` 형식이고 두 필드 값이 같았다 |
| `FRS_RGT_DTM` | 등록일시 `YYYYMMDDhhmmss` |
| `DATE` | 일시 값. 의미 미확인(상세의 `frsRgtDtm`과 같았고 `FRS_RGT_DTM`과는 달랐다) |
| `DOCU_NO_STR1` | 문서번호 색인. 하이픈형, 압축형, 날짜를 함께 담는다 |
| `INPT_OPTR_MEM_NO` 등 `INPT_OPTR_*` | 입력자 내부 식별값. **출력과 fixture에 넣지 않는다** |

### 빈 결과와 잘못된 요청

- 결과가 없으면 `status=SUCCESS`, `body=[]`, `SUB_ID_CATEGORY=[]`가 온다.
- 무효 정렬(`RANK/DESC`)도 똑같은 응답을 준다. 응답만으로는 "결과 없음"과 "요청 오류"를 구분할 수 없다. 그래서 구현은 검증한 정렬 값만 보내야 한다.
- 해석례와 결정례 컬렉션을 한 요청에 섞으면 컬렉션마다 `viewCount`만큼 결과가 온다(실측: `viewCount=2`에 4건). 참고 문서는 이 경우 0건이라고 적었으므로 동작이 바뀐 것으로 본다. 구현은 한 요청에 한 컬렉션만 쓴다.

## 6. 상세 (`ASIQTB002PR01`)

요청은 `{"dcmDVO":{"ntstDcmId":"<DOC_ID>"}}`다. 01, 02, 03, 07, 08, 09 모두 이 액션으로 조회했다.

| 경로 | 내용 |
|---|---|
| `dcmDVO.ntstDcmDscmCntn`, `ntstDcmTtl`, `ntstDcmGistCntn` | 문서번호, 제목, 요지 |
| `dcmDVO.ntstDcmCntn` | 회신·결정 요약 문장. 해석례는 회신 본문이고, 판례는 `"판결 내용은 붙임과 같습니다."`처럼 안내 문장만 있다 |
| `dcmDVO.ntstDcmClCd`, `ntstTlawClCd` | 문서구분, 세목 |
| `dcmDVO.ntstDcmDcsClCd` | 결정유형. 해석례는 `ZZ`(해당없음), 심판·심사는 `05` 등, 판례는 `10` 등 |
| `dcmDVO.ntstDcmSrcsOrgnClCd` | 생산기관. 실측: 국세청 `01`, 조세심판원 `04`, 행정법원 `52`. 법원 판례에서 `51`(서울행정법원 문서), `53`(광주고등법원 문서)도 봤다. 공개 경로에서 코드표를 찾지 못해 이 두 코드의 이름은 확정하지 않았다(2026-11-21) |
| `dcmDVO.ntstDcmRgtDt` | 생산일자 `YYYYMMDD` |
| `dcmDVO.frsRgtDtm` | 등록일시 |
| `dcmHwpEditorDVOList[]` | 본문 파일. `dcmFleTy="html"` 항목의 `dcmFleByte`가 본문 HTML이다. `"hwp"` 항목의 `dcmFleByte`는 이번 표본 6건 모두 빈 값이었다 |
| `dcmRltnStttList[]` | 관련 법령(`ntstTextNm`, `bsafRfkNo1`, `bsafRfkNo2`) |
| `trilPsagList[]` | 관련 문서 목록. 대부분 1건(자기 자신)이지만 과세기준자문 `기준-2025-법규재산-0116`은 **1,820건**이었다(2026-11-23 다시 조회했을 때 1,826건) |
| `dcmDVO.inptOptr*`, `*UserId` | 입력자 내부 식별값. 출력과 fixture에 넣지 않는다 |

크기 실측: 응답 15KB~2.27MB. 2.27MB는 위 `trilPsagList` 때문이다. 본문 HTML은 6.6KB~111KB였다. 구현은 응답 크기 상한과 본문 절단 표시가 필요하다.

관련 문서 목록은 상세 응답에만 있다(2026-11-23 실측, #54). 상세 화면(`/qt/USEQTA002P.do`)의 인라인 스크립트는 `ASIQTB002PR01` 응답의 `trilPsagList`를 그대로 왼쪽 영역에 그리고, 이 목록을 "재판경과"라고 부른다. 같은 영역의 참조판례(`dcmRfrnPrtsList`)와 인용판례(`dcmQutPrtsList`)도 같은 응답에서 읽는다. 인라인 스크립트가 부르는 다른 액션은 넷이다. 주석과 인자로 보면 `ASIQTB002PR02`는 첨부 내려받기, `ASIQTB002PR03`은 문서 정보를 검색 엔진(wisenut)에 보내는 호출, `ASIPRB008MR02`는 메모, `ASISTA002MR04`는 관련 법령 이름을 눌렀을 때의 법령 조회다. 화면이 읽는 `/js/biz/dcm.js`의 액션 셋(`ASIPRB002MR06`, `ASIPRB002MR07`, `ASIPRB002MR11`)을 포함해 어느 것도 `trilPsag` 이름을 쓰지 않는다. 확인에 쓴 요청은 상세 화면 HTML 1회와 `/js/biz/dcm.js` 1회다(11:01 KST). 그래서 CLI는 받은 목록을 출력 단계에서만 나눈다(cli-spec.md 7절).

### 재판경과 (#85)

2026-12-01에 판례 9건(대법원 3, 고등법원 3, 지방·행정법원 3)과 심판청구 1건의 상세를 받아 관련 문서 목록을 봤다. 표본 사건과 law.go.kr 대조는 [law-precedent-interface.md](law-precedent-interface.md) 13절에 있다.

- 항목에서 값이 있는 키는 `ntstDcmId`, `ntstDcmDscmCntn`(문서번호), `ntstDcmIntcClCd`(심급), `ntstDcmRgtDt`(생산일자), `ntstFareIntcGrpSn`(모든 항목에서 `0`), `mateStatClCd`였다. 나머지 키는 `null`이다.
- 목록에는 같은 사건의 1심·2심·3심과 그 앞의 불복 절차(조세심판 `조심-2019-중-3395`, 심급 `04`)가 함께 왔다. 표본 목록은 모두 생산일자 오름차순이었다.
- `2021두59908`, `2023두34644` 두 사건에서는 조회한 문서가 모두 같은 목록을 가졌다. `대법원-2021-두-59908`, `수원고등법원-2021-누-10237`, `수원지방법원-2019-구합-72985`, `조심-2019-중-3395`의 목록은 서로 같은 5항목이었고, `대법원-2023-두-34644`와 그 원심·제1심의 목록도 서로 같은 4항목이었다. 하급심 문서의 목록에도 상급심이 들어 있다. 예외는 아래 `2017두68295`의 제1심이다.
- 같은 목록을 가진 문서는 상세 `dcmDVO.ntstFareIntcGrpSn` 값도 같았다(`112253`, `125703`, `7961`). 목록이 이 값으로 묶인다고 보지만 확인하지는 못했다.
- 같은 사건의 문서가 목록에서 빠진 경우가 있었다. `대법원-2017-두-68295`와 원심 `서울고등법원-2017-누-52650`의 목록에는 두 문서만 있다. 제1심 `의정부지방법원-2016-구합-9867`(`000000000000263708`)은 문서번호 검색으로 찾았는데, `ntstFareIntcGrpSn`이 `127616`이고 목록에는 자신과 `조심-2016-중-1743`만 있었다. 목록만으로 재판경과 전체를 얻는다고 볼 수 없다.
- 문서가 없는 항목이 있었다. `조심-2019-중부청-3395`(`000610000000554450`)와 `감심-2019-0431`(`000500000000555327`)은 심급 코드가 `"5 "`, `"4 "`처럼 한 자리 숫자 뒤에 공백이 붙어 왔다. 공통코드 19374에 없는 값이다. 두 ID는 같은 목록의 다른 항목 ID(`000000000000554450`, `000000000000555327`)와 앞 6자리만 다르다. 두 ID로 상세를 요청하면 `dcmDVO`가 `null`(문서 없음)이었다. CLI는 심급 코드의 공백을 지우고 표에 없는 코드라 `{"code": "5", "name": null}`로 낸다(`precedent get --id 000000000000554450 --related-limit 1000`, 20:01 KST).
- 파기환송된 `대법원-2021-두-59908`, `대법원-2023-두-34644`의 목록에 환송 후 판결은 없었다.
- 참조판례(`dcmRfrnPrtsList`)와 인용판례(`dcmQutPrtsList`)는 대법원 3건 모두 빈 배열이었다.

### 없는 문서

존재하지 않는 `ntstDcmId`를 보내면 `status=SUCCESS`이고 `data.ASIQTB002PR01.dcmDVO=null`이다(실측). 구현은 `dcmDVO`가 `null`이면 "문서 없음"으로 판정한다.

### 원본 출처 URL

- 화면의 상세 팝업은 `/qt/USEQTA002P.do`이고 `ntstDcmId`를 파라미터로 받는다.
- `https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=<DOC_ID>`를 GET하면 200이 오고, 페이지 JS가 `Page.getParameter().ntstDcmId`로 상세 액션을 호출한다.
- 다른 공개 프로젝트도 이 URL을 출처로 쓴다(ctahoon55/taxlaw-mcp README, 2026-11-17 확인). 라이선스가 없는 프로젝트라 코드는 보지 않았다.
- 이 URL을 브라우저에서 열어 본문이 보이는지는 **확인하지 못했다.** 결정례·판례에도 같은 팝업을 쓰는지 확인하지 못했다.

## 7. 문서번호 조회

- 문서번호를 `icldVcbCtl`에 넣어 검색한다. 하이픈형 `서면-2025-법규재산-4289`와 압축형 `서면2025법규재산4289` 모두 정확히 1건이 나왔다(실측).
- 응답의 문서번호에는 강조 표시가 끼어 있다(예: `<!HS>서면<!HE>-<!HS>2025<!HE>-…`). 비교 전에 `<!HS>`와 `<!HE>`를 지운다.
- 검색은 낱말 단위라 다른 문서가 함께 걸릴 수 있다. 구현은 표시를 지운 문서번호가 입력과 정확히 같을 때만 일치로 본다. 여러 건이 같으면 첫 건을 고르지 않는다(#3).
- 실측(2026-11-18): `dcmClCdCtl`을 `[]`로 보내면 유형 필터 없이 컬렉션 전체를 검색한다. `question,question_gr`에 `icldVcbCtl=["서면-2025-법규재산-4289"]`, `viewCount=50`이면 `status=SUCCESS`, 1건(`DOC_ID 200000000000024072`, `NTST_DCM_CL_CD 02`), `SUB_ID_CATEGORY=[{name:"001_02",count:"1"}]`가 왔다.
- 실측(2026-11-24 12:52 KST, #64): 유형 필터 없이 `question,question_gr`에서 `icldVcbCtl=["기준-2025-법규재산-0116"]`를 검색하면 2행이 왔다. 첫 행은 `DOC_ID 200000000000000150`, `NTST_DCM_CL_CD 31`(`LBL1_TTL` `세법해석정비`)이고 문서번호가 빈 문자열이었다. 제목과 생산일자는 있었다. 둘째 행이 찾는 문서(`200000000000023051`, `03`)였다. `SUB_ID_CATEGORY`는 `001_03` 1건, `002_01` 1건이었다. 같은 검색에 `dcmClCdCtl=["001_03"]`을 주면 `03` 행만 왔다.
- 그래서 문서번호가 빈 행은 쪽 형식 오류로 보지 않고 대조 후보에서 뺀다. 확인한 행 수와 쪽이 가득 찼는지는 그 행을 넣어 센다. `DOC_ID`·문서구분·제목 등 다른 필수 필드가 없으면 지금처럼 형식 오류다. 유형 검색(5절)은 `dcmClCdCtl`로 유형을 거르므로 문서구분 `31` 행이 오지 않는다.
- 문서번호만으로 바로 조회하는 액션은 찾지 못했다.

## 8. 차단·점검 응답

- 이번 조사에서 차단이나 점검 응답을 만나지 않았다.
- 참고 문서는 점검·차단 시 HTTP 200에 HTML이 온다고 적었다. 구현은 `Content-Type`이 JSON이 아니거나 JSON 파싱에 실패하면 "원천 응답 형식 오류"로 판정한다. 실제 점검 페이지 표본은 없다.

## 9. 참고 문서와 달라진 점

| 항목 | 참고 문서 (2026-08-19) | 이번 실측 (2026-11-17) |
|---|---|---|
| 컬렉션을 섞은 검색 | 0건 | 컬렉션마다 `viewCount`건 |
| `DCM_RGT_DTM`의 뜻 | 등록일 | 화면 라벨은 "생산일자". "등록일자"는 `FRS_RGT_DTM` |
| 문서구분 코드 | 12, ZZ 없음 | `12` 부실, `ZZ` 해당없음 있음 |
| 질의회신 등의 결정유형 | 언급 없음 | `ZZ` |

## 10. 후속 이슈 권고

- #3: MVP는 질의회신(02) 검색과 상세다. 검색 옵션은 실측한 것(검색어, 페이지, 날짜, 정렬 `DCM_RGT_DTM/DESC`)부터 넣고, 제외어·세목·연산자는 다시 확인한 뒤 넣는다. 날짜 기준(생산일자·등록일자)을 사용자가 고를지 정한다.
- #4: 문서 ID는 문자열로 둔다(18자리, 앞자리 `0` 가능. 예: `010000000000017476`). 날짜는 원천 값과 정규화 값을 함께 두고, 생산일자와 등록일시를 구분한다. "결과 없음", "문서 없음(`dcmDVO=null`)", "원천 실패(`status!=SUCCESS`)", "형식 오류"를 서로 다른 상태로 둔다. 판례처럼 `ntstDcmCntn`이 안내 문장뿐인 경우를 표현할 상태가 필요하다.
- #5 이후: 응답 크기 상한, 본문 절단 표시, 요청 간격, timeout을 둔다. `INPT_OPTR_*`, `*UserId` 필드는 모델에 넣지 않는다.

## 11. 표본 응답

`source-samples/`에 요청과 응답을 함께 둔다. 응답은 내부 사용자 식별값을 `MASKED`로 바꾸고 들여쓰기만 다시 했다. 그 밖의 값은 원본 그대로다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `search-inquiry-page1`, `search-inquiry-page2` | 질의회신 "상속주택" 검색 1·2페이지(각 2건) |
| `search-inquiry-empty` | 결과 없음 |
| `search-inquiry-invalid-sort` | 무효 정렬. 결과 없음과 같은 응답 |
| `search-inquiry-docno-hyphen`, `search-inquiry-docno-compact` | 문서번호 검색(하이픈형, 압축형) |
| `search-tribunal` | 심판청구 "부당행위계산부인" 검색 |
| `search-mixed-collections` | 두 컬렉션을 섞은 검색 |
| `detail-advance-ruling` | 사전답변 상세(응답이 가장 작은 표본) |
| `detail-missing-id` | 없는 문서 ID |
| `error-unknown-action` | 없는 액션 ID |

이 표본은 조사 근거다. 테스트 fixture로 쓸 위치와 형식은 #5에서 정한다.

2026-11-18(#9)에 더한 표본이다. 응답의 `wnSessionUuid`(검색 엔진 세션 값)도 `MASKED`로 바꿨다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `search-inquiry-exclude` | 질의회신 "상속주택", `exclVcbCtl=["증여"]`, `viewCount=20`. 응답은 `body`의 첫 2행만 남겼다(`top`은 그대로, 총 3,470건) |
| `search-inquiry-tax` | 같은 검색, `ntstTlawClCdList=["307"]`. `body`의 첫 2행만 남겼다(`top`은 그대로, 총 4,629건) |
| `codes-tax-19387` | 세목 코드표 조회(`ACMCMA001MR01`, `cmnClsfCd=19387`). 검색 화면이 보여 주는 15개(`cdVval`이 3으로 시작하는 코드와 999)만 남기고, 항목마다 `cdVval`, `cdVvalKrnNm`, `cmnClsfCd` 세 필드만 남겼다 |

2026-11-21 13:09 KST(#11)에 더한 표본이다. 요청 4회(검색 2, 상세 2)를 3초 간격으로 보냈다. 입력자 식별값(`INPT_OPTR_*`, `inptOptr*`, `*UserId`)은 검색 행 안의 유사 문서(`smlrDcmClCtl`)까지 모두 `MASKED`로 바꿨고, `wnSessionUuid`도 `MASKED`다. 그 밖의 값은 원본 그대로다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `search-advance-ruling` | 사전답변(`001_01`) "상속주택", `viewCount=2`. 총 817건. 행의 `NTST_DCM_CL_CD`는 `01`, `LBL1_TTL`은 "사전답변" |
| `search-standard-advice` | 과세기준자문(`001_03`) "상속주택", `viewCount=2`. 총 83건 |
| `detail-standard-advice` | 과세기준자문 `기준-2026-법규재산-0089`(`200000000000022898`) 상세. 결정유형 `ZZ`, 생산기관 `01`, HTML 본문 78,842바이트, 관련 법령 2건, 관련 문서 1건 |

같은 때 사전답변 `사전-2026-법규재산-1542`도 상세 조회했다. 구조는 `detail-advance-ruling`과 같았다(결정유형 `ZZ`, 생산기관 `01`, HTML 본문, 관련 문서 1건). 세 해석례 유형의 상세 응답 구조가 같아 유형별로 다르게 읽을 필드는 없다(cli-spec.md 7절).

2026-11-21 13:19~13:23 KST(#12)에 더한 표본이다. 요청 9회(검색 3, 상세 3, 공통코드 2, 상세 화면 스크립트 1)를 3초 간격으로 보냈다. 가림은 위와 같다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `search-review`, `search-court` | 심사청구(`001_07`), 판례(`001_09`) "부당행위계산부인", `viewCount=3`. 총 411건, 1,114건 |
| `detail-review` | 심사청구 `심사-양도-2025-0010`. 결정유형 `05`(기각), 심급 `ZZ`, 생산기관 `01`, 결론은 안내 문장 "결정내용은 붙임과 같습니다.", HTML 본문 313,156바이트. 관련 문서는 원본 1,826건(응답 2.5MB)이라 앞 25건만 남겼다 |
| `detail-tribunal` | 심판청구 `조심-2026-서-2119`. 결정유형 `05`, 생산기관 `04`, 결론은 주문 "심판청구를 기각한다." |
| `detail-court` | 판례 `서울행정법원-2025-구합-55962`. 판결유형 `10`(국승), 심급 `05`(1심), 생산기관 `51`, 결론은 안내 문장 "판결 내용은 붙임과 같습니다." |
| `codes-19375`, `codes-19374` | 결정구분, 심급구분 공통코드표(`ACMCMA001MR01`). 상세 화면 스크립트(`/js/biz/dcm.js`, 상세 페이지 인라인)가 `ntstDcmDcsClCd`에 19375, `ntstDcmIntcClCd`에 19374를 쓴다. 항목마다 `cdVval`, `cdVvalKrnNm`, `cmnClsfCd`만 남겼다 |

세 상세 모두 첨부 목록(`fleDVOList`)은 `null`이었고 본문은 HTML 항목(`dcmFleTy=html`)으로 왔다. `hwp` 항목의 `dcmFleByte`는 비어 있었다. 생산기관 코드표는 상세 화면이 문서구분 코드에 따라 별도로 불러와 공개 공통코드 조회로는 확인하지 못했다.

문서번호 조회(`precedent get --number`)는 세 유형 모두 실측으로 확인했다. 심판청구 `조심2026서2119`(압축형, 16:45 KST)와 심사청구 `심사양도20250010`·`심사-양도-2025-0010`, 판례 `서울행정법원-2025-구합-55962`·`서울행정법원2025구합55962`(16:49 KST)가 모두 각각 한 문서로 정해져 상세까지 조회됐다. 결정례 컬렉션에서 유형 필터 없이 검색하고, 표시를 지운 번호를 공백·`-` 없이 비교하는 7절 규칙이 그대로 맞았다.

2026-12-01 20:00~20:06 KST(#85)에 더한 표본이다. 요청 13회(상세 12, 검색 1)를 3초 이상 간격으로 보냈다. 입력자 식별값과 `wnSessionUuid`는 위와 같이 `MASKED`로 바꿨다. HTML 본문(`dcmFleTy=html`의 `dcmFleByte`)은 앞 1,000자만 남기고 `…`를 붙였다. 6절 "재판경과"의 근거다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `detail-appeal-2021du59908`, `detail-appeal-2017du68295`, `detail-appeal-2023du34644` | 대법원 판결 상세. 재판경과 5·2·4항목 |
| `detail-appeal-2021nu10237`, `detail-appeal-2017nu52650`, `detail-appeal-2022nu35628` | 원심(고등법원) 상세. 대법원과 같은 목록 |
| `detail-appeal-2019guhap72985`, `detail-appeal-2020guhap81465` | 제1심 상세. 대법원과 같은 목록 |
| `search-appeal-2016guhap9867`, `detail-appeal-2016guhap9867` | 목록에서 빠진 제1심의 문서번호 검색과 상세. `ntstFareIntcGrpSn` `127616` |
| `detail-appeal-tribunal-2019jung3395` | 심판청구 `조심-2019-중-3395` 상세. 판례와 같은 목록 |
| `detail-appeal-missing-entry`, `detail-appeal-missing-entry-2` | 문서 없는 항목 `000610000000554450`, `000500000000555327`의 상세. `dcmDVO`가 `null` |
