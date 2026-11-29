# 열린국회정보 의안 Open API 조사

이 문서는 이슈 #56의 조사 결과에 #61의 재조사 결과를 더한 것이다. #56은 열린국회정보(open.assembly.go.kr)와 의안정보시스템(likms.assembly.go.kr)이 법률안 제안이유, 심사 경과, 위원회 심사보고서를 공개 조회로 주는지, 국가법령정보의 법령과 의안을 이을 수 있는지 인증키 없이 확인했다. #61은 사용자가 발급받은 열린국회정보 인증키와 공식 명세서로 #56에서 막힌 항목을 다시 확인했고, 그 결과로 원천 추가 여부를 정했다(8절). 2026-11-29에는 명세 작업 전에 필요한 항목(22대 자료, 대수 정하기, 수정안 ID, 지원 대수, 대안 역방향, `PPSL_DT`)을 더 확인했다.

근거 표기는 `law-interface.md`와 같다. "실측"은 직접 요청해 본 결과다. 어느 조사의 실측인지 나눌 때는 "#56 실측", "#61 실측"으로 적는다. "명세서"는 열린국회정보가 서비스마다 내려받게 하는 Open API 명세서(엑셀)의 내용이고, "가이드"는 열린국회정보 안내 화면의 내용이다. "막힘"은 robots.txt 때문에 요청하지 못해 확인하지 못한 항목이다.

## 1. 조사 조건

| 항목 | #56 | #61 |
|---|---|---|
| 확인 일자(KST) | 2026-11-23 11:01~11:06 | 2026-11-24 14:45~14:50. 2026-11-29 19:25~19:28과 19:40~19:43에 더 보냈다 |
| 대상 | `https://open.assembly.go.kr`, `https://likms.assembly.go.kr`(robots.txt만), `https://www.law.go.kr/DRF/`(법령 쪽 연결 확인) | `https://open.assembly.go.kr`, `https://www.law.go.kr/DRF/`(법령 쪽 연결 확인), `https://record.assembly.go.kr`(robots.txt만) |
| 요청 수 | open.assembly.go.kr 35회, likms.assembly.go.kr 1회, www.law.go.kr 3회. 열린국회정보 35회 가운데 안내 화면과 robots.txt, 정적 파일이 13회, Open API 호출이 22회다. 안내 화면 13회에는 주소를 추정해 보낸 요청 2회(없는 쪽 `openApiActivityPage.do`는 오류 화면, `sitemap.xml`은 HTTP 400)가 들어 있다 | 2026-11-24: open.assembly.go.kr 42회(Open API 22회, 명세서 내려받기 16회, 공지를 읽으려고 보낸 첫 화면·공지 화면·스크립트·공지 본문 4회), www.law.go.kr 1회, record.assembly.go.kr 1회. 이 밖에 조사 스크립트가 시간 초과로 끊기면서 명세서 내려받기 1회(14:46:29 무렵)가 서버에 닿았는지 확인하지 못했다. 2026-11-29 19:25~19:28: 11-24에 받은 응답 파일 일부를 잃어 공지 본문, 명세서 1건, record.assembly.go.kr robots.txt를 다시 받았다(3회). 키 없이 필수 인자를 준 Open API 호출 2회도 보냈다. 2026-11-29 19:40~19:43: open.assembly.go.kr 27회(Open API 26회, 명세서 1회), www.law.go.kr 1회 |
| 요청 간격 | 같은 호스트 요청 사이 3초 이상. www.law.go.kr는 다른 조사와 호스트를 같이 쓰므로 요청 사이 12초 이상(11:04:36, 11:05:09, 11:05:22) | 같은 호스트 요청 사이 3초 이상. www.law.go.kr는 11-24 14:48:45와 11-29 19:40:41에 1회씩 |
| User-Agent | `taxsift-ingest-research/0.1 (+https://github.com/b-raindrop/taxsift-ingest)` | 같다 |
| 인증키 | 열린국회정보는 키 없이 호출했다(KEY 생략 또는 `KEY=sample`). 국가법령정보 `OC`는 `~/.config/taxsift-ingest/config.json`에서 읽었고 표본에서는 `***`로 가렸다 | 열린국회정보 키는 사용자가 발급받아 같은 설정 파일의 `assembly.key`에 넣은 값을 읽었다. 키 없이 보낸 11-29 19:28의 Open API 2회를 빼면 Open API 호출은 모두 키를 보냈다. 표본에서 `KEY`와 `OC` 값을 `***`로 가렸다 |
| 표본 법령 | 상속세 및 증여세법 법률 제19195호(2022-12-31 공포, 2023-01-01 시행, MST 247439), 종합부동산세법 법률 제18977호(2022-09-15 공포), 법인세법 법률 제17476호(2020-08-18 공포) | #56의 3건에 상속세 및 증여세법 법률 제18591호(2021-12-21 공포)와 법인세법 법률 제20613호(2024-12-31 공포)를 더했다 |

하지 않은 것: 로그인, robots.txt가 막은 경로 요청(likms 전체. 보고서와 의안원문 파일 포함), 회의록 PDF 내려받기, 대량 수집. 호출 제한을 일부러 넘기거나 시험하는 요청은 보내지 않았다. #61에서는 쪽당 건수를 50건 이하로 보냈고, 서비스 목록(`OPENSRVAPI`)만 전체 281건을 300건 한 쪽으로 받았다. #74 명세 작업의 추가 실측(2026-11-29 21:07~21:08, Open API 7회)은 11절에 있다.

## 2. 이용 조건

### 열린국회정보 Open API

| 항목 | 내용 | 근거 |
|---|---|---|
| 인증키 발급 | 국회 홈페이지 통합회원으로 가입하고 Open API 인증키를 신청한다. 정상 상태의 키는 최대 10개까지 발급받을 수 있다. 키는 양도·증여·담보로 쓸 수 없다 | 가이드(Open API 사용방법, Open API 특징, 이용약관 제3조·제5조) |
| 키 없는 호출 | 가이드는 키를 생략하면 `sample`로 처리되어 10건만 출력된다고 안내한다. 명세서는 sample key의 `pIndex`가 1, `pSize`가 5로 고정이라고 적었다. #56 실측에서는 한 쪽에 5행이 왔고, `pIndex=2`로 다음 5행도 받았다(명세서의 "1 고정"과 다르다). #61 실측에서 `BPMBILLSUMMARY`와 `ALLBILLV2`는 필수 인자(`BILL_NO`, `ERACO`)를 주면 키 없이도 정상 응답이 왔다. `KEY=sample`을 적어 보내면 `ERROR-290`이 온다(#56) | 가이드, 명세서, 실측 |
| 키로 호출 | 명세서의 `pSize` 기본값은 100이고 한 번에 1,000건을 넘을 수 없다(`ERROR-336`). #61 실측에서 `pSize`를 20, 30, 50으로 주면 쪽 크기가 그만큼 늘었다(심사 회의 7행, 대안 반영 의안 18행을 한 쪽에 받았다) | 명세서, 실측 |
| 호출 한도 | 명세서 17건 모두 "요청제한횟수 200000"이다. 단위는 적혀 있지 않다. 오류 코드표에 `ERROR-337`("일별 트래픽 제한을 넘은 호출")이 있다. 마이페이지 메뉴에 "인증키 이용내역"이 있으나 열어 보지 않았다. Open API를 #56에서 22회, #61에서 50회 보내는 동안 제한을 받지 않았다 | 명세서, 가이드, 실측 |
| 상업적 이용 | 이용약관 제4조는 이용자가 서비스로 영업하면 그 결과에 국회가 책임지지 않는다고만 적었다. 상업 이용을 금지하거나 허용하는 문장은 찾지 못했다. 이 프로젝트 라이선스는 비상업(PolyForm Noncommercial)이다 | 가이드(약관 제4조) |
| 출처 표시 | 이용자는 열린국회정보에서 제공된 정보임을 표시해야 한다. 예: `출처 : 열린국회정보, 서비스 메뉴명, 2019.00.00.` | 가이드(약관 제7조) |
| 금지 사항 | 이용자 사칭, 악성코드 전파, Open API 연결 방식의 위·변조, 권한 없는 접근 시도 등. 위반하면 서비스가 중단되거나 해지될 수 있다 | 가이드(약관 제5조, 제6조 제2항, 제8조 제3항) |
| 서비스 보장 | 국회는 자료의 오류·누락, 장애, 계속 제공을 보장하지 않는다 | 가이드(약관 제9조) |
| 저작권 | 국회가 업무상 작성해 공표한 저작물은 공공누리 제1유형(출처표시)으로 개방하며 별도 허락 없이 쓸 수 있다. 제2~4유형이 붙었거나 공공누리가 붙지 않은 자료는 사전 협의가 필요하다. 서비스마다 메타정보의 이용허락조건에서 유형을 확인하라고 안내한다 | 가이드(저작권 정책) |
| 서비스별 이용허락조건 | 서비스 목록 `OPENSRVAPI`의 `CCL_NM`에 있다. 이 문서가 다룬 의안 관련 서비스 24개와 `OPENSRVAPI` 자신은 모두 "출처표시"(공공누리 제1유형)다. 같은 목록의 다른 서비스에는 "출처표시 + 상업적 이용금지"(국회입법조사처 연구보고서(외국입법·정책 분석))도 있어, 이 칸이 서비스별 조건을 나눠 적는다고 본다. 그 행은 표본에서 뺐다 | #61 실측(`catalog-bill-services`) |
| 2025-11-12 공지 | "법률안 심사 및 처리(의안검색) API 서비스 변경 안내". 대상은 법률안 심사 및 처리(의안검색)(`TVBPMBILL11`)이고, 요청 인자 `AGE`를 필수로 바꿨다. 사유는 시스템 부하 감소다. 다른 서비스의 변경은 적혀 있지 않다. `AGE` 없이 부르면 `ERROR-300`이 왔다 | #61 실측(`notice-3817`, `error-bill-search-no-age`) |
| robots.txt | `open.assembly.go.kr/robots.txt`는 `User-agent: *`에 `Disallow: /admin/`만 둔다. `/portal/openapi/`와 `/portal/policy/`는 막히지 않았다 | #56 실측(`robots-open`) |

