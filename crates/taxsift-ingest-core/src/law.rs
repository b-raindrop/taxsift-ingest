//! 국가법령정보 Open API(`law.go.kr`) 조회.
//!
//! 모든 요청은 GET이고 `OC`는 `Request::query`로만 넣는다. 응답 판정은 law-interface.md 10절 순서를 따른다.

mod text;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::cache::{ClientCache, Lookup, Pending, cache_key, canonical_query, text_leaks};
use crate::config::LawOc;
use crate::http::{Request, Response, Transport};
use crate::model::{CodeName, DateValue, MAX_PAGE, Pagination, Source};
use crate::{Error, FormatReason, NotFoundTarget};

/// 실제 서비스 주소.
pub const BASE_URL: &str = "https://www.law.go.kr";

/// 요청 시작 사이의 최소 간격(cli-spec.md 12절).
pub const MIN_REQUEST_INTERVAL: Duration = Duration::from_secs(2);

/// 시행본 목록의 페이지 크기(가이드 최대, 실측 100).
const VERSION_PAGE_SIZE: u64 = 100;
/// 법령 검색(`lawSearch.do`의 `target=law`) 응답을 캐시에 두는 시간: 1시간.
const SEARCH_TTL_MS: i64 = 60 * 60 * 1000;
/// 그 밖의 법령 조회(현행 전문·조문, 시행본 목록, 특정 시행본)를 캐시에 두는 시간: 1일.
const READ_TTL_MS: i64 = 24 * 60 * 60 * 1000;

fn ttl_ms(endpoint: &str, params: &[(&str, &str)]) -> i64 {
    if endpoint == "lawSearch.do" && params.contains(&("target", "law")) {
        SEARCH_TTL_MS
    } else {
        READ_TTL_MS
    }
}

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

/// 법령 전문. `text`는 자르지 않은 전체 본문이고, 자르는 일은 호출자가 `FullText::slice`로 한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LawDocument {
    pub law: LawVersion,
    pub text: String,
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
}

// ---------- 응답 ----------

/// 판정을 통과한 JSON 응답. 형식 오류에 HTTP 상태와 Content-Type을 남기려고 함께 든다.
struct Body {
    value: Value,
    status: u16,
    content_type: Option<String>,
    /// 해석을 끝까지 마친 뒤에만 저장할 응답.
    pending: Cell<Pending>,
}

impl Body {
    /// 이 응답을 쓴 해석이 성공했다. 저장을 미뤄 둔 응답이 있으면 저장한다.
    fn commit(&self) {
        self.pending.take().commit();
    }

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
    cache: Option<Rc<ClientCache>>,
}

