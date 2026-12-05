//! 국가법령정보 Open API(`law.go.kr`) 조회.
//!
//! 모든 요청은 GET이고 `OC`는 `Request::query`로만 넣는다. 응답 판정은 law-interface.md 10절 순서를 따른다.
//! 인증키를 쓰는 원천이라 응답을 캐시하지 않는다(cli-spec.md 12절). 저장하지 않으면 키가 디스크에 남을 길이 없다.

mod case;
mod text;

pub use case::{
    CaseDocument, CaseItem, CaseScope, CaseSearchResult, CaseType, PriorDecision,
    normalize_case_number, validate_case_id, validate_case_search,
};

use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::config::LawOc;
use crate::diagnostics::Diagnostics;
use crate::http::{Request, Response, Transport};
use crate::model::{CodeName, DateValue, FullTextStatus, MAX_PAGE, Pagination, Source};
use crate::{Error, FormatReason, NotFoundTarget};

/// 실제 서비스 주소.
pub const BASE_URL: &str = "https://www.law.go.kr";

/// 요청 시작 사이의 최소 간격(cli-spec.md 12절).
pub const MIN_REQUEST_INTERVAL: Duration = Duration::from_secs(2);

/// 시행본 목록의 페이지 크기(가이드 최대, 실측 100).
const VERSION_PAGE_SIZE: u64 = 100;
/// 조회 한 번이 시행본 목록에 쓰는 요청의 상한. 넘으면 일부만 보고 고르지 않고 실패한다.
/// 실측한 "상속세 및 증여세법" 목록은 223행(3쪽)이었다.
const MAX_VERSION_PAGES: u64 = 20;

/// 법령 시행본 정보. 출력 계약 7절 `law_version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawVersion {
    pub law_id: String,
    pub law_serial_no: String,
    pub law_key: Option<String>,
    pub name: String,
    pub short_name: Option<String>,
    pub law_kind: String,
    pub promulgation_date: DateValue,
    pub promulgation_no: String,
    pub effective_date: DateValue,
    pub revision_type: Option<String>,
    /// 목록 응답에만 있다. 전문·조문 응답은 `None`이다.
    pub status: Option<String>,
    pub ministry: Option<CodeName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawSearchResult {
    pub items: Vec<LawVersion>,
    pub pagination: Pagination,
}

/// 법령 하나의 시행본 목록(연혁·현행·시행예정). 출력 계약 7절 `law_version_list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawVersionList {
    /// `items`의 건수. 목록을 끝까지 받았을 때만 돌려주므로 원천의 `totalCnt`와 같다.
    pub total: usize,
    /// 원천 순서(시행일자 내림차순) 그대로다. 같은 공포본이 시행일만 다른 두 행이면 두 항목이다.
    pub items: Vec<LawVersion>,
}

/// 법령 전문. `text`는 자르지 않은 전체 본문이고, 자르는 일은 호출자가 `FullText::slice`로 한다.
/// 부칙·개정문·제개정이유는 요청한 것만 해석하고, 요청하지 않은 것은 `None`이다(#52).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LawDocument {
    pub law: LawVersion,
    pub text: String,
    pub supplementary_provisions: Option<SupplementaryProvisions>,
    pub amendment_text: Option<LawTextPart>,
    pub revision_reason: Option<LawTextPart>,
}

/// `law get`에 더해 받을 수 있는 원천 항목(#52, `--include`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LawPart {
    /// `부칙`
    SupplementaryProvisions,
    /// `개정문`
    AmendmentText,
    /// `제개정이유`
    RevisionReason,
}

/// 부칙 단위 하나(`부칙.부칙단위[]`). 출력 계약 7절.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SupplementaryProvision {
    /// `부칙키`
    pub key: String,
    pub promulgation_date: DateValue,
    /// `부칙공포번호`. 앞의 0을 지킨다.
    pub promulgation_no: String,
    /// `부칙내용`의 줄을 앞뒤 공백을 지우고 빈 줄을 뺀 뒤 `\n`으로 이은 값.
    pub text: String,
}

/// `부칙`. 원천에 부칙 단위가 없으면 `not_provided`이고 `items`는 비어 있다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SupplementaryProvisions {
    pub status: FullTextStatus,
    pub items: Vec<SupplementaryProvision>,
}

/// `개정문`, `제개정이유`. 원천에 값이 없으면 `not_provided`이고 `text`는 `None`이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawTextPart {
    pub status: FullTextStatus,
    pub text: Option<String>,
}

/// 출력 계약 7절 `article`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Article {
    pub number: u16,
    pub branch: Option<u8>,
    pub label: String,
    pub jo: String,
    pub title: Option<String>,
    pub effective_date: Option<DateValue>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawArticle {
    pub law: LawVersion,
    pub article: Article,
}

/// 조문 하나의 변경 이력(#92). 출력 계약 7절 `law_article_history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawArticleHistory {
    pub law: LawRef,
    pub article: ArticleRef,
    /// `items`의 건수.
    pub total: usize,
    pub items: Vec<ArticleChange>,
}

/// 이력 응답 최상위의 법령ID와 법령명. `name`은 원천이 준 이름이라 지금 이름이 아닐 수 있다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawRef {
    pub law_id: String,
    pub name: String,
}

/// 요청한 조문. 뜻은 `Article`의 같은 이름 필드와 같다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArticleRef {
    pub number: u16,
    pub branch: Option<u8>,
    pub label: String,
    pub jo: String,
}

/// 이력의 한 행. 응답의 `조문링크`는 키가 들어갈 수 있는 값이라 담지 않는다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArticleChange {
    /// `조문정보.조문변경일`
    pub effective_date: DateValue,
    /// `법령정보.법령일련번호`
    pub law_serial_no: String,
    /// `조문정보.변경사유`
    pub change_reason: Option<String>,
    pub promulgation_date: DateValue,
    /// 앞의 0을 지킨다.
    pub promulgation_no: String,
    pub revision_type: Option<String>,
    /// `법령정보.시행일자`. 늦춰 시행한 조문이면 `effective_date`와 다르다.
    pub law_effective_date: Option<DateValue>,
    pub law_kind: Option<String>,
    pub ministry: Option<CodeName>,
}