### 의안정보시스템

| 항목 | 내용 | 근거 |
|---|---|---|
| robots.txt | `likms.assembly.go.kr/robots.txt`는 `User-agent: *`에 `Disallow: /`를 둔다. `Yeti`(네이버 검색 로봇) 항목만 `/bill/`을 허용한다. 우리 User-Agent는 `*`에 해당하므로 `/bill/` 화면을 요청하지 않았다 | #56 실측(`robots-likms`) |
| 이용 조건 | robots.txt 때문에 이용약관·저작권 화면을 요청하지 않았다 | 막힘 |
| 첨부 파일 | Open API가 주는 보고서·의안원문 파일 주소는 모두 `https://likms.assembly.go.kr/filegate/servlet/FileGate?bookId=...&type=...`이다(7절). robots.txt 때문에 파일을 요청하지 않았다 | #61 실측, 막힘 |

Open API 응답의 상세 링크도 likms를 가리킨다. `nzmimeepazxkubdpn`의 `DETAIL_LINK`·`MEMBER_LIST`는 `http://`, `ALLBILLV2`·`TVBPMBILL11`·`BILLRCPV2`의 `LINK_URL`은 `https://`로 왔다(실측). 이 링크는 사람에게 보여 줄 수는 있지만 이 프로젝트가 따라가서 읽을 수는 없다.

### 회의록시스템

| 항목 | 내용 | 근거 |
|---|---|---|
| robots.txt | `record.assembly.go.kr/robots.txt`는 HTTP 404다(11-24, 11-29) | #61 실측(`robots-record`) |
| 회의록 파일 | `VCONFBILLCONFLIST`의 `DOWN_URL`이 이 호스트의 PDF 내려받기 주소다. 파일과 이용 조건 화면은 요청하지 않았다 | #61 실측 |

## 3. 제공 항목 표

#61에서 `OPENSRVAPI`(OPEN API 전체 현황)로 서비스 281개의 목록과 명세서 주소(`DDC_URL`)를 받았다. 의안 관련 명세서 16건과 대수별 임기정보 명세서 1건, 모두 17건을 내려받아 요청 주소에서 서비스 이름을 확인했다(`openapi-specs.txt`). #56의 "명세서를 내려받지 못했다"는 이 방법으로 풀렸다.

| 항목 | 서비스 이름 | 필수 인자(명세서) | 키 없이 | 상태 |
|---|---|---|---|---|
| 의안정보 통합 | `ALLBILLV2` | `ERACO`(예: `제21대`) | 됨 | #61 실측. 정부안, 위원장 대안, 처리 경과, 공포 법률(`PROM_*`), 보고서 파일 주소를 한 행에 준다. `BILL_NM`과 `PPSL_DT`는 부분 일치로 걸렀다. `ERACO`가 의안의 대수와 다르면 결과가 없다. 15·16·17·20·21·22대 자료가 왔다 |
| 의안정보 통합(이전 판) | `ALLBILL` | `BILL_NO` | 요청 안 함 | 명세서만. 출력 항목은 `ALLBILLV2`의 33개에서 `PASSGUBN`, `PROC_STAGE_CD`, 보고서 파일 주소 4개를 뺀 27개다 |
| 법률안 제안이유 및 주요내용 | `BPMBILLSUMMARY` | `BILL_NO` | 됨 | #61 실측. `SUMMARY`가 본문 텍스트다(7절) |
| 법률안 심사 및 처리(의안검색) | `TVBPMBILL11` | `AGE`(2025-11-12 공지로 필수가 됨) | 요청 안 함 | #61 실측. `BILL_ID_REF`(참조의안코드)에 대안의 의안ID를 주면 그 대안에 반영된 의안이 나온다(6절). 명세서에는 `PROPOSER_KIND`(예: `정부`) 인자도 있으나 보내지 않았다 |
| 국회의원 발의법률안 | `nzmimeepazxkubdpn` | `AGE` | 됨 | #56 실측. 명세서 설명대로 의원 발의안만 있다 |
| 의안 상세 | `BILLINFODETAIL` | `BILL_ID` | 됨 | #56, #61 실측. 본회의 수정안 ID와 16대의 숫자 `BILL_ID`로도 정상 응답이 왔다 |
| 의안 위원회심사 회의정보 | `BILLJUDGECONF` | `BILL_ID` | 됨 | #56, #61 실측. 키 없이 5행, 키로 7행 전부를 받았다. 회의 이력만 있고 보고서 본문은 없다 |
| 법률안 심사 및 처리(위원회안, 대안) | `nxtkyptyaolzcbfwl` | 없음 | 요청 안 함 | #61 실측. 상속세 및 증여세법으로 결과 없음. 명세서 설명은 "위원회에서 의결하고, 제출하기 전의" 안이다. 처리가 끝난 대안은 `ALLBILLV2`와 `TVBPMBILL11`에서 찾았다 |
| 의안 접수목록 | `BILLRCPV2` | `BILL_ID` | 요청 안 함 | #61 실측. 의안원문과 비용추계서의 HWP·PDF 주소를 준다. `BILL_ID`만 주면 `ERACO`도 온다 |
| 의안별 회의록 목록 | `VCONFBILLCONFLIST` | `BILL_ID` | 요청 안 함 | #61 실측. 회의록 PDF 주소를 준다 |
| OPEN API 전체 현황 | `OPENSRVAPI` | 명세서 안 받음. 기본 인자만 보냈다 | 요청 안 함 | #61 실측. 서비스 이름, 설명, 분류, 이용허락조건(`CCL_NM`), 명세서 주소(`DDC_URL`) |
| 역대 국회 선거일, 의원정수, 임기정보 | `nokivirranikoinnk` | 없음(`ERACO` 선택) | 요청 안 함 | #61 실측. 대수별 임기 시작·종료일. 값 형식이 섞여 있고 틀린 행이 있다(6절) |

명세서만 내려받고 요청하지 않은 서비스: 법률안 심사 및 처리(처리의안) `nzpltgfqabtcpsmai`, 본회의 처리안건_법률안 `nwbpacrgavhjryiph`, 의안 심사정보(예ㆍ결산 제외) `BILLJUDGE`, 소위 심사정보(법률안) `TVBPMCONFINFO`, 의안 접수목록(이전 판) `BILLRCP`, 의안 제안자정보 `BILLINFOPPSR`. 인자와 출력 항목은 `openapi-specs.txt`에 있다.

#56 문서와 명세서를 대조한 결과:

