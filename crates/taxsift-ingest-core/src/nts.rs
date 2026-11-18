//! 국세법령정보시스템(`taxlaw.nts.go.kr`) 조회. 검색은 #6, 상세는 #7에서 구현한다.

use serde::Serialize;
use serde_json::{Value, json};

use crate::http::{Request, Response, Transport};
use crate::model::{CodeName, DateValue, MAX_PAGE, Pagination, Source};
use crate::{Error, FormatReason};

mod detail;
mod lookup;

pub use detail::{
    Conclusion, ConclusionStatus, Document, RelatedDocument, RelatedDocuments, RelatedLaw,
};
pub use lookup::{Candidate, CheckedCollection};

/// 실제 서비스 주소.
pub const BASE_URL: &str = "https://taxlaw.nts.go.kr";

/// 문서 화면 주소의 고정 호스트. 테스트용 `base_url`을 쓰지 않는다.
const DOCUMENT_URL: &str = "https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=";

const SEARCH_ACTION_ID: &str = "ASIPDI002PR01";
const MAX_QUERY_CHARS: usize = 200;
const MAX_LIMIT: u32 = 50;
const MIN_DATE: &str = "1900-01-01";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    Ruling,
    Precedent,
}

impl Group {
    /// 검색 `collectionName`.
    pub fn collection(self) -> &'static str {
        match self {
            Group::Ruling => "question,question_gr",
            Group::Precedent => "precedent,precedent_gr",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NtsType {
    Inquiry,
    AdvanceRuling,
    StandardAdvice,
    Review,
    Tribunal,
    Court,
}

impl NtsType {
    /// 원천 문서 구분 코드(`NTST_DCM_CL_CD`).
    pub fn code(self) -> &'static str {
        match self {
            NtsType::Inquiry => "02",
            NtsType::AdvanceRuling => "01",
            NtsType::StandardAdvice => "03",
            NtsType::Review => "07",
            NtsType::Tribunal => "08",
            NtsType::Court => "09",
        }
    }

    pub fn group(self) -> Group {
        match self {
            NtsType::Inquiry | NtsType::AdvanceRuling | NtsType::StandardAdvice => Group::Ruling,
            NtsType::Review | NtsType::Tribunal | NtsType::Court => Group::Precedent,
        }
    }

    pub fn from_code(code: &str) -> Option<NtsType> {
        [
            NtsType::Inquiry,
            NtsType::AdvanceRuling,
            NtsType::StandardAdvice,
            NtsType::Review,
            NtsType::Tribunal,
            NtsType::Court,
        ]
        .into_iter()
        .find(|t| t.code() == code)
    }

    /// 유형 표(cli-spec.md 3절)의 한국어 이름.
    pub fn name(self) -> &'static str {
        match self {
            NtsType::Inquiry => "질의회신",
            NtsType::AdvanceRuling => "사전답변",
            NtsType::StandardAdvice => "과세기준자문",
            NtsType::Review => "심사청구",
            NtsType::Tribunal => "심판청구",
            NtsType::Court => "판례",
        }
    }