// ---------- 인자 검증 ----------

fn invalid(argument: &'static str, value: &str, reason: &str) -> Error {
    Error::InvalidArgument {
        argument,
        value: value.to_string(),
        reason: reason.to_string(),
    }
}

const ARTICLE_FORMS: &str =
    "허용 형식은 18, 18의2, 제18조, 제18조의2이고 조 번호는 1~9999, 가지 번호는 1~99다";

/// 숫자만으로 된 `1..=max` 범위의 정수.
fn bounded_number<T: std::str::FromStr + Into<u32> + Copy>(digits: &str, max: u32) -> Option<T> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: T = digits.parse().ok()?;
    (1..=max).contains(&value.into()).then_some(value)
}

/// `--article`을 (조 번호, 가지 번호)로 읽는다. `18`, `18의2`, `제18조`, `제18조의2`만 받는다.
pub fn parse_article(input: &str) -> Result<(u16, Option<u8>), Error> {
    let bad = || invalid("--article", input, ARTICLE_FORMS);
    let (number, branch) = if let Some(rest) = input.strip_prefix('제') {
        match rest.split_once('조') {
            Some((number, "")) => (number, None),
            Some((number, tail)) => (number, Some(tail.strip_prefix('의').ok_or_else(bad)?)),
            None => return Err(bad()),
        }
    } else {
        match input.split_once('의') {
            Some((number, branch)) => (number, Some(branch)),
            None => (input, None),
        }
    };
    let number: u16 = bounded_number(number, 9999).ok_or_else(bad)?;
    let branch = match branch {
        Some(b) => Some(bounded_number::<u8>(b, 99).ok_or_else(bad)?),
        None => None,
    };
    Ok((number, branch))
}

/// `JO` 파라미터. 조 번호 4자리와 가지 번호 2자리(law-interface.md 7절).
pub fn jo(article: u16, branch: Option<u8>) -> String {
    format!("{article:04}{:02}", branch.unwrap_or(0))
}

fn article_label(article: u16, branch: Option<u8>) -> String {
    match branch {
        Some(b) => format!("제{article}조의{b}"),
        None => format!("제{article}조"),
    }
}

/// `--law-id`가 6자리 숫자인지. 0을 뺀 값은 채운 값을 알려 주며 거절한다.
pub fn validate_law_id(law_id: &str) -> Result<(), Error> {
    if law_id.len() == 6 && law_id.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    let reason =
        if !law_id.is_empty() && law_id.len() < 6 && law_id.bytes().all(|b| b.is_ascii_digit()) {
            format!("6자리 숫자여야 한다. 앞의 0을 채운 {law_id:0>6}을(를) 쓴다")
        } else {
            "6자리 숫자여야 한다".to_string()
        };
    Err(invalid("--law-id", law_id, &reason))
}

/// `YYYY-MM-DD`가 달력에 있는 1900-01-01 이후 날짜인지 보고 `YYYYMMDD`로 돌려준다(cli-spec.md 6절).
pub fn validate_as_of(as_of: &str) -> Result<String, Error> {
    let bytes = as_of.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    let compact = as_of.replace('-', "");
    if shaped && compact.as_str() >= "19000101" && DateValue::from_source(&compact).value.is_some()
    {
        Ok(compact)
    } else {
        Err(invalid(
            "--as-of",
            as_of,
            "YYYY-MM-DD 형식의 1900-01-01 이후 실제 날짜여야 한다",
        ))
    }
}

/// `--max-chars` 상한(출력 계약 5절). 전문은 core가 아니라 호출자가 자르므로 호출자가 먼저 확인한다.
pub const MAX_CHARS_LIMIT: usize = 200_000;

/// `law get --max-chars`가 `1..=200000`인지.
pub fn validate_max_chars(max_chars: usize) -> Result<(), Error> {
    if (1..=MAX_CHARS_LIMIT).contains(&max_chars) {
        return Ok(());
    }
    Err(invalid(
        "--max-chars",
        &max_chars.to_string(),
        "1 이상 200000 이하여야 한다",
    ))
}

/// 검색어(공백만이면 안 되고 200자 이하), `--page`, `--limit` 범위.
pub fn validate_search(query: &str, page: u32, limit: u32) -> Result<(), Error> {
    if query.trim().is_empty() || query.chars().count() > 200 {
        return Err(invalid("<QUERY>", query, "1자 이상 200자 이하여야 한다"));
    }
    validate_page_limit(page, limit)
}

/// `--page`는 1 이상 1000 이하, `--limit`는 1 이상 100 이하.
fn validate_page_limit(page: u32, limit: u32) -> Result<(), Error> {
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(invalid(
            "--page",
            &page.to_string(),
            "1 이상 1000 이하여야 한다",
        ));
    }
    if !(1..=100).contains(&limit) {
        return Err(invalid(
            "--limit",
            &limit.to_string(),
            "1 이상 100 이하여야 한다",
        ));
    }
    Ok(())
}

// ---------- 원천 값 읽기 ----------

/// 비어 있지 않은 문자열 필드.
fn text_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn optional_text(value: &Value, key: &str) -> Option<String> {
    text_field(value, key).map(str::to_string)
}

fn ministry(code: Option<&str>, name: Option<String>) -> Option<CodeName> {
    code.map(|code| CodeName {
        code: code.to_string(),
        name,
    })
}

/// 목록 행 하나를 `law_version`으로. 목록에는 `법령키`가 없다.
fn search_row_version(row: &Value) -> Option<LawVersion> {
    Some(LawVersion {
        law_id: text_field(row, "법령ID")?.to_string(),
        law_serial_no: text_field(row, "법령일련번호")?.to_string(),
        law_key: None,
        name: text_field(row, "법령명한글")?.to_string(),
        short_name: optional_text(row, "법령약칭명"),
        law_kind: text_field(row, "법령구분명")?.to_string(),
        promulgation_date: DateValue::from_source(text_field(row, "공포일자")?),
        promulgation_no: text_field(row, "공포번호")?.to_string(),
        effective_date: DateValue::from_source(text_field(row, "시행일자")?),
        revision_type: optional_text(row, "제개정구분명"),
        status: text_field(row, "현행연혁코드")
            .filter(|s| ["현행", "연혁", "시행예정"].contains(s))
            .map(str::to_string),
        ministry: ministry(
            text_field(row, "소관부처코드"),
            optional_text(row, "소관부처명"),
        ),
    })
}

