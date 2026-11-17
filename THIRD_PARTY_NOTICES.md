# 제3자 고지

이 프로젝트가 참고하는 외부 프로젝트와, 그 프로젝트에서 옮긴 코드의 출처와 라이선스를 적는다. 규칙은 `AGENTS.md`의 "참고 프로젝트 코드"에 있다.

## 참고 허용 프로젝트

코드를 읽고 참고할 수 있는 프로젝트다. 라이선스는 2026-11-17에 GitHub API로 확인했다. 확인 커밋은 그날의 기본 브랜치 HEAD다. 실제로 참고할 때는 참고한 커밋을 "옮긴 코드" 표에 따로 적는다.

| 프로젝트 | 라이선스 | 저작권 표시 | 확인 커밋 | 참고 범위 |
|---|---|---|---|---|
| https://github.com/chrisryugj/korean-law-mcp | MIT | Copyright (c) 2025 Chris | `bb76de8cc694` | 국가법령정보 Open API 조회 |
| https://github.com/zisu17/korean-taxlaw-mcp | MIT | Copyright (c) 2026 korean-taxlaw-mcp contributors | `a91872fed2c1` | 국세법령정보시스템 조회 |
| https://github.com/UpstageAI/korean-tax-mcp | MIT | Copyright (c) 2026 Upstage | `76c03d1d9414` | 국세법령정보시스템 조회 |
| https://github.com/taxwoong/nts-tax-mcp | MIT | Copyright (c) 2026 taxwoong | `97f8ed394056` | 국세법령정보시스템 조회, 요청 제한·캐시 |
| https://github.com/heritage-tax/taxlaw-nts-mcp | MIT | Copyright (c) 2026 kim-go-chon | `2aeb78f1abb0` | 국세법령정보시스템 조회, 오류 표시 |

라이선스가 없어 코드를 보지 않는 프로젝트: `ctahoon55/taxlaw-mcp`, `sowkr7979-cpu/korea-tax-law-mcp`.

## 옮긴 코드

로직을 옮기면 한 줄씩 추가한다. 옮긴 파일의 머리 주석에도 같은 출처를 적는다.

| 이 프로젝트 파일 | 출처 프로젝트 | 출처 커밋 | 출처 경로 | 내용 |
|---|---|---|---|---|
| 없음 | | | | |

## MIT 라이선스 전문

위 표의 "옮긴 코드"에 해당하는 부분에는 각 프로젝트의 저작권 표시와 함께 아래 조건이 적용된다.

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