    /// 출력 계약의 `type` 값(kebab-case).
    pub fn as_str(self) -> &'static str {
        match self {
            NtsType::Inquiry => "inquiry",
            NtsType::AdvanceRuling => "advance-ruling",
            NtsType::StandardAdvice => "standard-advice",
            NtsType::Review => "review",
            NtsType::Tribunal => "tribunal",
            NtsType::Court => "court",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub group: Group,
    pub nts_type: NtsType,
    pub query: String,
    pub page: u32,
    pub limit: u32,
    /// `YYYY-MM-DD`.
    pub from: Option<String>,
    /// `YYYY-MM-DD`.
    pub to: Option<String>,
}

impl SearchRequest {
    /// 요청을 보내지 않고 인자만 검증한다. `search`가 요청 전에 하는 검증과 같다.
    pub fn validate(&self) -> Result<(), Error> {
        validate(self).map(|_| ())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchItem {
    pub id: String,
    pub document_number: String,
    pub group: Group,
    #[serde(rename = "type")]
    pub nts_type: NtsType,
    pub type_code: String,
    pub type_name: String,
    pub title: String,
    pub summary: Option<String>,
    pub tax_category: Option<CodeName>,
    pub produced_date: DateValue,
    pub url: String,
    pub full_text_status: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchResult {
    pub items: Vec<SearchItem>,
    pub pagination: Pagination,
}

pub struct NtsClient<T: Transport> {
    transport: T,
    base_url: String,
}

impl<T: Transport> NtsClient<T> {
    pub fn new(transport: T, base_url: impl Into<String>) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
        }
    }

    pub fn search(&self, request: &SearchRequest) -> Result<SearchResult, Error> {
        let validated = validate(request)?;
        let param_data = json!({
            "startCount": request.page,
            "viewCount": request.limit,
            "schDtBase": "DCM_RGT_DTM",
            "bltnStrtDt": validated.from,
            "bltnEndDt": validated.to,
            "collectionName": request.group.collection(),
            "dcmClCdCtl": [format!("001_{}", request.nts_type.code())],
            "icldVcbCtl": [validated.query],
            "exclVcbCtl": [],
            "ntstTlawClCdList": [],
            "sortField": "DCM_RGT_DTM/DESC",
        });
        let (data, meta) = self.action(SEARCH_ACTION_ID, &param_data)?;
        parse_search(&data, request).ok_or_else(|| meta.unexpected())
    }

    /// `action.do`를 부르고 봉투를 확인해 `data.<actionId>`를 돌려준다.
    pub(crate) fn action(
        &self,
        action_id: &str,
        param_data: &Value,
    ) -> Result<(Value, Meta), Error> {
        let http = Request::post_form(format!("{}/action.do", self.base_url))
            .header("X-Requested-With", "XMLHttpRequest")
            .form("actionId", action_id)
            .form("paramData", param_data.to_string());
        let response = self
            .transport
            .send(&http)
            .map_err(|reason| Error::Network {
                system: Source::Nts,
                reason,
            })?;
        let data = check_envelope(&response, action_id)?;
        Ok((data, Meta::of(&response)))
    }
}

/// 응답의 상태와 형식. 본문 해석 중 만나는 구조 오류에 붙인다.
#[derive(Debug, Clone)]
pub(crate) struct Meta {
    status: u16,
    content_type: Option<String>,
}

impl Meta {
    fn of(response: &Response) -> Self {
        Self {
            status: response.status,
            content_type: response.content_type.clone(),
        }
    }

    pub(crate) fn unexpected(&self) -> Error {
        Error::SourceFormat {
            system: Source::Nts,
            http_status: Some(self.status),
            content_type: self.content_type.clone(),
            reason: FormatReason::UnexpectedStructure,
        }
    }
}

fn format_error(response: &Response, reason: FormatReason) -> Error {
    Error::SourceFormat {
        system: Source::Nts,
        http_status: Some(response.status),
        content_type: response.content_type.clone(),
        reason,
    }
}

/// 상태·형식·`status` 필드를 차례로 판정하고 `data.<action_id>`를 꺼낸다.
pub(crate) fn check_envelope(response: &Response, action_id: &str) -> Result<Value, Error> {
    if !(200..300).contains(&response.status) {
        return Err(format_error(response, FormatReason::HttpStatus));
    }
    let mut envelope: Value = response
        .is_json()
        .then(|| serde_json::from_slice(&response.body).ok())
        .flatten()
        .ok_or_else(|| format_error(response, FormatReason::NotJson))?;
    match envelope.get("status").and_then(Value::as_str) {
        Some("SUCCESS") => {}
        // status가 없으면 원천이 실패를 알린 것이 아니라 응답 구조가 바뀐 것이다.
        None => return Err(format_error(response, FormatReason::UnexpectedStructure)),
        Some(_) => {
            let message = envelope
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string);
            return Err(Error::SourceError {
                system: Source::Nts,
                source_message: message,
            });
        }
    }
    envelope
        .get_mut("data")
        .and_then(|data| data.get_mut(action_id))
        .map(Value::take)
        .ok_or_else(|| format_error(response, FormatReason::UnexpectedStructure))
}

/// 강조 표시(`<!HS>`, `<!HE>`)와 앞뒤 공백을 지운다(output-contract.md 2절).
pub(crate) fn strip_highlight(text: &str) -> String {
    text.replace("<!HS>", "")
        .replace("<!HE>", "")
        .trim()
        .to_string()
}

struct Validated {
    query: String,
    from: String,
    to: String,
}

fn invalid(argument: &'static str, value: impl Into<String>, reason: &str) -> Error {
    Error::InvalidArgument {
        argument,
        value: value.into(),
        reason: reason.to_string(),
    }
}

fn validate(request: &SearchRequest) -> Result<Validated, Error> {
    let query = request.query.trim();
    let chars = query.chars().count();
    if !(1..=MAX_QUERY_CHARS).contains(&chars) {
        return Err(invalid(
            "<QUERY>",
            query,
            "검색어는 1자 이상 200자 이하여야 한다",
        ));
    }
    if request.nts_type.group() != request.group {
        return Err(invalid(
            "--type",
            request.nts_type.as_str(),
            "선택한 그룹에 속하지 않는 유형이다",
        ));
    }
    if !(1..=MAX_PAGE).contains(&request.page) {
        return Err(invalid(
            "--page",
            request.page.to_string(),
            "1 이상 1000 이하여야 한다",
        ));
    }
    if !(1..=MAX_LIMIT).contains(&request.limit) {
        return Err(invalid(
            "--limit",
            request.limit.to_string(),
            "1 이상 50 이하여야 한다",
        ));
    }
    let from = request.from.as_deref();
    let to = request.to.as_deref();
    if let Some(from) = from {
        check_date("--from", from)?;
    }
    if let Some(to) = to {
        check_date("--to", to)?;
    }
    if let (Some(from), Some(to)) = (from, to)
        && from > to
    {
        return Err(invalid("--from", from, "--to보다 늦을 수 없다"));
    }
    let compact = |d: Option<&str>| d.map(|d| d.replace('-', "")).unwrap_or_default();
    Ok(Validated {
        query: query.to_string(),
        from: compact(from),
        to: compact(to),
    })
}

/// `YYYY-MM-DD` 형식이고 달력에 있으며 1900-01-01 이후인 날짜만 받는다.
fn check_date(argument: &'static str, value: &str) -> Result<(), Error> {
    let bytes = value.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    if !shaped {
        return Err(invalid(argument, value, "YYYY-MM-DD 형식이어야 한다"));
    }
    // 위에서 ASCII 숫자만 확인했으므로 슬라이스 경계가 안전하다.
    let year: u32 = value[0..4].parse().unwrap_or(0);
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if !(1..=days).contains(&day) {
        return Err(invalid(argument, value, "달력에 없는 날짜다"));
    }
    if value < MIN_DATE {
        return Err(invalid(argument, value, "1900-01-01 이후여야 한다"));
    }
    Ok(())
}

fn str_field<'a>(dcm: &'a Value, key: &str) -> Option<&'a str> {
    dcm.get(key).and_then(Value::as_str)
}