/// 전문·조문 응답의 `법령`을 `law_version`으로. `기본정보`에는 법령일련번호가 없어 `serial_no`를 받는다.
fn document_version(doc: &Value, serial_no: &str) -> Option<LawVersion> {
    let info = doc.get("기본정보")?;
    let ministry_object = info.get("소관부처");
    Some(LawVersion {
        law_id: text_field(info, "법령ID")?.to_string(),
        law_serial_no: serial_no.to_string(),
        law_key: text_field(doc, "법령키")
            .filter(|k| k.len() == 19 && k.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_string),
        name: text_field(info, "법령명_한글")?.to_string(),
        short_name: optional_text(info, "법령명약칭"),
        law_kind: text_field(info.get("법종구분")?, "content")?.to_string(),
        promulgation_date: DateValue::from_source(text_field(info, "공포일자")?),
        promulgation_no: text_field(info, "공포번호")?.to_string(),
        effective_date: DateValue::from_source(text_field(info, "시행일자")?),
        revision_type: optional_text(info, "제개정구분"),
        status: None,
        ministry: ministry_object
            .and_then(|m| ministry(text_field(m, "소관부처코드"), optional_text(m, "content"))),
    })
}

/// 시행본 목록의 한 행(선택에 쓰는 값만).
struct VersionRow {
    serial_no: String,
    /// `YYYYMMDD`.
    effective: String,
    /// (공포일자 `YYYYMMDD`, 공포번호). 시행일자가 같은 행 사이의 순서를 정한다(#65). 없거나 형식이 다르면 `None`.
    promulgation: Option<(String, u64)>,
}

// ---------- 응답 ----------

/// 판정을 통과한 JSON 응답. 형식 오류에 HTTP 상태와 Content-Type을 남기려고 함께 든다.
struct Body {
    value: Value,
    status: u16,
    content_type: Option<String>,
}

impl Body {
    fn unexpected(&self) -> Error {
        Error::SourceFormat {
            system: Source::Law,
            http_status: Some(self.status),
            content_type: self.content_type.clone(),
            reason: FormatReason::UnexpectedStructure,
        }
    }
}

pub struct LawClient<T: Transport> {
    transport: T,
    base_url: String,
    oc: LawOc,
    diagnostics: Option<Rc<Diagnostics>>,
}