- `ALLBILLV2`: #56에서 "(추정)"으로 적은 이름이 명세서의 요청 주소와 같다. #56의 `error-key-missing`(키 없이 `BILL_NO`만 보냄, `ERROR-300`)은 필수 인자 `ERACO`가 빠져서 난 오류로 본다. 키 없이 `ERACO`를 주면 정상 응답이 왔다(`allbill-jongbu-nokey`). 표본 파일 이름은 그대로 두고 설명만 고쳤다.
- `BPMBILLSUMMARY`: 명세서의 필수 인자는 `BILL_NO`다. #56은 `BILL_ID`만 보냈다. 키를 넣어도 `BILL_ID`만 주면 `ERROR-300`이 왔고(`error-summary-bill-id`), 키 없이 `BILL_NO`를 주면 정상 응답이 왔다(`summary-jongbu-nokey`). `KEY=sample`을 적어 보낸 #56 요청의 `ERROR-290`은 그대로다.
- `nzmimeepazxkubdpn`: 명세서상 `AGE`가 필수다. #56 요청은 모두 `AGE`를 보냈다. #56이 실측한 인자 이름(`AGE`, `BILL_NAME`, `COMMITTEE`, `PROC_RESULT`, `PROPOSER`)은 명세서와 같고, 명세서에는 `BILL_ID`, `BILL_NO`, `COMMITTEE_ID`가 더 있다.
- `BILLINFODETAIL`, `BILLJUDGECONF`: 필수 인자 `BILL_ID`가 #56 실측과 같다.
- 기본 인자: 명세서는 인증키 인자를 `Key`로 적었다. 실측은 `KEY`로 보냈고, `pSize`가 5를 넘어 적용되었으므로 키가 받아들여졌다고 본다.
- 기본 주소: 명세서의 요청 주소는 `https://open.assembly.go.kr/portal/openapi/<서비스 이름>`이다. #56 실측과 같다.

## 4. 요청 형식

```text
GET https://open.assembly.go.kr/portal/openapi/<서비스 이름>?KEY=<키>&Type=json&pIndex=1&pSize=100&<서비스별 인자>
```

- 기본 인자는 `KEY`(인증키, 생략하면 sample), `Type`(`xml` 또는 `json`, 기본값 xml), `pIndex`(쪽 번호), `pSize`(쪽당 건수)다(명세서). 이번에는 `Type=json`만 보냈다. XML 응답은 요청하지 않았다.
- 가이드 화면에 적힌 기본 주소는 표시가 깨져 읽을 수 없었다(`https://www.열린국회정보s.go.kr/openapi/`로 나온다). 명세서의 요청 주소가 실측과 같다.
- 대수 인자의 형식이 서비스마다 다르다. `ALLBILLV2`의 `ERACO`는 `제21대`, `TVBPMBILL11`과 `nzmimeepazxkubdpn`의 `AGE`는 `21`이다(명세서 예시, 실측).
- 서비스별 인자(실측): `nzmimeepazxkubdpn`은 `AGE`, `BILL_NAME`, `COMMITTEE`, `PROC_RESULT`, `PROPOSER`를 받았다. `BILLINFODETAIL`, `BILLJUDGECONF`, `BILLRCPV2`, `VCONFBILLCONFLIST`는 `BILL_ID`를 받았다. `BPMBILLSUMMARY`는 `BILL_NO`를 받았다. `ALLBILLV2`는 `ERACO`와 함께 `BILL_ID`, `BILL_NO`, `BILL_NM`, `PPSR_KND`, `PPSL_DT`, `JRCMIT_NM`, `RGS_CONF_RSLT`를 받았다. `TVBPMBILL11`은 `AGE`와 함께 `BILL_ID`, `BILL_NO`, `BILL_ID_REF`, `PROC_DT`, `PROC_RESULT_CD`를 받았다.
- 문자열 인자의 일치 방식이 서비스마다 다르다. `nzmimeepazxkubdpn`의 `BILL_NAME`은 #56 요청에서 정확히 같은 이름만 걸렀다. `ALLBILLV2`의 `BILL_NM=상속세 및 증여세법`은 `상속세 및 증여세법 일부개정법률안(대안)`도 걸렀다(부분 일치).
- `ALLBILLV2`의 `PPSL_DT`는 부분 일치다. `ERACO=제21대`, `BILL_NM=종합부동산세법`과 함께 `PPSL_DT=2022-07-05`를 주면 그날 제안된 1건, `PPSL_DT=2022-07`을 주면 그달 제안된 2건이 왔다(`allbill-proposal-date-exact`, `allbill-proposal-date-month`). 앞부분 일치인지 포함 일치인지는 나누지 않았다. 11-24에 `BILL_NM=상속세 및 증여세법`과 `PPSL_DT=2022-12`로 결과가 없었던 것(표본 없음)은 조건에 맞는 행이 없었기 때문으로 본다. 정부안 2117152의 제안일은 2022-09-01이고, 수정안 행은 `ALLBILLV2`에 없다(6절).
- 위원회 이름이 바뀌면 `JRCMIT_NM`이 의안마다 다른 이름으로 온다. 22대 법인세법 의안 가운데 본회의 원안가결 2건은 `기획재정위원회`로 왔다(`allbill-22-corp-passed`). 수정가결 1건(2204886)도 `기획재정위원회`였다(11-29 실측, 표본은 저장하지 않았다). `JRCMIT_NM=재정경제기획위원회`로 거르면 제안일 2024-06-05~2026-11-11의 40건이 왔고, 39건은 본회의 결과가 없었다(`allbill-22-renamed-committee`). 소관위원회로 거를 때는 두 이름을 모두 고려해야 한다.
- 모든 응답은 HTTP 200이다. 성공과 오류 모두 `Content-Type: text/html;charset=UTF-8`로 왔다. JSON이어도 `application/json`이 아니므로 본문으로 판단해야 한다.
- 재현 예(`<키>`에 발급받은 키를 넣는다. 키 없이 보내면 쪽당 5행만 온다):

```bash
curl -sS -A 'taxsift-ingest-research/0.1' -G https://open.assembly.go.kr/portal/openapi/ALLBILLV2 \
  --data-urlencode 'KEY=<키>' --data-urlencode 'Type=json' --data-urlencode 'pIndex=1' --data-urlencode 'pSize=5' \
  --data-urlencode 'ERACO=제21대' --data-urlencode 'BILL_NO=2116313'
```

## 5. 응답 구조

성공 응답은 서비스 이름을 키로 한 배열 하나다(실측). 키가 있어도 구조는 같다.

```text
{"<서비스 이름>":[{"head":[{"list_total_count":N},{"RESULT":{"CODE":"INFO-000","MESSAGE":"정상 처리되었습니다."}}]},{"row":[{...},...]}]}
```

