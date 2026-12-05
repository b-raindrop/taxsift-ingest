//! clap 정의에 없는 명세: 오류 코드표, 인자의 최솟값·최댓값, 출처와 제약.
//! `capabilities`와 실행 경로의 `invalid_argument` 판정이 모두 이 표를 읽어 서로 어긋나지 않는다.

use taxsift_ingest_core::{assembly, nts};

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

/// 인자의 (최솟값, 최댓값). 문자열 인자는 글자 수다.
pub fn limits(command: &str, arg: &str) -> (Option<i64>, Option<i64>) {
    match arg {
        "QUERY" | "<QUERY>" => (Some(1), Some(200)),
        "--exclude" => (Some(1), i64::try_from(nts::MAX_EXCLUDE_CHARS).ok()),
        "--page" => (Some(1), Some(1000)),
        "--limit"
            if matches!(
                command,
                "law search" | "case search" | "bill search" | "admrule search"
            ) =>
        {
            (Some(1), Some(100))
        }
        "--assembly" => (
            Some(i64::from(assembly::MIN_ASSEMBLY)),
            Some(i64::from(assembly::MAX_ASSEMBLY)),
        ),
        "--limit" => (Some(1), Some(50)),
        "--max-chars" => (Some(1), Some(200_000)),
        "--offset" | "--related-offset" => (Some(0), None),
        "--related-limit" => (Some(1), i64::try_from(nts::MAX_RELATED_LIMIT).ok()),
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
        c if c.starts_with("admrule ") => Some("taxlaw.nts.go.kr"),
        c if c.starts_with("law ") || c.starts_with("case ") => Some("law.go.kr"),
        c if c.starts_with("bill ") => Some("open.assembly.go.kr"),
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
            "--include is repeatable: duplicates removed; requested parts come whole from the same response, not limited by --max-chars or --offset",
            "not cached; --no-cache is not accepted",
        ],
        "law versions" => &[
            "requires LAW_OC",
            "--law-id is 6 digits with leading zeros",
            "not cached; --no-cache is not accepted",
        ],
        "law history" => &[
            "requires LAW_OC",
            "--law-id is 6 digits with leading zeros",
            "--article accepts 18, 18의2, 제18조, 제18조의2",
            "not cached; --no-cache is not accepted",
        ],
        "law delegation" => &[
            "requires LAW_OC",
            "--law-id is the 6-digit id of a statute (법률); a decree or rule id is rejected after the response",
            "current law only: the source compares current versions, so there is no --as-of",
            "--article accepts 18, 18의2, 제18조, 제18조의2; without it every article is returned",
            "sub-law ids come from one current-law name search per sub-law name; law_id is null unless exactly one name matches",
            "--include is repeatable: duplicates removed; admin-rules adds one source read (the citation comparison) and is skipped when no comparison exists",
            "not cached; --no-cache is not accepted",
        ],
        "law article" => &[
            "requires LAW_OC",
            "--article accepts 18, 18의2, 제18조, 제18조의2",
            "not cached; --no-cache is not accepted",
        ],
        "case search" => &[
            "requires LAW_OC",
            "--type is court (data source 대법원, lower courts included) or constitutional",
            "--scope name searches case names, body searches the full text",
            "not cached; --no-cache is not accepted",
        ],
        "case get" => &[
            "requires LAW_OC",
            "exactly one of --id or --number",
            "--number is the case number without court name (2021두55364); whitespace is removed before matching",
            "--number reads the list first, then the body (2 source reads)",
            "not cached; --no-cache is not accepted",
        ],
        "bill search" => &[
            "requires TAXSIFT_INGEST_ASSEMBLY_KEY (or assembly.key in the config file)",
            "--assembly is the National Assembly term (17 to 22)",
            "the query matches part of the bill name; bills of other laws whose names contain it may appear",
            "--result passed matches both passed-original and passed-amended",
            "not cached; --no-cache is not accepted",
        ],
        "bill get" => &[
            "requires TAXSIFT_INGEST_ASSEMBLY_KEY (or assembly.key in the config file)",
            "--id is the bill id from bill search (PRC_, ARC_ or GOV_ followed by 30 letters and digits)",
            "reads the receipt and the integrated bill detail (2 source reads); each --include adds at least 1 read",
            "--include is repeatable: duplicates removed",
            "not cached; --no-cache is not accepted",
        ],
        "admrule search" => &[
            "--type is notice (고시) or directive (훈령); it is required",
            "the query matches part of the rule name",
            "results keep the source order (latest issue date first)",
        ],
        "admrule get" => &[
            "--type must match the type of --id; an id of the other type is reported as not_found",
            "--id is the id from admrule search; --version is a version id from the versions of a previous get",
            "without --version the version with the latest issue date is read (not necessarily in force)",
            "reads the version history and the version detail (2 source reads)",
            "rules with attachments only return full_text.status not_provided and file_id; attachments are not downloaded",
        ],
        "cache clear" | "capabilities" => &["json output only", "--no-cache is not accepted"],
        _ => &[],
    }
}

/// 인증키를 읽는 위치(키 값과 설정 여부는 넣지 않는다).
pub const LAW_OC_ENV: [&str; 2] = ["TAXSIFT_INGEST_LAW_OC", "LAW_OC"];
pub const LAW_OC_FILE: &str = "~/.config/taxsift-ingest/config.json";
pub const LAW_OC_FILE_KEY: &str = "law.oc";

/// 열린국회정보 인증키를 읽는 위치(키 값과 설정 여부는 넣지 않는다).
pub const ASSEMBLY_KEY_ENV: [&str; 1] = [taxsift_ingest_core::config::ASSEMBLY_KEY_ENV];
pub const ASSEMBLY_KEY_FILE: &str = "~/.config/taxsift-ingest/config.json";
pub const ASSEMBLY_KEY_FILE_KEY: &str = "assembly.key";

/// 캐시 폴더를 직접 정하는 환경 변수와 플랫폼별 기본 위치(사용자 경로를 풀어 쓰지 않고 규칙 그대로 적는다).
pub const CACHE_DIR_ENV: [&str; 1] = [taxsift_ingest_core::config::CACHE_DIR_ENV];
pub const CACHE_DIR_DEFAULT_MACOS: &str = "~/Library/Caches/taxsift-ingest";
pub const CACHE_DIR_DEFAULT_LINUX: &str =
    "$XDG_CACHE_HOME/taxsift-ingest 또는 ~/.cache/taxsift-ingest";
pub const CACHE_DIR_DEFAULT_WINDOWS: &str = "%LOCALAPPDATA%\\taxsift-ingest";