impl<T: Transport> LawClient<T> {
    pub fn new(transport: T, base_url: impl Into<String>, oc: LawOc) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
            oc,
            diagnostics: None,
        }
    }

    /// 받은 응답의 시각을 실행의 진단에 남긴다(출력의 `retrieved_at`). 시각은 성공한 시도를 보낸 때다.
    pub fn with_diagnostics(mut self, diagnostics: Rc<Diagnostics>) -> Self {
        self.diagnostics = Some(diagnostics);
        self
    }

    /// 주입한 전송. 시험에서 요청 기록을 읽는 데 쓴다.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// 법령명 부분 일치 검색(현행 법령, 공포일 기준).
    pub fn search(&self, query: &str, page: u32, limit: u32) -> Result<LawSearchResult, Error> {
        validate_search(query, page, limit)?;
        let body = self.fetch(
            "lawSearch.do",
            &[
                ("target", "law"),
                ("query", query),
                ("display", &limit.to_string()),
                ("page", &page.to_string()),
            ],
        )?;
        let (total, rows) = search_rows(&body)?;
        let items = rows
            .iter()
            .map(|row| search_row_version(row).ok_or_else(|| body.unexpected()))
            .collect::<Result<Vec<_>, _>>()?;
        self.reject_echoed_oc(&body, &items)?;
        let returned = u32::try_from(items.len()).map_err(|_| body.unexpected())?;
        Ok(LawSearchResult {
            pagination: Pagination::new(page, limit, returned, Some(total)),
            items,
        })
    }

    /// 법령ID 하나의 시행본 목록(#53). 목록의 쪽 검증은 `version_rows`가 한다. 0건이면 없는 법령ID다.
    pub fn versions(&self, law_id: &str) -> Result<LawVersionList, Error> {
        validate_law_id(law_id)?;
        let (items, body) = self.version_rows(law_id, "1,2,3", |body, row| {
            search_row_version(row).ok_or_else(|| body.unexpected())
        })?;
        if items.is_empty() {
            return Err(Error::NotFound {
                target: NotFoundTarget::Law {
                    law_id: law_id.to_string(),
                },
            });
        }
        self.reject_echoed_oc(&body, &items)?;
        Ok(LawVersionList {
            total: items.len(),
            items,
        })
    }

    /// 법령 전문. `as_of`가 없으면 현행 시행본이다. `parts`에 든 항목(부칙·개정문·제개정이유)만
    /// 같은 응답에서 해석한다. 요청을 더 보내지 않는다(#52).
    pub fn get(
        &self,
        law_id: &str,
        as_of: Option<&str>,
        parts: &[LawPart],
    ) -> Result<LawDocument, Error> {
        validate_law_id(law_id)?;
        let as_of_compact = as_of.map(validate_as_of).transpose()?;
        match (as_of, as_of_compact) {
            (Some(as_of), Some(compact)) => {
                let (serial_no, efyd) = self.select_version(law_id, as_of, &compact)?;
                let body = self.fetch(
                    "lawService.do",
                    &[("target", "eflaw"), ("MST", &serial_no), ("efYd", &efyd)],
                )?;
                let doc = document(&body, law_id, Some(as_of))?;
                check_document(&body, doc, law_id, Some(&efyd))?;
                let law = document_version(doc, &serial_no).ok_or_else(|| body.unexpected())?;
                self.law_document(&body, doc, law, parts)
            }
            _ => {
                let body = self.fetch_current(law_id)?;
                let doc = document(&body, law_id, None)?;
                check_document(&body, doc, law_id, None)?;
                let law = self.current_version(&body, doc)?;
                self.law_document(&body, doc, law, parts)
            }
        }
    }

    /// 전문 응답의 `법령`에서 본문과 요청한 항목을 조립한다. 돌려줄 값에 인증키가 있으면 거절한다.
    fn law_document(
        &self,
        body: &Body,
        doc: &Value,
        law: LawVersion,
        parts: &[LawPart],
    ) -> Result<LawDocument, Error> {
        let units = text::units(doc).ok_or_else(|| body.unexpected())?;
        let wants = |part| parts.contains(&part);
        let document = LawDocument {
            law,
            text: text::law_text(&units),
            supplementary_provisions: wants(LawPart::SupplementaryProvisions)
                .then(|| supplementary_provisions(doc).ok_or_else(|| body.unexpected()))
                .transpose()?,
            amendment_text: wants(LawPart::AmendmentText)
                .then(|| text_part(doc, "개정문", "개정문내용").ok_or_else(|| body.unexpected()))
                .transpose()?,
            revision_reason: wants(LawPart::RevisionReason)
                .then(|| {
                    text_part(doc, "제개정이유", "제개정이유내용").ok_or_else(|| body.unexpected())
                })
                .transpose()?,
        };
        self.reject_echoed_oc(
            body,
            &(
                &document.law,
                &document.text,
                &document.supplementary_provisions,
                &document.amendment_text,
                &document.revision_reason,
            ),
        )?;
        Ok(document)
    }

    /// 조문 하나. `as_of`가 없으면 현행 전문에서 골라낸다.
    pub fn article(
        &self,
        law_id: &str,
        article: &str,
        as_of: Option<&str>,
    ) -> Result<LawArticle, Error> {
        validate_law_id(law_id)?;
        let as_of_compact = as_of.map(validate_as_of).transpose()?;
        let (number, branch) = parse_article(article)?;
        let not_found = || Error::NotFound {
            target: NotFoundTarget::Article {
                law_id: law_id.to_string(),
                article: article.to_string(),
            },
        };
        match (as_of, as_of_compact) {
            (Some(as_of), Some(compact)) => {
                let (serial_no, efyd) = self.select_version(law_id, as_of, &compact)?;
                let body = self.fetch(
                    "lawService.do",
                    &[
                        ("target", "eflaw"),
                        ("MST", &serial_no),
                        ("efYd", &efyd),
                        ("JO", &jo(number, branch)),
                    ],
                )?;
                let doc = document(&body, law_id, Some(as_of))?;
                check_document(&body, doc, law_id, Some(&efyd))?;
                if doc.get("조문").is_none() {
                    return Err(not_found());
                }
                let units = text::units(doc).ok_or_else(|| body.unexpected())?;
                // 원천이 JO를 무시하거나 다른 조문을 줄 수 있어 요청과 다시 대조한다(law-interface.md 7절).
                let unit = units
                    .into_iter()
                    .find(|u| text::is_article(u, number, branch))
                    .ok_or_else(|| body.unexpected())?;
                let law = document_version(doc, &serial_no).ok_or_else(|| body.unexpected())?;
                let result = LawArticle {
                    law,
                    article: build_article(unit, number, branch),
                };
                self.reject_echoed_oc(&body, &result)?;
                Ok(result)
            }
            _ => {
                let body = self.fetch_current(law_id)?;
                let doc = document(&body, law_id, None)?;
                check_document(&body, doc, law_id, None)?;
                if doc.get("조문").is_none() {
                    return Err(not_found());
                }
                let units = text::units(doc).ok_or_else(|| body.unexpected())?;
                let unit = units
                    .into_iter()
                    .find(|u| text::is_article(u, number, branch))
                    .ok_or_else(not_found)?;
                let law = self.current_version(&body, doc)?;
                let result = LawArticle {
                    law,
                    article: build_article(unit, number, branch),
                };
                self.reject_echoed_oc(&body, &result)?;
                Ok(result)
            }
        }
    }

    /// 조문 하나의 변경 이력(#92, `lawService.do?target=lsJoHstInf`).
    pub fn history(&self, law_id: &str, article: &str) -> Result<LawArticleHistory, Error> {
        validate_law_id(law_id)?;
        let (number, branch) = parse_article(article)?;
        let jo = jo(number, branch);
        let (mut keyed, body) = self.page_rows(
            "lawService.do",
            &[("target", "lsJoHstInf"), ("ID", law_id), ("JO", &jo)],
            "LawService",
            |body, row| {
                // ID와 JO로 걸렀는데 다른 법령이나 다른 조문의 행이 오면 원천이 요청대로 처리하지 않은 것이다.
                let same_law = text_field(&body.value["LawService"], "법령ID") == Some(law_id);
                let same_article = row.get("조문정보").and_then(|a| text_field(a, "조문번호"))
                    == Some(jo.as_str());
                if !(same_law && same_article) {
                    return Err(body.unexpected());
                }
                article_change(row).ok_or_else(|| body.unexpected())
            },
        )?;
        if keyed.is_empty() {
            return Err(self.missing_history_target(law_id, &article_label(number, branch)));
        }
        // 원천 순서는 조문변경일 순서가 아니다. 셋이 같으면 원천 순서를 지킨다(안정 정렬).
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        let items: Vec<ArticleChange> = keyed.into_iter().map(|(_, item)| item).collect();
        let service = &body.value["LawService"];
        let law = LawRef {
            law_id: text_field(service, "법령ID")
                .ok_or_else(|| body.unexpected())?
                .to_string(),
            name: text_field(service, "법령명한글")
                .ok_or_else(|| body.unexpected())?
                .to_string(),
        };
        let result = LawArticleHistory {
            law,
            article: ArticleRef {
                number,
                branch,
                label: article_label(number, branch),
                jo,
            },
            total: items.len(),
            items,
        };
        self.reject_echoed_oc(&body, &result)?;
        Ok(result)
    }

    /// 이력이 0건일 때 없는 쪽을 가린다. 없는 법령ID와 없는 조문의 이력 응답이 같아서(law-interface.md 14절)
    /// 시행본 목록을 한 행만 받아 0건이면 `law`, 있으면 `article`이다.
    fn missing_history_target(&self, law_id: &str, label: &str) -> Error {
        let body = match self.fetch(
            "lawSearch.do",
            &[
                ("target", "eflaw"),
                ("LID", law_id),
                ("nw", "1,2,3"),
                ("display", "1"),
                ("page", "1"),
            ],
        ) {
            Ok(body) => body,
            Err(error) => return error,
        };
        match search_rows(&body) {
            Ok((0, _)) => Error::NotFound {
                target: NotFoundTarget::Law {
                    law_id: law_id.to_string(),
                },
            },
            Ok((_, rows))
                if rows
                    .iter()
                    .all(|row| text_field(row, "법령ID") == Some(law_id)) =>
            {
                Error::NotFound {
                    target: NotFoundTarget::Article {
                        law_id: law_id.to_string(),
                        article: label.to_string(),
                    },
                }
            }
            Ok(_) => body.unexpected(),
            Err(error) => error,
        }
    }

    /// `params`에 `display=100&page=<N>`을 붙여 최상위 `top`의 `law` 행을 전체 건수만큼 넘기며 받는다.
    /// 서로 다른 행마다 받는 즉시 `parse`를 부르므로, 형식이 틀린 행에서 다음 요청을 보내지 않고 멈춘다.
    /// 받은 서로 다른 행이 첫 쪽의 `totalCnt`와 정확히 같을 때만 돌려준다. 빈 쪽, 같은 쪽 반복, 쪽 상한,
    /// 요청보다 많은 행, 쪽마다 다른 `totalCnt`, 전체 건수보다 많은 행은 실패다(cli-spec.md 8절).
    /// 완전히 같은 행이 두 번 오면 한 항목으로 세므로, 원천이 그 행을 건수에 넣었다면 끝까지 받지 못해 실패한다.
    /// 첫 쪽의 `totalCnt`가 0이면 빈 목록이다. 함께 돌려주는 응답은 마지막 쪽이다.
    fn page_rows<R>(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
        top: &str,
        mut parse: impl FnMut(&Body, &Value) -> Result<R, Error>,
    ) -> Result<(Vec<R>, Body), Error> {
        let mut items = Vec::new();
        let mut seen_rows = std::collections::HashSet::new();
        let mut expected_total: Option<u64> = None;
        let mut page: u64 = 1;
        loop {
            let display = VERSION_PAGE_SIZE.to_string();
            let page_text = page.to_string();
            let mut query = params.to_vec();
            query.extend([("display", display.as_str()), ("page", page_text.as_str())]);
            let body = self.fetch(endpoint, &query)?;
            let (total, rows) = collection_rows(&body, top, "law")?;
            match expected_total {
                None if total == 0 => return Ok((items, body)),
                None => expected_total = Some(total),
                Some(first) if first != total => return Err(body.unexpected()),
                Some(_) => {}
            }
            if total.div_ceil(VERSION_PAGE_SIZE) > MAX_VERSION_PAGES
                || rows.len() as u64 > VERSION_PAGE_SIZE
            {
                return Err(body.unexpected());
            }
            let before = seen_rows.len();
            for row in rows {
                if seen_rows.insert(row.to_string()) {
                    items.push(parse(&body, row)?);
                }
            }
            let seen = seen_rows.len() as u64;
            if seen > total {
                return Err(body.unexpected());
            }
            if seen == total {
                return Ok((items, body));
            }
            // 아직 남았는데 새 행이 없으면 빈 쪽이거나 같은 쪽의 반복이다.
            if seen_rows.len() == before || page >= MAX_VERSION_PAGES {
                return Err(body.unexpected());
            }
            page += 1;
        }
    }

    // ---------- 요청 ----------

    fn fetch_current(&self, law_id: &str) -> Result<Body, Error> {
        self.fetch("lawService.do", &[("target", "eflaw"), ("ID", law_id)])
    }

    /// 요청을 보내고 10절 순서로 판정한다. 인증키는 `OC` query로만 넣는다.
    fn fetch(&self, endpoint: &str, params: &[(&str, &str)]) -> Result<Body, Error> {
        let mut request = Request::get(format!(
            "{}/DRF/{endpoint}",
            self.base_url.trim_end_matches('/')
        ))
        .query("OC", self.oc.expose());
        for (key, value) in params {
            request = request.query(*key, *value);
        }
        request = request.query("type", "JSON");
        let response = self
            .transport
            .send(&request)
            .map_err(|reason| Error::Network {
                system: Source::Law,
                reason,
            })?;
        if let Some(diagnostics) = &self.diagnostics
            && let Some(sent_at) = diagnostics.last_sent_ms()
        {
            diagnostics.record_fetch_time(sent_at);
        }
        self.judge(&response)
    }

    fn judge(&self, response: &Response) -> Result<Body, Error> {
        // 원천이 헤더에 인증키를 되돌려 보내도 오류에 남기지 않는다.
        let content_type = response.content_type.clone().filter(|ct| !self.leaks(ct));
        let format_error = |reason| Error::SourceFormat {
            system: Source::Law,
            http_status: Some(response.status),
            content_type: content_type.clone(),
            reason,
        };
        if !(200..300).contains(&response.status) {
            return Err(format_error(FormatReason::HttpStatus));
        }
        let value: Value = response
            .is_json()
            .then(|| serde_json::from_slice(&response.body).ok())
            .flatten()
            .ok_or_else(|| format_error(FormatReason::NotJson))?;
        if let Some(result) = value.get("result") {
            // 판정은 원문으로 하고, 오류에 남길 값에 인증키가 있으면 대체 문구 없이 비운다.
            // 대체 문구도 인증키와 겹칠 수 있기 때문이다.
            let raw_result = result.as_str().unwrap_or_default();
            let is_auth = raw_result.contains("사용자 정보 검증에 실패");
            let source_result = if self.leaks(raw_result) {
                String::new()
            } else {
                raw_result.to_string()
            };
            let source_message = value
                .get("msg")
                .and_then(Value::as_str)
                .filter(|m| !self.leaks(m))
                .map(str::to_string);
            return Err(if is_auth {
                Error::SourceAuth {
                    source_result,
                    source_message,
                }
            } else {
                Error::SourceError {
                    system: Source::Law,
                    source_message,
                }
            });
        }
        Ok(Body {
            value,
            status: response.status,
            content_type,
        })
    }

    /// 문자열에 인증키가 들어 있는지. 원천이 키를 되돌려 보낸 경우를 잡는다(law-interface.md 3절).
    fn leaks(&self, text: &str) -> bool {
        text_leaks(text, self.oc.expose())
    }

    /// 돌려줄 값에 인증키가 들어 있으면 고쳐 쓰지 않고 거절한다. 법령 문구를 바꾸면 변조가 된다(law-interface.md 2절).
    /// 직렬화한 문자열이 아니라 문자열 값 하나하나를 본다. 이스케이프와 필드 이름에 영향받지 않는다.
    fn reject_echoed_oc<V: Serialize>(&self, body: &Body, value: &V) -> Result<(), Error> {
        let value = serde_json::to_value(value).map_err(|_| body.unexpected())?;
        if self.any_string_leaks(&value) {
            return Err(body.unexpected());
        }
        Ok(())
    }

    fn any_string_leaks(&self, value: &Value) -> bool {
        match value {
            Value::String(s) => self.leaks(s),
            Value::Array(items) => items.iter().any(|v| self.any_string_leaks(v)),
            Value::Object(map) => map.values().any(|v| self.any_string_leaks(v)),
            _ => false,
        }
    }

    // ---------- 시행본 ----------

    /// 현행 전문 응답의 법령일련번호. `기본정보`에 없어서 현행 시행본 목록(`nw=3`)에서 시행일자가 같은 행을 찾는다.
    fn current_version(&self, body: &Body, doc: &Value) -> Result<LawVersion, Error> {
        let version = document_version(doc, "").ok_or_else(|| body.unexpected())?;
        let (rows, _) = self.version_rows(&version.law_id, "3", |body, row| {
            self.version_row(body, row)
        })?;
        let row = rows
            .iter()
            .find(|row| row.effective == version.effective_date.raw)
            .ok_or_else(|| body.unexpected())?;
        Ok(LawVersion {
            law_serial_no: row.serial_no.clone(),
            ..version
        })
    }

    /// 기준일 이하 시행일자 가운데 가장 늦은 시행본의 (법령일련번호, 시행일자).
    /// 그 시행일자의 행이 여럿이면 공포일자, 다음으로 공포번호가 가장 늦은 행을 고른다(#65).
    /// 둘 중 하나라도 없거나 둘 다 같은 행이 있으면 목록의 순서로 고르지 않고 실패한다.
    /// 목록은 법령ID로 받으므로 현행 전문을 먼저 읽지 않는다(#69). 목록이 0건이면 없는 법령ID다.
    fn select_version(
        &self,
        law_id: &str,
        as_of: &str,
        as_of_compact: &str,
    ) -> Result<(String, String), Error> {
        let (rows, body) =
            self.version_rows(law_id, "1,2,3", |body, row| self.version_row(body, row))?;
        if rows.is_empty() {
            return Err(Error::NotFound {
                target: NotFoundTarget::Law {
                    law_id: law_id.to_string(),
                },
            });
        }
        let Some(effective) = rows
            .iter()
            .map(|row| row.effective.as_str())
            .filter(|effective| *effective <= as_of_compact)
            .max()
        else {
            return Err(Error::NotFound {
                target: NotFoundTarget::Version {
                    law_id: law_id.to_string(),
                    as_of: as_of.to_string(),
                },
            });
        };
        let same: Vec<&VersionRow> = rows
            .iter()
            .filter(|row| row.effective == effective)
            .collect();
        let best = match same.as_slice() {
            [only] => *only,
            _ => {
                let mut keyed = same
                    .iter()
                    .map(|row| row.promulgation.as_ref().map(|key| (key, *row)))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| body.unexpected())?;
                keyed.sort_by(|a, b| b.0.cmp(a.0));
                match keyed.as_slice() {
                    [(latest, row), (next, _), ..] if latest != next => *row,
                    _ => return Err(body.unexpected()),
                }
            }
        };
        Ok((best.serial_no.clone(), best.effective.clone()))
    }

    /// `law_id`의 시행본 목록(`lawSearch.do?target=eflaw&LID=&nw=&sort=efdes`)을 전체 건수만큼 넘기며 받는다(#53, #69).
    /// 서로 다른 행마다 받는 즉시 `parse`를 부르므로, 형식이 틀리거나 인증키가 든 행에서 다음 요청을 보내지 않고 멈춘다.
    /// 받은 서로 다른 행이 첫 쪽의 `totalCnt`와 정확히 같을 때만 돌려준다. 빈 쪽, 같은 쪽 반복, 쪽 상한,
    /// 요청보다 많은 행, 쪽마다 다른 `totalCnt`, 전체 건수보다 많은 행, 다른 법령의 행은 실패다.
    /// 완전히 같은 행이 두 번 오면 한 항목으로 세므로, 원천이 그 행을 건수에 넣었다면 끝까지 받지 못해 실패한다.
    /// 첫 쪽의 `totalCnt`가 0이면 빈 목록이다. 함께 돌려주는 응답은 마지막 쪽이다(호출한 쪽이 형식 오류를 만들 때 쓴다).
    fn version_rows<R>(
        &self,
        law_id: &str,
        nw: &str,
        mut parse: impl FnMut(&Body, &Value) -> Result<R, Error>,
    ) -> Result<(Vec<R>, Body), Error> {
        let mut items = Vec::new();
        let mut seen_rows = std::collections::HashSet::new();
        let mut expected_total: Option<u64> = None;
        let mut page: u64 = 1;
        loop {
            let body = self.fetch(
                "lawSearch.do",
                &[
                    ("target", "eflaw"),
                    ("LID", law_id),
                    ("nw", nw),
                    ("sort", "efdes"),
                    ("display", &VERSION_PAGE_SIZE.to_string()),
                    ("page", &page.to_string()),
                ],
            )?;
            let (total, rows) = search_rows(&body)?;
            match expected_total {
                None if total == 0 => return Ok((items, body)),
                None => expected_total = Some(total),
                Some(first) if first != total => return Err(body.unexpected()),
                Some(_) => {}
            }
            if total.div_ceil(VERSION_PAGE_SIZE) > MAX_VERSION_PAGES
                || rows.len() as u64 > VERSION_PAGE_SIZE
            {
                return Err(body.unexpected());
            }
            let before = seen_rows.len();
            for row in rows {
                // LID로 걸렀는데 다른 법령의 행이 오면 원천이 요청대로 처리하지 않은 것이다.
                if text_field(row, "법령ID") != Some(law_id) {
                    return Err(body.unexpected());
                }
                if seen_rows.insert(row.to_string()) {
                    items.push(parse(&body, row)?);
                }
            }
            let seen = seen_rows.len() as u64;
            if seen > total {
                return Err(body.unexpected());
            }
            if seen == total {
                return Ok((items, body));
            }
            // 아직 남았는데 새 행이 없으면 빈 쪽이거나 같은 쪽의 반복이다.
            if seen_rows.len() == before || page >= MAX_VERSION_PAGES {
                return Err(body.unexpected());
            }
            page += 1;
        }
    }

    /// 시행본 목록 행에서 시행본 선택에 쓰는 값만 읽는다. 시행일자와 일련번호는 다음 요청의 `efYd`·`MST`로 쓰므로
    /// 형식과 인증키 포함 여부를 본다. 숫자로만 된 인증키가 되돌아와도 요청에 실리지 않는다.
    fn version_row(&self, body: &Body, row: &Value) -> Result<VersionRow, Error> {
        let effective = text_field(row, "시행일자")
            .filter(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
            .filter(|d| !self.leaks(d))
            .ok_or_else(|| body.unexpected())?;
        let serial_no = text_field(row, "법령일련번호")
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .filter(|s| !self.leaks(s))
            .ok_or_else(|| body.unexpected())?;
        // 공포일자와 공포번호는 시행일자가 같은 행 사이의 순서에만 쓴다. 없으면 그때 실패한다.
        let promulgation = text_field(row, "공포일자")
            .filter(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
            .zip(
                text_field(row, "공포번호")
                    .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|n| n.parse::<u64>().ok()),
            )
            .map(|(date, number)| (date.to_string(), number));
        Ok(VersionRow {
            serial_no: serial_no.to_string(),
            effective: effective.to_string(),
            promulgation,
        })
    }
}