- `list_total_count`만 정수이고 나머지 값은 문자열이거나 `null`이다. 값이 없으면 키를 빼지 않고 `null`로 온다(국가법령정보는 키를 빼거나 빈 문자열로 온다). 본회의 수정안의 `SUMMARY`도 `null`이었다.
- 날짜는 대부분 `YYYY-MM-DD`다(국가법령정보는 `YYYYMMDD`). `VCONFBILLCONFLIST`의 `CONF_DT`는 `YYYYMMDD` 뒤에 공백 8자가 붙어 왔다.
- 키 없는 호출은 한 쪽에 5행이 왔다. 가이드의 10건과 다르다. `BILLJUDGECONF`는 `list_total_count`가 7이었는데 키 없이는 첫 쪽에 5행이 왔고, 키로 `pSize=20`을 주면 7행이 왔다.
- 파일 주소 칸 하나에 주소 여러 개가 쉼표로 이어져 올 수 있다(`allbill-jongbu`의 `HWP_URL1`·`PDF_URL1`은 각각 2개).
- 16대 이전 자료는 형식이 다르다. 15·16대의 `BILL_ID`는 숫자 문자열(`027395`)이고 의안번호는 6자리(`162990`)다. 같은 의안이 여러 행으로 반복되고, `list_total_count`도 반복된 행을 센다. 16대 법인세법 원안가결은 4행이 모두 162990이었다. 15대 행은 `PROM_*`가 `null`이었다. 17대는 의안번호가 6자리이고 `BILL_ID`가 `PRC_`로 시작하며, 받은 3행에 반복은 없었다(`allbill-15-corp`, `allbill-16-corp`, `allbill-17-corp`).
- 17대 정부안 177521의 제안이유에는 깨진 문자(전각 물음표 `？`)가 들어 있었다(`summary-17-corp`).
- 값이 없는 문자열 칸이 공백 한 칸(`" "`)으로 오기도 한다(`allbill-21-passed-not-promulgated`의 `GOV_` 행 `RGS_CONF_NM`).
- 목록 서비스 `nzmimeepazxkubdpn`의 행: `BILL_ID`, `BILL_NO`, `BILL_NAME`, `COMMITTEE`, `COMMITTEE_ID`, `PROPOSE_DT`, `PROC_RESULT`, `PROC_DT`, `AGE`, `DETAIL_LINK`, `PROPOSER`, `MEMBER_LIST`, `RST_MONA_CD`, `RST_PROPOSER`, `PUBL_MONA_CD`, `PUBL_PROPOSER`, `COMMITTEE_DT`, `CMT_PRESENT_DT`, `CMT_PROC_DT`, `CMT_PROC_RESULT_CD`, `LAW_PRESENT_DT`, `LAW_SUBMIT_DT`, `LAW_PROC_DT`, `LAW_PROC_RESULT_CD`.
- 의안 상세 `BILLINFODETAIL`의 행: `BILL_ID`, `BILL_NO`, `BILL_NM`, `PPSR_KIND`, `PPSR`, `PPSL_DT`, `PPSL_SESS`, `JRCMIT_NM`, `JRCMIT_CMMT_DT`, `JRCMIT_PRSNT_DT`, `JRCMIT_PROC_DT`, `JRCMIT_PROC_RSLT`, `LAW_CMMT_DT`, `LAW_PRSNT_DT`, `LAW_PROC_DT`, `LAW_PROC_RSLT`, `RGS_PRSNT_DT`, `RGS_RSLN_DT`, `RGS_CONF_NM`, `RGS_CONF_RSLT`, `GVRN_TRSF_DT`, `PROM_LAW_NM`, `PROM_DT`, `PROM_NO`. 제안이유·주요내용 본문 필드는 없다.
- 의안정보 통합 `ALLBILLV2`의 행: `ERACO`, `BILL_ID`, `BILL_NO`, `BILL_KND`, `BILL_NM`, `PPSR_KND`, `PPSR_NM`, `PPSL_SESS`, `PPSL_DT`, `JRCMIT_NM`, `JRCMIT_CMMT_DT`, `JRCMIT_PRSNT_DT`, `JRCMIT_PROC_DT`, `JRCMIT_PROC_RSLT`, `LAW_CMMT_DT`, `LAW_PRSNT_DT`, `LAW_PROC_DT`, `LAW_PROC_RSLT`, `RGS_PRSNT_DT`, `RGS_RSLN_DT`, `RGS_CONF_NM`, `RGS_CONF_RSLT`, `GVRN_TRSF_DT`, `PROM_LAW_NM`, `PROM_DT`, `PROM_NO`, `LINK_URL`, `PASSGUBN`, `PROC_STAGE_CD`, `HWP_URL1`, `HWP_URL2`, `PDF_URL1`, `PDF_URL2`. `BILLINFODETAIL`의 처리 경과와 `PROM_*`를 모두 담고, 제안자 칸 이름이 `PPSR_KND`·`PPSR_NM`으로 다르다.
- 제안이유 `BPMBILLSUMMARY`의 행: `BILL_NO`, `BILL_NAME`, `BILL_ID`, `SUMMARY`, `AGE`.
- 의안검색 `TVBPMBILL11`의 행: `BILL_ID`, `BILL_NO`, `AGE`, `BILL_NAME`, `PROPOSER`, `PROPOSER_KIND`, `PROPOSE_DT`, `CURR_COMMITTEE_ID`, `CURR_COMMITTEE`, `COMMITTEE_DT`, `COMMITTEE_PROC_DT`, `LINK_URL`, `RST_PROPOSER`, `LAW_PROC_RESULT_CD`, `LAW_PROC_DT`, `LAW_PRESENT_DT`, `LAW_SUBMIT_DT`, `CMT_PROC_RESULT_CD`, `CMT_PROC_DT`, `CMT_PRESENT_DT`, `PROC_DT`, `RST_MONA_CD`, `PROC_RESULT_CD`, `PASS_GUBUN`. 요청 인자 `BILL_ID_REF`는 출력에 없다.
- 심사 경과 `BILLJUDGECONF`의 행: `ERACO`, `BILL_ID`, `BILL_NO`, `BILL_NM`, `PPSR`, `PPSL_DT`, `JRCMIT_CONF_NM`, `JRCMIT_CONF_DT`, `JRCMIT_CONF_RSLT`(예: 상정, 제안설명, 검토보고, 대체토론). 보고서 본문이나 파일 주소는 없다.
- 의안 접수목록 `BILLRCPV2`의 행: `ERACO`, `BILL_ID`, `BILL_NO`, `BILL_KIND`, `BILL_NM`, `PPSR_KIND`, `PPSL_DT`, `PROC_RSLT`, `LINK_URL`, `BOOK_HWPURL`, `COST_HWPURL`, `PPSR_NM`, `WTHD_DT`, `BOOK_PDFURL`, `COST_PDFURL`.
- 의안별 회의록 `VCONFBILLCONFLIST`의 행: `BILL_ID`, `BILL_NM`, `CONF_KND`, `CONF_ID`, `ERACO`, `SESS`, `DGR`, `CONF_DT`, `DOWN_URL`. `BILL_NM`은 의사일정의 안건 번호가 앞에 붙은 문자열이다(예: ` 3. 종합부동산세법 일부개정법률안(류성걸 의원 대표발의)(의안번호 2116313)`).

오류 판정:

| 경우 | 응답 | 근거 |
|---|---|---|
| 결과 없음 | 최상위 `{"RESULT":{"CODE":"INFO-200","MESSAGE":"해당하는 데이터가 없습니다."}}`. `head`·`row`가 없다 | 실측(`list-bills-empty`, `committee-bills-empty`) |
| 필수 인자 누락 | `ERROR-300` "필수 값이 누락되어 있습니다. 요청인자를 참고 하십시오." | 실측(`error-key-missing`, `error-summary-bill-id`, `error-allbill-no-eraco`, `error-bill-search-no-age`) |
| 인증키 무효(`KEY=sample`을 적어 보냄) | `ERROR-290` "인증키가 유효하지 않습니다..." | 실측(`error-key-invalid`) |
| 없는 서비스 이름 | `ERROR-310` "해당하는 서비스를 찾을 수 없습니다..." | 실측(`error-service-unknown`) |
| 의안의 대수와 다른 `ERACO` | `INFO-200`(결과 없음과 같다) | 실측(`allbill-wrong-eraco-empty`) |
| 그 서비스에 없는 `BILL_ID`(본회의 수정안) | `INFO-200` | 실측(`amendment-receipt-empty`, `amendment-allbill-empty`, `amendment-judge-conf-empty`, `amendment-bill-search-empty`) |
| 일별 호출 한도 초과 | `ERROR-337` "일별 트래픽 제한을 넘은 호출입니다. 오늘은 더이상 호출할 수 없습니다." | 명세서 |
| 쪽당 1,000건 초과 | `ERROR-336` | 명세서 |
| 쪽 번호 형식 오류 | `ERROR-333` | 명세서 |
| 서버·데이터베이스·SQL 오류 | `ERROR-500`, `ERROR-600`, `ERROR-601` | 명세서 |
| 인증서 폐기 | `ERROR-990` | 명세서 |
| 관리자가 키 사용을 제한함 | `INFO-300` | 명세서 |

판정 순서: 본문이 JSON이 아니면 형식 오류. 최상위 키가 `RESULT`이면 `CODE`로 결과 없음, 인증, 요청 오류를 나눈다. 아니면 `head`의 `RESULT.CODE`가 `INFO-000`인지 보고 `row`를 읽는다. 이번에 받은 `ERROR-300`은 모두 필수 인자가 빠진 경우였다. 키가 없어서 `ERROR-300`이 나는 서비스는 찾지 못했다. `INFO-300`은 `INFO`로 시작하지만 키 사용 제한이므로 정상으로 보면 안 된다. `INFO-200`은 대수가 틀렸거나 그 서비스가 모르는 의안ID일 때도 오므로, 의안ID로 조회해 `INFO-200`을 받으면 없는 의안으로 단정하지 않는다.

## 6. 식별자와 연결 방법