/// 구조가 예상과 다르면 `None`.
fn parse_search(data: &Value, request: &SearchRequest) -> Option<SearchResult> {
    let body = data.get("body")?.as_array()?;
    let items = body
        .iter()
        .map(|entry| parse_item(entry.get("dcm").unwrap_or(&Value::Null), request))
        .collect::<Option<Vec<_>>>()?;
    let total = parse_total(data, request.nts_type, body.is_empty());
    let returned = u32::try_from(items.len()).unwrap_or(u32::MAX);
    Some(SearchResult {
        pagination: Pagination::new(request.page, request.limit, returned, total),
        items,
    })
}

fn parse_item(dcm: &Value, request: &SearchRequest) -> Option<SearchItem> {
    // 필수 문자열은 강조 표시와 앞뒤 공백을 지운 뒤에도 비어 있으면 안 된다.
    let required = |key: &str| {
        str_field(dcm, key)
            .map(strip_highlight)
            .filter(|s| !s.is_empty())
    };
    let optional = required;
    let id = str_field(dcm, "DOC_ID")?;
    let code = str_field(dcm, "NTST_DCM_CL_CD")?;
    let produced = str_field(dcm, "DCM_RGT_DTM")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || code != request.nts_type.code() {
        return None;
    }
    Some(SearchItem {
        id: id.to_string(),
        document_number: required("NTST_DCM_DSCM_CNTN")?,
        group: request.group,
        nts_type: request.nts_type,
        type_code: code.to_string(),
        type_name: required("LBL1_TTL")?,
        title: required("TTL")?,
        summary: optional("GIST_CNTN"),
        tax_category: optional("NTST_TLAW_CL_CD").map(|code| CodeName {
            code,
            name: optional("NTST_TLAW_CL_NM"),
        }),
        produced_date: DateValue::from_source(produced),
        url: format!("{DOCUMENT_URL}{id}"),
        full_text_status: "not_fetched",
    })
}

/// 요청한 유형의 전체 건수. 집계 목록이 비었고 본문도 비었으면 0건이다.
fn parse_total(data: &Value, nts_type: NtsType, body_empty: bool) -> Option<u64> {
    let list = data
        .pointer("/top/0/categoryMap/SUB_ID_CATEGORY")?
        .as_array()?;
    let name = format!("001_{}", nts_type.code());
    match list
        .iter()
        .find(|e| e.get("name").and_then(Value::as_str) == Some(&name))
    {
        Some(entry) => entry.get("count").and_then(Value::as_str)?.parse().ok(),
        None if list.is_empty() && body_empty => Some(0),
        None => None,
    }
}