/// 퍼센트 인코딩을 여러 겹(`%252D`) 쓴 값을 몇 번까지 푸는지. 그래도 더 풀리면 키가 숨어 있을 수 있는 값으로 본다.
const MAX_DECODE_ROUNDS: usize = 4;

/// 문자열에 인증키가 들어 있는지. 그대로 든 경우와 퍼센트 인코딩(대소문자 모두, `+`는 공백, 여러 겹)으로
/// 든 경우를 본다. `MAX_DECODE_ROUNDS`번 풀어도 아직 더 풀리는 값은 끝까지 확인하지 못했으므로
/// 들어 있는 것으로 본다(오류에 남기지 않고 결과로 돌려주지 않는다).
/// JSON의 `\uXXXX` 이스케이프는 값을 해석할 때 이미 풀리므로 해석한 문자열에 이 함수를 쓴다.
pub(crate) fn text_leaks(text: &str, secret: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    [text.to_string(), text.replace('+', " ")]
        .into_iter()
        .any(|mut form| {
            for _ in 0..MAX_DECODE_ROUNDS {
                if form.contains(secret) {
                    return true;
                }
                let decoded = percent_decode(&form);
                if decoded == form {
                    return false;
                }
                form = decoded;
            }
            form.contains(secret) || percent_decode(&form) != form
        })
}

