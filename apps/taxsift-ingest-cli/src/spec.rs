//! clap 정의에 없는 명세: 오류 코드표, 지원 상태·구현 이슈 번호, 인자의 최솟값·최댓값.
//! `capabilities`와 실행 경로의 `unsupported`·`invalid_argument` 판정이 모두 이 표를 읽어 서로 어긋나지 않는다.

use taxsift_ingest_core::nts::{self, NtsType};

/// 출력 계약 9절의 종료 코드와 `retryable`. 원인 코드마다 한 줄.
pub const ERRORS: [(&str, i32, bool); 11] = [
    ("invalid_argument", 2, false),
    ("unsupported", 2, false),
    ("config_missing", 3, false),
    ("not_found", 4, false),
    ("ambiguous", 5, false),
    ("type_mismatch", 5, false),
    ("lookup_incomplete", 5, false),
    ("source_auth", 6, false),
    ("source_error", 7, true),
    ("source_format", 7, true),
    ("network", 8, true),
];

/// 원인 코드의 (종료 코드, retryable). 표에 없는 코드는 내부 오류로 보고 `(1, false)`.
pub fn exit_info(code: &str) -> (i32, bool) {
    ERRORS
        .iter()
        .find(|(c, _, _)| *c == code)
        .map_or((1, false), |&(_, exit, retryable)| (exit, retryable))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Supported,
    /// 구현 이슈 번호.
    Planned(u32),
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Supported => "supported",
            Status::Planned(_) => "planned",
        }
    }

    pub fn issue(self) -> Option<u32> {
        match self {
            Status::Supported => None,
            Status::Planned(issue) => Some(issue),
        }
    }
}

/// 지금 실행할 수 있는 명령.
pub const SUPPORTED_COMMANDS: [&str; 7] = [
    "ruling search",
    "ruling get",
    "law search",
    "law get",
    "law article",
    "cache clear",
    "capabilities",
];

/// 명령 이름(`"ruling search"` 같은 형태)의 지원 상태.
pub fn command_status(command: &str) -> Status {
    match command {
        c if SUPPORTED_COMMANDS.contains(&c) => Status::Supported,
        c if c.starts_with("precedent ") => Status::Planned(12),
        _ => Status::Supported,
    }
}

pub fn type_status(nts_type: NtsType) -> Status {
    match nts_type {
        NtsType::Inquiry => Status::Supported,
        NtsType::AdvanceRuling | NtsType::StandardAdvice => Status::Planned(11),
        NtsType::Review | NtsType::Tribunal | NtsType::Court => Status::Planned(12),
    }
}

/// 인자의 (최솟값, 최댓값). 문자열 인자는 글자 수다.
pub fn limits(command: &str, arg: &str) -> (Option<i64>, Option<i64>) {
    match arg {
        "QUERY" | "<QUERY>" => (Some(1), Some(200)),
        "--exclude" => (Some(1), i64::try_from(nts::MAX_EXCLUDE_CHARS).ok()),
        "--page" => (Some(1), Some(1000)),
        "--limit" if command == "law search" => (Some(1), Some(100)),
        "--limit" => (Some(1), Some(50)),
        "--max-chars" => (Some(1), Some(200_000)),
        "--offset" => (Some(0), None),
        _ => (None, None),
    }
}

/// clap 기본값이 아니라 검증 뒤에 채우는 기본값. `--date-field`는 명시했는지 알아야 해서 clap에 기본값을 두지 않는다.
pub fn applied_default(arg: &str) -> Option<&'static str> {
    match arg {
        "--date-field" => Some("produced"),
        _ => None,
    }
}

/// 날짜(`YYYY-MM-DD`)를 받는 인자.
pub fn is_date_arg(arg: &str) -> bool {
    matches!(arg, "--from" | "--to" | "--as-of")
}

pub fn source_of(command: &str) -> Option<&'static str> {
    match command {
        "ruling search" | "ruling get" | "precedent search" | "precedent get" => {
            Some("taxlaw.nts.go.kr")
        }
        c if c.starts_with("law ") => Some("law.go.kr"),
        _ => None,
    }
}

/// 인자 사이의 제약을 영어 한 문장씩.
pub fn constraints(command: &str) -> &'static [&'static str] {
    match command {
        "ruling search" | "precedent search" => &[
            "--from must not be later than --to",
            "--exclude is repeatable: at most 10 values, each 1 to 50 characters after trimming, duplicates removed",
            "--tax is repeatable: several values match any of them (union)",
            "--date-field requires --from or --to",
        ],
        "ruling get" | "precedent get" => &["exactly one of --id or --number"],
        "law search" => &["requires LAW_OC", "not cached; --no-cache is not accepted"],
        "law get" => &[
            "requires LAW_OC",
            "--law-id is 6 digits with leading zeros",
            "not cached; --no-cache is not accepted",
        ],
        "law article" => &[
            "requires LAW_OC",
            "--article accepts 18, 18의2, 제18조, 제18조의2",
            "not cached; --no-cache is not accepted",
        ],
        "cache clear" | "capabilities" => &["json output only", "--no-cache is not accepted"],
        _ => &[],
    }
}

/// 인증키를 읽는 위치(키 값과 설정 여부는 넣지 않는다).
pub const LAW_OC_ENV: [&str; 2] = ["TAXSIFT_INGEST_LAW_OC", "LAW_OC"];
pub const LAW_OC_FILE: &str = "~/.config/taxsift-ingest/config.json";
pub const LAW_OC_FILE_KEY: &str = "law.oc";

/// 캐시 폴더를 직접 정하는 환경 변수와 플랫폼별 기본 위치(사용자 경로를 풀어 쓰지 않고 규칙 그대로 적는다).
pub const CACHE_DIR_ENV: [&str; 1] = [taxsift_ingest_core::config::CACHE_DIR_ENV];
pub const CACHE_DIR_DEFAULT_MACOS: &str = "~/Library/Caches/taxsift-ingest";
pub const CACHE_DIR_DEFAULT_LINUX: &str =
    "$XDG_CACHE_HOME/taxsift-ingest 또는 ~/.cache/taxsift-ingest";
pub const CACHE_DIR_DEFAULT_WINDOWS: &str = "%LOCALAPPDATA%\\taxsift-ingest";