| 값 | 형식(실측) | 의미 |
|---|---|---|
| `BILL_ID` | `PRC_`, `ARC_`, `GOV_`로 시작하는 34자 문자열이거나 숫자 문자열이다. 예: `PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8`(영문과 숫자가 번갈아 옴), `PRC_D4B3CAAA43E540B1B380438168DD83`(2026년 제안, 16진수), `ARC_H2X2A0T9Z0A1J1J1P1F1G5F4V4Y0C0`, `GOV_B2P3F1B2E2Z7E1B3V2H8K4A3Z4O4B1`, `027395`(16대). 21·22대 정부안 표본 3건(2117152, 2112393, 2203526)은 `ARC_`, 17대 정부안 177521은 `PRC_`였다 | 의안 하나를 가리키는 시스템 ID. 상세·심사 경과·접수목록·회의록 조회의 인자다. 형식으로 의안 종류를 판단하지 않는다 |
| `BILL_NO`, `의안번호` | 20대 이후 7자리(`2116313`), 15~17대 6자리(`162990`) 숫자 문자열. 표본 6개 대수(15·16·17·20·21·22대)에서 앞 2자리가 대수와 같았다 | 의안번호. 대수가 바뀌면 번호 체계가 새로 시작한다. 한 의안만 가리키지 않을 수 있다(아래) |
| `ERACO` / `AGE` | `제21대` / `21` | 대수. 서비스마다 이름과 형식이 다르다 |
| `PROM_LAW_NM`, `PROM_DT`, `PROM_NO` | `종합부동산세법`, `2022-09-15`, `18977` | 그 의안이 공포된 법률의 이름, 공포일, 공포번호. 공포되지 않았으면 `null` |
| 법령 쪽 `법령명한글`, `공포일자`, `공포번호` | `종합부동산세법`, `20220915`, `18977` | 국가법령정보의 같은 값 |

`BILL_NO`가 겹치는 경우: 의안번호 2117152에는 정부가 낸 원안(`ARC_H2X2...`)과 본회의 수정안(`PRC_K2C2...`, 신동근의원 등 40인, 2022-12-23 제안)이 함께 있다. `BPMBILLSUMMARY`에 `BILL_NO=2117152`를 주면 두 행이 오고, 수정안 행의 `SUMMARY`는 `null`이다(`summary-sangsok-gov`). `ALLBILLV2`와 `TVBPMBILL11`은 같은 번호로 원안 한 행만 줬다(`allbill-2117152`, `bill-search-2117152`). 두 `BILL_ID`의 `BILLINFODETAIL`은 각각 원안(`PROM_*`가 법률 제19195호)과 수정안(`PROM_*`가 `null`, 소관위원회 칸이 `본회의`)을 줬다. 따라서 의안 식별자로는 `BILL_ID`를 써야 한다.

의안번호 2126666도 같은 번호로 두 행이 왔다. `PRC_` 행은 본회의 원안가결(2024-05-28)과 정부 이송(2024-05-28), `GOV_` 행은 임기만료폐기(2024-05-29)였고, 두 ID는 접두어만 다르다(`allbill-21-passed-not-promulgated`). 이 의안은 본회의에서 가결되었지만 `PROM_*`가 비어 있다. 공포 여부는 본회의 결과가 아니라 `PROM_*`로 판단한다.

의안에서 법령으로는 `PROM_*`로 이어진다. `BILLINFODETAIL`과 `ALLBILLV2`의 `PROM_*`가 국가법령정보 `lawSearch.do?target=eflaw&query=<법령명>&ancYd=<공포일자>~<공포일자>`의 `법령명한글`, `공포일자`, `공포번호`와 일치한다.