/// 퍼센트 인코딩을 푼다(`%2D`, `%2d` 모두). 잘못된 시퀀스는 그대로 둔다.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `LawSearch`의 전체 건수와 행. `law`는 배열, 객체 하나, 없음(0건) 중 하나다.
fn search_rows(body: &Body) -> Result<(u64, Vec<&Value>), Error> {
    collection_rows(body, "LawSearch", "law")
}

/// 최상위 `top`(`LawSearch`, `PrecSearch`, `DetcSearch`)의 전체 건수와 `row_key` 행.
/// 행은 배열, 객체 하나, 없음(`totalCnt`가 0) 중 하나다.
fn collection_rows<'a>(
    body: &'a Body,
    top: &str,
    row_key: &str,
) -> Result<(u64, Vec<&'a Value>), Error> {
    let search = body.value.get(top).ok_or_else(|| body.unexpected())?;
    let total: u64 = text_field(search, "totalCnt")
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| body.unexpected())?;
    let rows: Vec<&Value> = match search.get(row_key) {
        Some(Value::Array(rows)) => rows.iter().collect(),
        Some(row @ Value::Object(_)) => vec![row],
        None if total == 0 => Vec::new(),
        _ => return Err(body.unexpected()),
    };
    Ok((total, rows))
}

/// `부칙.부칙단위`(배열 또는 객체 하나)를 원천 순서대로 해석한다(#52). 요청했을 때만 부른다.
/// `부칙`이나 `부칙단위`가 없거나 `null`이면, 또는 단위가 하나도 없으면 `not_provided`다.
/// 형식이 다르면(객체가 아닌 `부칙`, 배열·객체가 아닌 `부칙단위`, 필드가 빠진 단위) `None`(구조 오류)이다.
fn supplementary_provisions(doc: &Value) -> Option<SupplementaryProvisions> {
    let units: Vec<&Value> = match doc.get("부칙") {
        None | Some(Value::Null) => Vec::new(),
        Some(section) => match section.as_object()?.get("부칙단위") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(units)) => units.iter().collect(),
            Some(unit @ Value::Object(_)) => vec![unit],
            Some(_) => return None,
        },
    };
    let items = units
        .into_iter()
        .map(supplementary_provision)
        .collect::<Option<Vec<_>>>()?;
    let status = if items.is_empty() {
        FullTextStatus::NotProvided
    } else {
        FullTextStatus::Provided
    };
    Some(SupplementaryProvisions { status, items })
}

