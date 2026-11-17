# taxsift-ingest

국세 관련 자료를 검색하고 원문을 조회하는 Rust CLI입니다. 실행 파일 이름은 `taxsift-ingest`입니다.

- 법령(법률·시행령·시행규칙, 조문): 국가법령정보 Open API. 인증키(OC)가 필요합니다. 환경 변수 `TAXSIFT_INGEST_LAW_OC`나 `LAW_OC`, 또는 `~/.config/taxsift-ingest/config.json`의 `law.oc`에 넣습니다.
- 예규·질의회신·심판례·판례: 국세법령정보시스템(taxlaw.nts.go.kr). 인증키가 필요 없습니다.

아직 개발 중이며 사용 방법은 명령을 구현한 뒤(#8) 추가합니다.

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

미정입니다.