법령에서 의안으로는 직접 이어지지 않는다. 국가법령정보 `법령` 응답에는 의안번호나 의안ID 필드가 없다(#56 실측). 상속세 및 증여세법 법률 제19195호(MST 247439, `efYd=20230101`)의 `기본정보`는 `법령ID` `001561`, `공포일자` `20221231`, `공포번호` `19195`, `제개정구분` `일부개정`을 주고, `개정문`은 공포문과 개정 조문, `제개정이유`는 개정 이유 문장이다. 두 곳 모두 의안번호나 의안ID를 담지 않는다. 그래서 `ALLBILLV2`를 대수(`ERACO`), 법령명(`BILL_NM`, 부분 일치), 본회의 결과(`RGS_CONF_RSLT`)로 걸러 행의 `PROM_*`를 대조한다. `ALLBILLV2`의 요청 인자에는 `PROM_NO` 같은 공포 정보가 없고 대수가 필수다(명세서).

공포일에서 대수 정하기: 20대 마지막 본회의(2020-05-20)에서 가결된 2024993은 21대 임기가 시작된(2020-05-30) 뒤인 2020-06-09에 공포되었고, `ERACO=제20대`로 조회된다(`bill-search-20-last-plenary`, `allbill-20-promulgated-in-21`). `ERACO=제21대`로는 조회하지 않았다. 이 사례에서 의안의 대수는 공포일이 속한 대수가 아니라 의안이 다뤄진 국회의 대수였다. 따라서 공포일이 속한 대수와 바로 앞 대수를 모두 검색해야 한다. 임기는 `nokivirranikoinnk`에서 제21대 2020-05-30~2024-05-29, 제22대 2024-05-30~2028-05-29로 확인했다(`assembly-terms`). 이 서비스는 날짜 문자열 형식이 섞여 있고(`2024. 5. 30.`, `2020.5.30.`), 제20대·제21대 행이 두 번 나온다. 제15대 임기는 제14대와 같은 1992~1996으로 잘못 적혀 있다. 실행 중에 이 서비스를 읽기보다 대수별 임기를 고정 표로 두는 편이 안전하다.

의안ID에서 대수 정하기: `ALLBILLV2`는 `ERACO` 없이 `BILL_ID`만 주면 `ERROR-300`, 다른 대수를 주면 `INFO-200`이다(`error-allbill-bill-id-no-eraco`, `allbill-wrong-eraco-empty`). `BILLRCPV2`는 `BILL_ID`만으로 `ERACO`를 준다(`receipt-22-gov`). 본회의 수정안 ID는 `BILLRCPV2`, `ALLBILLV2`, `BILLJUDGECONF`, `TVBPMBILL11` 모두 결과가 없었고, `BILLINFODETAIL`만 상세를 줬다. `BILLINFODETAIL`에는 `ERACO`가 없지만 `BILL_NO`가 있으므로 앞 2자리로 대수를 정할 수 있다. 다만 이 앞 2자리 규칙은 표본으로만 확인했다.

대안과 반영된 의안: `TVBPMBILL11`에 `AGE`와 `BILL_ID_REF`=대안의 `BILL_ID`를 주면 그 대안에 반영되어 폐기된 의안이 나온다. 기획재정위원장 대안 2113613으로 18건(의원안 17건, 정부안 2112393 1건)을 받았다(`bill-search-alternative-ref`). #56에서 본 `대안반영폐기` 의안 2112862도 이 18건에 있다.

반대 방향(반영된 의안에서 대안 찾기)을 직접 가리키는 칸은 없다. 명세서 17건의 출력 항목에도 없고, `BILL_ID_REF`는 `TVBPMBILL11`의 요청 인자로만 있다. 우회해서 찾을 수는 있다. 2112862의 소관위원회 처리일은 2021-11-30이고 결과는 `대안반영폐기`다(`allbill-merged-source`). 같은 대수·법령명의 위원장 제안 의안 3건 가운데 그날 이후 가장 먼저 제안된 것은 2113613(2021-12-01)이다(`allbill-alternative-candidates`). 2113613의 `BILL_ID_REF` 목록에 2112862가 있으므로 이 후보가 맞다. 확인한 것은 이 한 건뿐이다. 처리일과 대안 제안일이 하루 달랐으므로 같은 날짜로 대조하면 찾지 못한다. 위원장 의안 이름에 법령명이 없으면 이름 검색에 걸리지 않을 수 있다(예: 20대 2024994 `법률용어 정비를 위한 정보위원회 소관 2개 법률 일부개정을 위한 법률안`).

조세 법률 개정 5건의 연결 결과:

| 법령 개정 | 의안 | 처리 경로 | 법령↔의안 연결 |
|---|---|---|---|
| 종합부동산세법 법률 제18977호(2022-09-15 공포) | 2116313 의원안(류성걸의원 등 14인) | 위원회 원안가결 2022-09-01, 법사위 수정가결 2022-09-06, 본회의 원안가결 2022-09-07, 정부 이송 2022-09-08 | 됨(#56). 법령 쪽은 법령ID `009873`, 법령일련번호 `244625`, 시행일자 `20220915`. #61에서 제안이유 텍스트와 보고서 파일 주소까지 받았다 |
| 법인세법 법률 제17476호(2020-08-18 공포) | 2101803 의원안 | 위원회 원안가결 2020-07-28, 본회의 원안가결 2020-08-04, 정부 이송 2020-08-07 | 됨(#56). 법령 쪽은 법령ID `001563`, 법령일련번호 `220951`, 시행일자 `20210101` |
| 상속세 및 증여세법 법률 제19195호(2022-12-31 공포) | 2117152 정부안(`ARC_`)과 같은 번호의 본회의 수정안(`PRC_`) | 정부 제출 2022-09-01, 소관위 상정 2022-11-18. 소관위·법사위 처리일은 `null`이고, 본회의에서 수정가결(2022-12-23), 정부 이송 2022-12-28 | 됨(#61). 정부안 행의 `PROM_*`가 공포번호 19195, 공포일 2022-12-31로 #56의 법령 쪽 값과 일치한다. 수정안 행의 `PROM_*`는 `null`이다 |
| 상속세 및 증여세법 법률 제18591호(2021-12-21 공포) | 2113613 기획재정위원장 대안 | 의원안 17건과 정부안 1건이 이 대안에 반영되어 폐기. 위원회 대안가결, 본회의 원안가결 | 됨(#61). `PROM_*`가 2021-12-21, 18591이다. 법령 쪽 검색(공포일자 하루)은 법령ID `001561`, 법령일련번호 `237879`, 공포번호 `18591`인 행을 시행일자 `20220101`과 `20230101`로 2행 줬다 |
| 법인세법 법률 제20613호(2024-12-31 공포) | 2203526 정부안(22대) | 정부 제출 2024-09-02. 소관위·법사위 처리일은 `null`이고 본회의 원안가결 2024-12-10, 정부 이송 2024-12-20 | 됨(#61, 11-29). `PROM_*`가 2024-12-31, 20613이다. 법령 쪽 검색(공포일자 하루)은 법령ID `001563`, 법령일련번호 `267551`, 공포번호 `20613`인 행을 시행일자 `20250101`, `20250701`, `20260101`로 3행 줬다(`allbill-22-corp-passed`, `law-search-corp-20241231`) |

상속세 및 증여세법 법률 제19195호를 찾은 과정: `ALLBILLV2`에 `ERACO=제21대`, `BILL_NM=상속세 및 증여세법`을 주고 `RGS_CONF_RSLT=원안가결`로 거르면 기획재정위원장 대안 3건(공포번호 17654, 18591, 19932)이 왔다(`allbill-sangsok-passed`). 그 가운데 19195는 없었고, `RGS_CONF_RSLT=수정가결`로 거르자 정부안 2117152 한 건이 왔다(`allbill-sangsok-amended`). 17654와 19932는 법령 쪽과 대조하지 않았다. #56에서 이 법률을 잇지 못한 이유는 `nzmimeepazxkubdpn`이 의원 발의안만 담는데 이 법률이 정부안으로 처리되었기 때문이다.

결론: 의원안, 정부안, 위원장 대안 경로 모두 `PROM_*`로 법령과 이을 수 있고, 22대도 같다. 법령에서 의안으로 갈 때는 공포일이 속한 대수와 바로 앞 대수에서 법령명으로 `ALLBILLV2`를 검색하고, 본회의 결과별로 `PROM_*`를 대조한다. 수정가결된 의안은 원안 행에 `PROM_*`가 붙고, 수정안은 같은 의안번호의 다른 `BILL_ID`로 따로 있다.

## 7. 본문 형식

| 항목 | 결과 | 근거 |
|---|---|---|
| 제안이유·주요내용 | `BPMBILLSUMMARY`의 `SUMMARY`가 텍스트다. 줄바꿈은 `\n`이다. 제목 줄이 의안마다 다르다. 의원안 2116313은 `제안이유 및 주요내용` 한 제목, 정부안 2117152는 `제안이유`, `주요내용`, `참고사항` 세 제목, 대안 2113613은 `2. 대안의 제안이유`, `3. 대안의 주요내용`이다. 16대 대안 162990은 `■ 제안경위`로 시작한다. 17대 정부안 177521에는 깨진 문자(`？`)가 있다. 수정안은 `null`이다 | #61 실측 |
| 검토보고서·심사보고서 | `ALLBILLV2`의 `HWP_URL1`·`PDF_URL1`(검토보고서, 심사보고서)과 `HWP_URL2`·`PDF_URL2`(체계자구검토보고서). HWP 칸 주소는 `type=0`, PDF 칸 주소는 `type=1`로 끝난다. 의안마다 채워진 칸이 다르다. 2116313은 네 칸이 모두 있고, 2117152는 `HWP_URL1`만, 대안 2113613은 네 칸이 모두 `null`이다. 파일은 likms에 있어 받지 않았다. 실제 파일이 HWP·PDF인지는 칸 이름으로만 안다 | #61 실측, 막힘 |
| 의안원문, 비용추계서 | `BILLRCPV2`의 `BOOK_HWPURL`·`BOOK_PDFURL`, `COST_HWPURL`·`COST_PDFURL`. 2116313은 의안원문 두 칸만 있고 비용추계서 칸은 `null`이다. likms 주소라 받지 않았다 | #61 실측, 막힘 |
| 수정안 | 수정안의 `BILL_ID`로 `BILLRCPV2`를 부르면 결과가 없어(`amendment-receipt-empty`) API에서 수정안 원문 파일 주소를 찾지 못했다. 받을 수 있는 것은 의안 상세(`detail-sangsok-amendment`)와 `SUMMARY`가 `null`인 제안이유 행뿐이다 | #61 실측 |
| 회의록 | `VCONFBILLCONFLIST`의 `DOWN_URL`(record.assembly.go.kr PDF). 2116313은 본회의 1건, 상임위원회 3건이었다. 받지 않았다 | #61 실측 |

이슈의 제외 범위(PDF/HWP 변환)에 따라 파일 변환은 조사하지 않았다. 원천을 추가하면 보고서는 주소만 내고 텍스트를 추출하지 않는다(8절).

## 8. 원천 추가 여부

결정: 추가한다(사용자 결정 2026-11-29, #61). #56의 선택지 C(키를 받은 뒤 다시 조사하고 결정)에 따른 결과다.

근거:

- 제안이유·주요내용을 Open API의 텍스트로 받는다(7절).
- 정부안과 위원장 대안을 받고, 그 의안이 공포된 법률과 이을 수 있다. 22대 1건을 포함해 조세 법률 개정 5건을 이었다(6절).
- 보고서 파일은 likms에 있어 받을 수 없고 주소만 낼 수 있다. 수정안 본문도 받지 못한다. 이 둘은 범위에서 뺀다.

범위(명령 이름과 출력 계약은 #74의 명세 PR에서 정한다):

| 넣는 자료 | 서비스 |
|---|---|
| 의안 검색: 대수(필수), 의안명(부분 일치), 제안자 구분, 본회의 결과, 소관위원회 | `ALLBILLV2` |
| 의안 상세: 처리 경과, 공포 법률(`PROM_*`), 상세 링크, 보고서 파일 주소(링크만) | `ALLBILLV2`(`ERACO`와 `BILL_ID`) |
| 제안이유·주요내용 텍스트 | `BPMBILLSUMMARY`(`BILL_NO`로 받아 `BILL_ID`로 행을 고른다) |
| 심사 회의 이력 | `BILLJUDGECONF` |
| 대안에 반영된 의안 목록 | `TVBPMBILL11`(`AGE`, `BILL_ID_REF`) |

넣지 않는 것: 보고서·의안원문·회의록 파일 내려받기와 텍스트 추출, likms 화면 요청, 수정안 원문, 예산안·결산 의안.

명령 후보(#74의 명세 PR에서 정했다. 11절과 cli-spec.md 8절 "의안"):

- `bill search`: `ALLBILLV2` 검색. 행마다 `BILL_ID`, `BILL_NO`, 의안명, 제안자 구분·이름, 제안일, 본회의 결과, 공포 법률(법률명, 공포일, 공포번호)을 낸다.
- `bill get --id <BILL_ID>`: 위 표의 상세, 제안이유, 심사 회의 이력, 대안이면 반영된 의안 목록을 낸다. `ALLBILLV2`는 대수가 필수이므로 대수부터 정한다(6절). 본회의 수정안처럼 `ALLBILLV2`에 없는 ID는 `BILLINFODETAIL`만 답한다. 그때 무엇을 낼지(줄인 상세 또는 오류)는 명세 PR에서 정한다.
- 법령에서 의안 찾기: 공포일이 속한 대수와 바로 앞 대수로 `ALLBILLV2`를 검색하고 `PROM_*`를 대조한다(6절). #56의 `law bills` 후보를 넣을지는 명세 PR에서 정한다. 넣지 않으면 `bill search` 결과의 공포 법률 칸으로 대조한다.
- 지원 대수: 17대 이후를 권고한다. 받은 표본에서 16대 이전은 같은 행이 반복되고 `BILL_ID`가 숫자였으며, 15대는 `PROM_*`가 비어 있었다(5절). 17대 제안이유에는 깨진 문자가 있었다. 정하는 것은 명세 PR이다.
- 소관위원회 필터: 22대 안에서 위원회 이름이 바뀌어 `JRCMIT_NM`이 의안마다 다르다(4절). 이 점을 사용 안내에 적거나 두 이름을 함께 찾는다.
- 출력: `source`로 열린국회정보를 남긴다. 식별자는 `BILL_ID`이고 `BILL_NO`는 문자열로 함께 낸다(6절의 번호 중복). 출력 계약이 바뀌므로 `schema_version`을 올린다.
- 이용 조건: 출처 표시(약관 제7조)를 출력이나 사용 안내에 넣는다. 의안 서비스는 공공누리 제1유형(출처표시)이다.
- 요청 간격: 공개된 초당 한도가 없으므로 원천별 간격 파일을 따로 둔다.

`AGENTS.md` 변경안(#74의 명세 PR에서 반영한다). 출처 분리에 더할 줄:

```markdown
  - 의안(법률안의 제안이유·주요내용, 처리 경과, 공포 법률, 대안 반영 관계)은 열린국회정보 Open API에서만 가져온다. 국가법령정보의 제개정이유와 의안의 제안이유는 다른 자료 유형이므로 서로 대체하지 않는다.
  - 의안정보시스템(likms.assembly.go.kr)은 robots.txt가 막으므로 화면과 파일을 요청하지 않는다. 응답의 파일 주소는 링크로만 낸다.
```

인증키 규칙으로 더할 항목:

```markdown
- 열린국회정보 인증키:
  - 읽는 순서: 환경 변수 `TAXSIFT_INGEST_ASSEMBLY_KEY` → 사용자 설정 파일 `~/.config/taxsift-ingest/config.json`의 `assembly.key`. 앞에서 값을 찾으면 뒤는 읽지 않는다. Windows 설정 파일 위치는 `LAW_OC`와 같다.
  - 키가 없으면 오류로 알리고 키 없는(sample) 호출로 대신하지 않는다. 키 없는 호출은 쪽당 5행만 주므로 목록이 잘린다.
  - 키 값을 저장소, 로그, fixture, 오류 메시지, PR 본문에 남기지 않는다. 요청 URL을 기록할 때는 `KEY` 값을 가린다. 의안 응답은 캐시하지 않는다.
```

테스트 전략의 인증키 줄(`Request`의 `Debug`가 `OC` 값을 출력하지 않는다, URL 문자열에 직접 `OC=`를 붙이지 않는다)에 `KEY`를 더한다.

## 9. 후속 이슈 범위

후속 작업은 #74 한 이슈에서 명세, 코어, CLI 세 PR로 나눠 한다.

- 명세 PR: `cli-spec.md`와 `output-contract.md`에 `bill` 명령과 출력 계약(`schema_version`)을 정한다. 8절의 `AGENTS.md` 변경안, 오류 판정(5절), 출처 표시를 반영한다.
- 구현 PR(코어, CLI): 열린국회정보 인증키 설정, core의 열린국회정보 모듈(전송·응답 판정·키 가림), CLI `bill` 명령, `assembly-samples/` 표본을 fixture로 쓰는 시험.
- 확인하지 못한 것:
  - 호출 한도 200000의 단위, 인증키 이용내역 화면(로그인 필요. 2026-11-29 #74 명세 때도 확인하지 못했다)
  - 보고서 파일의 실제 형식과 내용(likms)
  - 수정안 원문(API에 주소가 없고, 파일이 있다면 likms)
  - 반영된 의안에서 대안을 찾는 우회 방법이 다른 의안에서도 맞는지(1건만 확인)
  - `BILL_NO` 앞 2자리가 대수라는 규칙이 다른 대수에서도 맞는지(6개 대수 표본)
  - 16대 이전에 같은 행이 반복되는 조건, `GOV_` 행이 생기는 조건
- 별도 확인 과제: likms가 `User-agent: *`에 `Disallow: /`를 두므로 이 프로젝트의 User-Agent로는 의안정보시스템 화면과 첨부 파일을 요청하지 않는다. 파일 본문이 필요해지면 국회 사무처에 문의하는 선택지가 있다.

## 10. 표본

`assembly-samples/`에 요청 파일(`*.request.json`)과 응답 파일을 함께 둔다. 요청 파일은 `law-samples/`와 같은 형식이다. JSON 응답은 들여쓰기만 다시 했다. `robots-likms`는 줄 끝 공백만 지웠고, `catalog-bill-services`는 행을 골라 남겼다(아래 표).

- #56 표본: 요청 시각은 모두 2026-11-23(KST)이다. 열린국회정보 호출은 키를 보내지 않았으므로 가릴 값이 없다. #61에서 `error-key-missing`의 설명을 고쳤다(3절).
- #61 표본: 요청 시각은 2026-11-24이다. `notice-3817`, `robots-record`, `summary-jongbu-nokey`, `allbill-jongbu-nokey`, 아래 표에서 "11-29"로 표시한 표본, `openapi-specs.txt`의 의안검색·임기정보 명세서는 2026-11-29다. 요청 파일과 응답 파일의 `KEY`·`OC` 값은 `***`로 바꿨다. 디렉터리 전체에서 실제 키 값과 `OC` 값이 남은 개수가 0임을 확인했다. `allbill-22-renamed-committee`는 40행 가운데 앞 3행만 남겼다.
- #74 표본: 요청 시각은 2026-11-29 21:07~21:08이다. `KEY` 값은 `***`로 바꿨다. `allbill-page-size-100`은 100행 가운데 앞 3행만 남겼다.
- `openapi-specs.txt`: 명세서 17건의 첫 시트를 셀마다 탭으로 나눈 텍스트다. 엑셀 파일 자체는 두지 않았다.

| 파일 이름 앞부분 | 내용 |
|---|---|
| `robots-open`, `robots-likms` | 두 호스트의 robots.txt(텍스트) |
| `list-bills-age21` | 발의법률안 목록 3건 요청, 5행 응답(전체 23,655건) |
| `list-bills-by-name` | 상속세 및 증여세법 일부개정법률안, 대안반영폐기 |
| `list-bills-passed-tax` | 기획재정위원회, 원안가결 5건(종합부동산세법, 법인세법 포함) |
| `list-bills-empty` | 결과 없음(`INFO-200`) |
| `list-bills-no-government-bill` | `PROPOSER=정부`로 결과 없음 |
| `detail-passed-jongbu`, `detail-passed-corporate` | 공포된 의안 상세(`PROM_*`가 채워짐) |
| `detail-merged-sangsok` | 대안반영폐기 의안 상세(`PROM_*`가 `null`) |
| `detail-unpassed` | 임기만료폐기 의안 상세 |
| `judge-conf` | 종합부동산세법 의안의 심사 회의 이력(키 없이, 7건 중 5행) |
| `error-key-missing`, `error-key-invalid`, `error-service-unknown` | `ERROR-300`(`ALLBILLV2`에 `ERACO` 없음), `ERROR-290`, `ERROR-310` |
| `law-eflaw-247439` | 상속세 및 증여세법 법률 제19195호 시행본 전문. `기본정보`, `개정문` 앞 12줄, `제개정이유`만 남기고 `조문`과 `부칙`은 뺐다 |
| `law-search-jongbu`, `law-search-corporate` | 공포일자 하루로 좁힌 시행본 검색. 결과가 1건이면 `law`가 배열이 아닌 객체로 온다 |
| `catalog-bill-services` | #61. `OPENSRVAPI` 281행 가운데 의안 관련 서비스와 `OPENSRVAPI` 자신 25행 |
| `openapi-specs.txt` | #61. 의안 관련 명세서 16건과 대수별 임기정보 명세서 1건의 텍스트 |
| `notice-3817` | #61. 2025-11-12 공지 본문(공지 화면이 부르는 `selectBulletin.do` 응답) |
| `robots-record` | #61. record.assembly.go.kr robots.txt(HTTP 404) |
| `summary-jongbu`, `summary-sangsok-gov`, `summary-alternative` | #61. 의원안, 정부안(수정안 행 포함), 위원장 대안의 제안이유 |
| `summary-jongbu-nokey`, `allbill-jongbu-nokey` | #61. 키 없이 필수 인자를 준 정상 응답 |
| `allbill-jongbu` | #61. 의안정보 통합 한 행(보고서 파일 주소 포함) |
| `allbill-sangsok-passed`, `allbill-sangsok-amended` | #61. 상속세 및 증여세법 본회의 원안가결(대안 3건)과 수정가결(정부안 1건) |
| `allbill-alternative`, `allbill-2117152` | #61. 대안 2113613, 의안번호 2117152(원안 한 행만 옴) |
| `detail-sangsok-gov`, `detail-sangsok-amendment` | #61. 의안번호 2117152의 정부안과 수정안 상세 |
| `bill-search-2117152`, `bill-search-alternative-ref` | #61. 의안검색 `TVBPMBILL11`. 의안번호 조회, `BILL_ID_REF`로 대안 반영 의안 18건 |
| `committee-bills-empty` | #61. 위원회안·대안 `nxtkyptyaolzcbfwl` 결과 없음 |
| `judge-conf-keyed` | #61. 키로 받은 심사 회의 이력 7건 |
| `receipt-jongbu`, `minutes-jongbu` | #61. 의안 접수목록(의안원문 주소), 의안별 회의록 목록(회의록 PDF 주소) |
| `error-summary-bill-id`, `error-allbill-no-eraco`, `error-bill-search-no-age` | #61. 필수 인자 누락 `ERROR-300`(키 있음) |
| `law-search-sangsok-2021` | #61. 상속세 및 증여세법 법률 제18591호, 공포일자 하루로 좁힌 시행본 검색(2행) |
| `allbill-22-corp-passed`, `law-search-corp-20241231` | #61, 11-29. 22대 법인세법 원안가결 2건과 법률 제20613호의 법령 쪽 검색 |
| `allbill-22-renamed-committee` | #61, 11-29. `JRCMIT_NM=재정경제기획위원회` 결과(40행 가운데 3행) |
| `error-allbill-bill-id-no-eraco`, `allbill-wrong-eraco-empty`, `receipt-22-gov` | #61, 11-29. `BILL_ID`만 준 `ALLBILLV2`(`ERROR-300`), 대수가 틀린 `ALLBILLV2`(`INFO-200`), `BILL_ID`만으로 `ERACO`를 주는 `BILLRCPV2` |
| `amendment-receipt-empty`, `amendment-allbill-empty`, `amendment-judge-conf-empty`, `amendment-bill-search-empty` | #61, 11-29. 본회의 수정안 ID로 네 서비스 모두 `INFO-200` |
| `allbill-17-corp`, `allbill-16-corp`, `allbill-15-corp` | #61, 11-29. 17·16·15대 법인세법 원안가결. 셋 다 의안번호가 6자리다. 15·16대는 `BILL_ID`가 숫자이고 같은 행이 반복된다 |
| `summary-17-corp`, `summary-16-corp`, `detail-16-corp` | #61, 11-29. 17·16대 제안이유, 숫자 `BILL_ID`로 받은 상세 |
| `assembly-terms` | #61, 11-29. 역대 국회 임기정보 첫 쪽 30행(전체 55행) |
| `bill-search-21-last-plenary`, `allbill-21-passed-not-promulgated` | #61, 11-29. 21대 마지막 본회의 가결 의안, 같은 번호의 `PRC_`·`GOV_` 두 행 |
| `bill-search-20-last-plenary`, `allbill-20-promulgated-in-21` | #61, 11-29. 20대 마지막 본회의 가결 의안, 21대 임기 중 공포된 20대 의안 |
| `allbill-proposal-date-exact`, `allbill-proposal-date-month` | #61, 11-29. `PPSL_DT`에 날짜 전체와 연월을 준 결과 |
| `allbill-merged-source`, `allbill-alternative-candidates` | #61, 11-29. 대안반영폐기 의안 2112862, 같은 법령명의 위원장 대안 3건 |
| `allbill-page-size-100` | #74, 11-29. `pSize=100`으로 받은 100행(842건 가운데). 앞 3행만 남겼다 |
| `allbill-result-passed`, `allbill-proposer-government`, `allbill-proposer-member` | #74, 11-29. `RGS_CONF_RSLT=가결`(부분 일치), `PPSR_KND=정부`, `PPSR_KND=의원` |
| `bill-search-ref-non-alternative`, `receipt-17` | #74, 11-29. 대안이 아닌 의안의 `BILL_ID_REF`(결과 없음), 17대 의안의 `BILLRCPV2`(`ERACO` 제17대) |

likms의 화면과 파일은 표본이 없다. 이 표본은 조사 근거다. 테스트 fixture로 쓸 위치와 형식은 #74의 구현 PR에서 정한다.

## 11. 명세 결정과 추가 실측(#74)

명령과 출력은 [CLI 명세](cli-spec.md) 8절 "의안"과 [출력 계약](output-contract.md) 7절 "의안"(1.8 예정)에 있다. 이 절은 그 근거를 적는다.

사용자가 정한 것(2026-11-29):

- 지원 대수는 17~22대다. 15·16대는 반복 행, 숫자 `BILL_ID`, 공포 정보 누락이 있었다(5절).
- 의안정보 통합 API(`ALLBILLV2`)에 없는 의안(본회의 수정안 등)을 `bill get`에 주면 `unsupported`다.
- 법령에서 의안을 찾는 명령(`law bills`)은 넣지 않는다. `bill search` 결과의 공포 정보로 대조한다.
- 반영된 의안에서 대안을 찾는 역방향은 넣지 않는다. 우회 방법을 1건에서만 확인했다(6절).
- 소관위원회 필터는 두지 않는다. 22대 안에서 위원회 이름이 바뀌어 같은 법률의 의안도 이름이 갈렸다(4절).

에이전트가 정한 것:

| 항목 | 정한 것 | 근거 |
|---|---|---|
| 명령·옵션 이름 | `bill search <QUERY> --assembly <N> [--proposer-kind] [--result] [--page] [--limit]`, `bill get --id <BILL_ID> [--include]...` | 다른 그룹의 `search`·`get`과 `law get --include`를 따랐다 |
| `bill get`의 대수 찾기 | `BILLRCPV2`(`BILL_ID`)의 `ERACO`를 쓴다 | `BILL_ID`만으로 `ERACO`를 준다(17·22대 실측). `BILL_NO` 앞 2자리 규칙은 표본으로만 확인했다 |
| `--result` 값 | `passed`(`가결`), `passed-original`(`원안가결`), `passed-amended`(`수정가결`) | 법령과 이을 때 필요한 경로다. `가결`은 부분 일치로 둘을 함께 받는다(아래 실측). 그 밖의 결과 값 목록은 확인하지 못했다 |
| `--limit` 최댓값 | 100 | 실측 100. 명세서 상한은 1,000이다 |
| 요청 간격 | 3초 | 공개된 초당 한도가 없다. 조사 때 쓴 값이다 |
| 포함 목록 상한 | 5쪽(500행) | 실측 최대 18행. 상한을 넘으면 일부를 내지 않고 `source_format`이다(`law versions`와 같다) |
| 오류 매핑 | `ERROR-290`·`ERROR-990`·`INFO-300`은 `source_auth`, 그 밖의 `ERROR-*`는 `source_error`(원천 코드를 `source_result`로 냄) | 명세서 오류 코드표(5절) |

추가 실측(2026-11-29 21:07~21:08 KST, open.assembly.go.kr Open API 7회, 같은 호스트 요청 사이 3초 이상):

| 확인 | 결과 | 표본 |
|---|---|---|
| `ALLBILLV2` `pSize=100` | 21대 조세특례제한법 842건 가운데 100행이 왔고 `BILL_ID` 100개가 모두 달랐다. 21대 법인세법(66건)은 한 쪽에 66행이 왔다(표본 없음) | `allbill-page-size-100` |
| `RGS_CONF_RSLT=가결` | 부분 일치다. 21대 상속세 및 증여세법에서 원안가결 3건과 수정가결 1건이 왔다 | `allbill-result-passed` |
| `PPSR_KND=정부`, `PPSR_KND=의원` | 21대 상속세 및 증여세법에서 정부 4건(2117152 포함), 의원 56건 | `allbill-proposer-government`, `allbill-proposer-member` |
| 대안이 아닌 의안의 `BILL_ID_REF` | 결과 없음(`INFO-200`) | `bill-search-ref-non-alternative` |
| 17대 의안의 `BILLRCPV2` | `ERACO` `제17대`가 왔다 | `receipt-17` |
| 응답의 키 반사 | 7회 응답 본문 모두에 키 값이 그대로든 퍼센트 인코딩으로든 없었다 | — |