/// 부칙 단위 하나. 부칙키·공포일자·공포번호는 비어 있지 않은 문자열이어야 하고, 부칙내용은 줄 값이어야 한다.
fn supplementary_provision(unit: &Value) -> Option<SupplementaryProvision> {
    Some(SupplementaryProvision {
        key: text_field(unit, "부칙키")?.to_string(),
        promulgation_date: DateValue::from_source(text_field(unit, "부칙공포일자")?),
        promulgation_no: text_field(unit, "부칙공포번호")?.to_string(),
        text: text::joined_lines(unit.get("부칙내용")?)?,
    })
}

/// `개정문.개정문내용`이나 `제개정이유.제개정이유내용`(#52). 요청했을 때만 부른다.
/// 항목이나 내용이 없거나 `null`이면, 또는 빈 줄만 있으면 `not_provided`다.
/// 형식이 다르면(객체가 아닌 항목, 문자열·배열이 아닌 줄) `None`(구조 오류)이다.
fn text_part(doc: &Value, section: &str, key: &str) -> Option<LawTextPart> {
    let text = match doc.get(section) {
        None | Some(Value::Null) => None,
        Some(section) => match section.as_object()?.get(key) {
            None | Some(Value::Null) => None,
            Some(lines) => Some(text::joined_lines(lines)?).filter(|text| !text.is_empty()),
        },
    };
    let status = match text {
        Some(_) => FullTextStatus::Provided,
        None => FullTextStatus::NotProvided,
    };
    Some(LawTextPart { status, text })
}

