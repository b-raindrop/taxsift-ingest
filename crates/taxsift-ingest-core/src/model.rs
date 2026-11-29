//! 원천 모듈이 함께 쓰는 출력 모델. 필드 이름은 docs/architecture/output-contract.md와 같다.

use serde::Serialize;

use crate::Error;

/// 원천 시스템. 출력 계약의 `source` 값.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Source {
    #[serde(rename = "taxlaw.nts.go.kr")]
    Nts,
    #[serde(rename = "law.go.kr")]
    Law,
    /// 열린국회정보 Open API(#74).
    #[serde(rename = "open.assembly.go.kr")]
    Assembly,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Nts => "taxlaw.nts.go.kr",
            Source::Law => "law.go.kr",
            Source::Assembly => "open.assembly.go.kr",
        }
    }
}

/// 날짜. `value`는 `YYYY-MM-DD`이고, 원천 값을 해석하지 못하면 `None`이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DateValue {
    pub value: Option<String>,
    pub raw: String,
}

impl DateValue {
    /// `YYYYMMDD` 또는 `YYYYMMDDhhmmss` 원천 값을 날짜로 읽는다.
    pub fn from_source(raw: &str) -> Self {
        let value = match raw.len() {
            8 | 14 => iso_date(raw),
            _ => None,
        };
        Self {
            value,
            raw: raw.to_string(),
        }
    }

    /// 열린국회정보의 `YYYY-MM-DD` 원천 값을 날짜로 읽는다(#74). 다른 원천의 `from_source`는 이 형식을 받지 않는다.
    pub fn from_dashed(raw: &str) -> Self {
        let bytes = raw.as_bytes();
        let value = (raw.len() == 10 && raw.is_ascii() && bytes[4] == b'-' && bytes[7] == b'-')
            .then(|| iso_date(&[&raw[..4], &raw[5..7], &raw[8..]].concat()))
            .flatten();
        Self {
            value,
            raw: raw.to_string(),
        }
    }
}

/// 시간대 없는 원천 시각. `value`는 `YYYY-MM-DDThh:mm:ss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalDateTime {
    pub value: Option<String>,
    pub raw: String,
}

impl LocalDateTime {
    /// `YYYYMMDDhhmmss` 원천 값을 읽는다.
    pub fn from_source(raw: &str) -> Self {
        let value = (raw.len() == 14)
            .then(|| iso_date(raw))
            .flatten()
            .and_then(|date| iso_time(&raw[8..]).map(|time| format!("{date}T{time}")));
        Self {
            value,
            raw: raw.to_string(),
        }
    }
}

/// 앞 8자리 `YYYYMMDD`가 달력에 있는 날짜이면 `YYYY-MM-DD`. 나머지 자리도 숫자여야 한다.
fn iso_date(raw: &str) -> Option<String> {
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: u32 = raw[0..4].parse().ok()?;
    let month: u32 = raw[4..6].parse().ok()?;
    let day: u32 = raw[6..8].parse().ok()?;
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days_in_month)
        .contains(&day)
        .then(|| format!("{}-{}-{}", &raw[0..4], &raw[4..6], &raw[6..8]))
}

/// `hhmmss`가 올바른 시각이면 `hh:mm:ss`.
fn iso_time(raw: &str) -> Option<String> {
    let hour: u32 = raw[0..2].parse().ok()?;
    let minute: u32 = raw[2..4].parse().ok()?;
    let second: u32 = raw[4..6].parse().ok()?;
    (hour < 24 && minute < 60 && second < 60)
        .then(|| format!("{}:{}:{}", &raw[0..2], &raw[2..4], &raw[4..6]))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeName {
    pub code: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FullTextStatus {
    Provided,
    NotProvided,
}

/// 본문과 이어 읽기 정보. 출력 계약 5절.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FullText {
    pub status: FullTextStatus,
    pub format: &'static str,
    pub text: Option<String>,
    pub offset: usize,
    pub returned_chars: usize,
    pub total_chars: Option<usize>,
    pub truncated: bool,
    pub next_offset: Option<usize>,
}

impl FullText {
    /// 본문 `text`에서 `offset`글자부터 최대 `max_chars`글자를 잘라 낸다. 글자는 Unicode 문자 단위다.
    /// `text`가 `None`이면 본문 미제공이다. 0보다 큰 `offset`이 전체 글자 수 이상이면 `InvalidArgument`.
    pub fn slice(text: Option<&str>, offset: usize, max_chars: usize) -> Result<Self, Error> {
        let total = text.map(|t| t.chars().count());
        if offset > 0 && offset >= total.unwrap_or(0) {
            return Err(Error::InvalidArgument {
                argument: "--offset",
                value: offset.to_string(),
                reason: match total {
                    Some(total) => format!("본문은 {total}자다"),
                    None => "원천이 본문을 주지 않았다".to_string(),
                },
            });
        }
        let Some(text) = text else {
            return Ok(Self {
                status: FullTextStatus::NotProvided,
                format: "text",
                text: None,
                offset: 0,
                returned_chars: 0,
                total_chars: None,
                truncated: false,
                next_offset: None,
            });
        };
        let total = text.chars().count();
        let part: String = text.chars().skip(offset).take(max_chars).collect();
        let returned = part.chars().count();
        let end = offset + returned;
        Ok(Self {
            status: FullTextStatus::Provided,
            format: "text",
            text: Some(part),
            offset,
            returned_chars: returned,
            total_chars: Some(total),
            truncated: end < total,
            next_offset: (end < total).then_some(end),
        })
    }
}

/// 검색 페이지 정보. 출력 계약 6절.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pagination {
    pub page: u32,
    pub limit: u32,
    pub returned: u32,
    pub total: Option<u64>,
    pub has_more: Option<bool>,
    pub next_page: Option<u32>,
}

/// `--page`의 최댓값(cli-spec.md 5절, 8절).
pub const MAX_PAGE: u32 = 1000;

impl Pagination {
    pub fn new(page: u32, limit: u32, returned: u32, total: Option<u64>) -> Self {
        let has_more = match total {
            Some(total) => Some(u64::from(page) * u64::from(limit) < total),
            None if returned < limit => Some(false),
            None => None,
        };
        let next_page = (has_more != Some(false) && page < MAX_PAGE).then_some(page + 1);
        Self {
            page,
            limit,
            returned,
            total,
            has_more,
            next_page,
        }
    }
}