impl<T: Transport> LawClient<T> {
    pub fn new(transport: T, base_url: impl Into<String>, oc: LawOc) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
            oc,
            cache: None,
        }
    }

    /// 읽기 전에 캐시를 본다. 주지 않으면 매번 원천에 요청한다.
    pub fn with_cache(mut self, cache: Rc<ClientCache>) -> Self {
        self.cache = Some(cache);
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

    /// 법령 전문. `as_of`가 없으면 현행 시행본이다.
    pub fn get(&self, law_id: &str, as_of: Option<&str>) -> Result<LawDocument, Error> {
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
                let units = text::units(doc).ok_or_else(|| body.unexpected())?;
                let document = LawDocument {
                    law,
                    text: text::law_text(&units),
                };
                self.reject_echoed_oc(&body, &(&document.law, &document.text))?;
                Ok(document)
            }
            _ => {
                let body = self.fetch_current(law_id)?;
                let doc = document(&body, law_id, None)?;
                check_document(&body, doc, law_id, None)?;
                let units = text::units(doc).ok_or_else(|| body.unexpected())?;
                let law = self.current_version(&body, doc)?;
                let document = LawDocument {
                    law,
                    text: text::law_text(&units),
                };
                self.reject_echoed_oc(&body, &(&document.law, &document.text))?;
                Ok(document)
            }
        }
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

    // ---------- 요청 ----------

    fn fetch_current(&self, law_id: &str) -> Result<Body, Error> {
        self.fetch("lawService.do", &[("target", "eflaw"), ("ID", law_id)])
    }

    /// 요청을 보내고 10절 순서로 판정한다. 인증키는 `OC` query로만 넣는다.
    /// 캐시가 있으면 먼저 보고, 캐시에서 읽은 본문도 같은 판정을 다시 거친다.
    /// 새로 받은 응답은 저장을 미뤄 `Body::pending`에 두고, 해석이 끝까지 성공한 자리에서 `Body::commit`이 저장한다.
    /// 캐시 키에는 인증키를 넣지 않는다(`OC` 제외).
    fn fetch(&self, endpoint: &str, params: &[(&str, &str)]) -> Result<Body, Error> {
        let key = self
            .cache
            .as_ref()
            .map(|_| cache_key(Source::Law, endpoint, &canonical_query(params)));
        let mut missed = false;
        let mut cached = None;
        if let (Some(cache), Some(key)) = (&self.cache, &key) {
            match cache.lookup(key) {
                Lookup::Hit(entry) => {
                    cached = Some(Response {
                        status: 200,
                        content_type: entry.content_type,
                        body: entry.body,
                        retry_after: None,
                    });
                }
                Lookup::Miss => missed = true,
            }
        }
        let response = match cached {
            Some(response) => response,
            None => {
                let mut request = Request::get(format!(
                    "{}/DRF/{endpoint}",
                    self.base_url.trim_end_matches('/')
                ))
                .query("OC", self.oc.expose());
                for (key, value) in params {
                    request = request.query(*key, *value);
                }
                request = request.query("type", "JSON");
                self.transport
                    .send(&request)
                    .map_err(|reason| Error::Network {
                        system: Source::Law,
                        reason,
                    })?
            }
        };
        let body = self.judge(&response)?;
        if let (Some(cache), Some(key)) = (&self.cache, &key)
            && missed
        {
            body.pending.set(cache.defer(
                key,
                &response,
                ttl_ms(endpoint, params),
                Some(self.oc.expose()),
            ));
        }
        Ok(body)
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
            pending: Cell::new(Pending::none()),
        })
    }

    /// 문자열에 인증키가 들어 있는지. 원천이 키를 되돌려 보낸 경우를 잡는다(law-interface.md 3절).
    fn leaks(&self, text: &str) -> bool {
        text_leaks(text, self.oc.expose())
    }

    /// 돌려줄 값에 인증키가 들어 있으면 고쳐 쓰지 않고 거절한다. 법령 문구를 바꾸면 변조가 된다(law-interface.md 2절).
    /// 직렬화한 문자열이 아니라 문자열 값 하나하나를 본다. 이스케이프와 필드 이름에 영향받지 않는다.
    /// 모든 조회의 마지막 검사라서 통과하면 그 응답의 저장을 확정한다.
    fn reject_echoed_oc<V: Serialize>(&self, body: &Body, value: &V) -> Result<(), Error> {
        let value = serde_json::to_value(value).map_err(|_| body.unexpected())?;
        if self.any_string_leaks(&value) {
            return Err(body.unexpected());
        }
        // 마지막 검사까지 통과했다. 이 응답을 저장해도 된다.
        body.commit();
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

    /// 현행 전문 응답의 법령일련번호. `기본정보`에 없어서 현행 시행본 목록에서 시행일자가 같은 행을 찾는다.
    fn current_version(&self, body: &Body, doc: &Value) -> Result<LawVersion, Error> {
        let version = document_version(doc, "").ok_or_else(|| body.unexpected())?;
        if self.leaks(&version.name) {
            return Err(body.unexpected());
        }
        let rows = self.list_versions(&version.law_id, &version.name, "3")?;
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
    fn select_version(
        &self,
        law_id: &str,
        as_of: &str,
        as_of_compact: &str,
    ) -> Result<(String, String), Error> {
        // 시행본 목록은 법령명으로 찾으므로 현행 전문에서 이름을 알아낸다.
        let body = self.fetch_current(law_id)?;
        let doc = document(&body, law_id, None)?;
        // 요청한 법령의 전문인지 대조한다(현행 전문 조회와 같은 검증).
        check_document(&body, doc, law_id, None)?;
        let name = doc
            .get("기본정보")
            .and_then(|info| text_field(info, "법령명_한글"))
            .filter(|name| !self.leaks(name))
            .ok_or_else(|| body.unexpected())?;
        // 같은 키(현행 전문)를 읽는 현행 `law get`·`law article`도 쓸 수 있는 본문일 때만 저장한다.
        // 이름만 확인하고 저장하면, 시행본 정보나 조문이 없는 본문이 다음 실행의 현행 조회를 캐시에서 실패시킨다.
        if document_version(doc, "").is_some() && text::units(doc).is_some() {
            body.commit();
        }
        let rows = self.list_versions(law_id, name, "1,2,3")?;
        let mut best: Option<&VersionRow> = None;
        for row in &rows {
            if row.effective.as_str() <= as_of_compact
                && best.is_none_or(|b| row.effective > b.effective)
            {
                best = Some(row);
            }
        }
        best.map(|row| (row.serial_no.clone(), row.effective.clone()))
            .ok_or_else(|| Error::NotFound {
                target: NotFoundTarget::Version {
                    law_id: law_id.to_string(),
                    as_of: as_of.to_string(),
                },
            })
    }

    /// `target=eflaw` 목록을 전체 건수만큼 넘기며 `law_id`의 행만 모은다.
    /// 목록을 끝까지 확인하지 못하면(예산 초과, 빈 쪽, 같은 쪽 반복) 일부만으로 고르지 않고 실패한다.
    fn list_versions(&self, law_id: &str, name: &str, nw: &str) -> Result<Vec<VersionRow>, Error> {
        let mut versions = Vec::new();
        let mut seen_rows = std::collections::HashSet::new();
        // 목록 전체가 판정을 통과한 뒤에 한꺼번에 저장한다. 뒤쪽에서 실패한 목록의 앞쪽만 남으면
        // 다음 실행이 그 쪽을 캐시에서 읽고 같은 자리에서 다시 실패한다.
        let mut pages = Vec::new();
        let mut page: u64 = 1;
        loop {
            let body = self.fetch(
                "lawSearch.do",
                &[
                    ("target", "eflaw"),
                    ("query", name),
                    ("nw", nw),
                    ("display", &VERSION_PAGE_SIZE.to_string()),
                    ("page", &page.to_string()),
                ],
            )?;
            let before = seen_rows.len();
            let total = {
                let (total, rows) = search_rows(&body)?;
                if total.div_ceil(VERSION_PAGE_SIZE) > MAX_VERSION_PAGES {
                    return Err(body.unexpected());
                }
                for row in &rows {
                    seen_rows.insert(row.to_string());
                    if text_field(row, "법령ID") != Some(law_id) {
                        continue;
                    }
                    // 시행일자와 일련번호는 다음 요청의 efYd·MST로 쓴다. 받는 즉시 형식과
                    // 인증키 포함 여부를 본다. 숫자로만 된 인증키가 되돌아와도 요청에 실리지 않는다.
                    let effective = text_field(row, "시행일자")
                        .filter(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
                        .filter(|d| !self.leaks(d))
                        .ok_or_else(|| body.unexpected())?;
                    let serial_no = text_field(row, "법령일련번호")
                        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                        .filter(|s| !self.leaks(s))
                        .ok_or_else(|| body.unexpected())?;
                    versions.push(VersionRow {
                        serial_no: serial_no.to_string(),
                        effective: effective.to_string(),
                    });
                }
                total
            };
            let complete = seen_rows.len() as u64 >= total;
            // 아직 남았는데 새 행이 없으면 빈 쪽이거나 같은 쪽의 반복이다.
            if !complete && (seen_rows.len() == before || page >= MAX_VERSION_PAGES) {
                return Err(body.unexpected());
            }
            pages.push(body);
            if complete {
                for listed in &pages {
                    listed.commit();
                }
                return Ok(versions);
            }
            page += 1;
        }
    }
}

/// `LawSearch`의 전체 건수와 행. `law`는 배열, 객체 하나, 없음(0건) 중 하나다.
fn search_rows(body: &Body) -> Result<(u64, Vec<&Value>), Error> {
    let search = body
        .value
        .get("LawSearch")
        .ok_or_else(|| body.unexpected())?;
    let total: u64 = text_field(search, "totalCnt")
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| body.unexpected())?;
    let rows: Vec<&Value> = match search.get("law") {
        Some(Value::Array(rows)) => rows.iter().collect(),
        Some(row @ Value::Object(_)) => vec![row],
        None if total == 0 => Vec::new(),
        _ => return Err(body.unexpected()),
    };
    Ok((total, rows))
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
