# AGENTS.md — taxsift-ingest

> 공통 지침: 작업 전에 `../work-hub/AGENTS.md`를 읽는다. Claude Code는 `.claude/settings.json`의 SessionStart hook으로 자동 주입된다.
> 그 파일이 없는 환경이면 이 파일의 지침만 따른다.
> 이 파일에는 이 프로젝트 전용 내용만 쓴다. 공통 지침과 충돌하면 이 파일이 우선한다.
> 단, Git·리뷰·개발·테스트 기준의 core 규칙(G-xx, R-xx, D-01~D-09, T-01~T-09)은 이 파일로 바꿀 수 없다.

## 개요

- 유형: application
- 설명: 국세법령정보시스템의 예규·질의회신·심판례·판례를 검색하고 원문을 조회하는 Rust Core Library와 CLI

## 검증 명령

커밋 전과 PR 전에 실행하고, 결과를 PR 본문에 적는다(G-08, R-02).

- 포맷/린트: 아직 정의되지 않음 (#5에서 정함)
- 빌드: 아직 정의되지 않음 (#5에서 정함)
- 테스트: 아직 정의되지 않음 (#5에서 정함. 단일 테스트 실행 방법도 함께 기록)
- 문서 변경: 링크와 참조 경로가 실제로 있는지 확인한다.

## 구조

- `docs/`: 조사·명세 문서 (#1~#4에서 추가)
- Rust workspace 구조는 #5에서 정한다. 예정: `crates/taxsift-ingest-core`, `apps/taxsift-ingest-cli`

## 프로젝트 규칙

- 이름 규칙(확정은 #3):
  - 실행 파일: `taxsift-ingest` (Windows `taxsift-ingest.exe`)
  - crate: `taxsift-ingest-core`, `taxsift-ingest-cli`
  - 환경 변수 접두사: `TAXSIFT_INGEST_`
- 참고 프로젝트(korean-taxlaw-mcp)의 코드를 복사하거나 이식하지 않는다. 요청·응답 구조는 직접 검증한 결과만 쓴다.
- 국세법령정보시스템의 공개 조회 기능만 사용한다. 인증이나 접근 제한을 우회하지 않고 대량 수집을 하지 않는다.
- 라이선스는 아직 정하지 않았다. LICENSE 파일을 임의로 추가하지 않는다.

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

- 크기별 실행 명령과 실행 시점: 작성 필요 (#5에서 정함)
- 테스트 위치와 이름 규칙: 작성 필요 (#5에서 정함)
- snapshot·golden file 위치와 갱신 명령: 없음
- flaky 테스트 격리 방법: 작성 필요 (#5에서 정함)
- TDD(T-17)를 적용하지 않는 작업: 원천 시스템 조사(#1)의 탐색용 요청과 스크립트
- 바꾼 기본 규칙과 이유: 없음