/// 전문·조문 응답에서 `법령`을 꺼낸다. 없는 법령(`Law`)과 빈 객체(시행본 없음)는 `not_found`다.
fn document<'a>(body: &'a Body, law_id: &str, as_of: Option<&str>) -> Result<&'a Value, Error> {
    let object = body.value.as_object().ok_or_else(|| body.unexpected())?;
    if let Some(doc) = object.get("법령") {
        return Ok(doc);
    }
    if object.contains_key("Law") {
        return Err(Error::NotFound {
            target: NotFoundTarget::Law {
                law_id: law_id.to_string(),
            },
        });
    }
    match as_of {
        Some(as_of) if object.is_empty() => Err(Error::NotFound {
            target: NotFoundTarget::Version {
                law_id: law_id.to_string(),
                as_of: as_of.to_string(),
            },
        }),
        _ => Err(body.unexpected()),
    }
}

fn build_article(unit: &Value, number: u16, branch: Option<u8>) -> Article {
    Article {
        number,
        branch,
        label: article_label(number, branch),
        jo: jo(number, branch),
        title: optional_text(unit, "조문제목"),
        effective_date: text_field(unit, "조문시행일자").map(DateValue::from_source),
        text: text::unit_text(unit),
    }
}

/// 달력에 있는 `YYYYMMDD`인지.
fn is_compact_date(text: &str) -> bool {
    text.len() == 8
        && text.bytes().all(|b| b.is_ascii_digit())
        && DateValue::from_source(text).value.is_some()
}

/// 정렬 키: (조문변경일, 공포일자, 공포번호의 수).
type ChangeOrder = (String, String, u64);

/// 이력 행 하나(`조문정보`, `법령정보`)와 정렬 키. 공포번호는 숫자로 비교하므로 숫자가 아니면 `None`이다.
fn article_change(row: &Value) -> Option<(ChangeOrder, ArticleChange)> {
    let article = row.get("조문정보")?;
    let law = row.get("법령정보")?;
    let effective = text_field(article, "조문변경일").filter(|d| is_compact_date(d))?;
    let promulgation_date = text_field(law, "공포일자").filter(|d| is_compact_date(d))?;
    let promulgation_no = text_field(law, "공포번호")?;
    let number = promulgation_no
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| promulgation_no.parse::<u64>().ok())??;
    let serial_no =
        text_field(law, "법령일련번호").filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?;
    let order = (effective.to_string(), promulgation_date.to_string(), number);
    let change = ArticleChange {
        effective_date: DateValue::from_source(effective),
        law_serial_no: serial_no.to_string(),
        change_reason: optional_text(article, "변경사유"),
        promulgation_date: DateValue::from_source(promulgation_date),
        promulgation_no: promulgation_no.to_string(),
        revision_type: optional_text(law, "제개정구분명"),
        law_effective_date: text_field(law, "시행일자").map(DateValue::from_source),
        law_kind: optional_text(law, "법령구분명"),
        ministry: ministry(
            text_field(law, "소관부처코드"),
            optional_text(law, "소관부처명"),
        ),
    };
    Some((order, change))
}

/// 받은 전문·조문이 요청한 법령이고, 시행본을 골랐다면 그 시행일의 것인지 대조한다.
/// 원천이 다른 시행본을 돌려주면 일련번호와 본문·시행일이 어긋난 결과가 되므로 거절한다.
fn check_document(
    body: &Body,
    doc: &Value,
    law_id: &str,
    effective: Option<&str>,
) -> Result<(), Error> {
    let info = doc.get("기본정보").ok_or_else(|| body.unexpected())?;
    if text_field(info, "법령ID") != Some(law_id) {
        return Err(body.unexpected());
    }
    if let Some(effective) = effective
        && text_field(info, "시행일자") != Some(effective)
    {
        return Err(body.unexpected());
    }
    Ok(())
}
