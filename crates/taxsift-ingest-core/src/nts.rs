//! 국세법령정보시스템(`taxlaw.nts.go.kr`) 조회. 검색은 #6, 상세는 #7에서 구현한다.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use crate::cache::{ClientCache, Lookup, Pending, cache_key, canonical_json};
use crate::http::{Request, Response, Transport};
use crate::model::{CodeName, DateValue, MAX_PAGE, Pagination, Source};
use crate::{Error, FormatReason};

mod admrule;
mod codes;
mod detail;
mod lookup;

pub use admrule::{
    AdminRuleDocument, AdminRuleGetRequest, AdminRuleItem, AdminRuleRef, AdminRuleSearchRequest,
    AdminRuleSearchResult, AdminRuleType, AdminRuleVersion,
};
pub use codes::{decision_type_name, instance_name};
pub use detail::{
    Conclusion, ConclusionStatus, DEFAULT_RELATED_LIMIT, Document, MAX_RELATED_LIMIT,
    RelatedDocument, RelatedDocuments, RelatedLaw, RelatedPage,
};
pub use lookup::{Candidate, CheckedCollection};

/// 실제 서비스 주소.
pub const BASE_URL: &str = "https://taxlaw.nts.go.kr";

/// 요청 시작 사이의 최소 간격(cli-spec.md 12절).
pub const MIN_REQUEST_INTERVAL: Duration = Duration::from_secs(3);

/// 문서 화면 주소의 고정 호스트. 테스트용 `base_url`을 쓰지 않는다.
const DOCUMENT_URL: &str = "https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=";

const SEARCH_ACTION_ID: &str = "ASIPDI002PR01";
/// 검색 응답을 캐시에 두는 시간(문서번호 조회의 검색 포함): 1시간.
const SEARCH_TTL_MS: i64 = 60 * 60 * 1000;
/// 상세 응답을 캐시에 두는 시간: 7일.
const DETAIL_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_QUERY_CHARS: usize = 200;
const MAX_LIMIT: u32 = 50;
/// `--exclude`로 줄 수 있는 값의 최대 개수. 개수를 값마다 글자 수보다 먼저 검사한다.
pub const MAX_EXCLUDE: usize = 10;
/// `--exclude` 값 하나의 최대 글자 수(최소는 1).
pub const MAX_EXCLUDE_CHARS: usize = 50;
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

/// 세목(`NTST_TLAW_CL_CD`). 검색 화면의 세목 코드표(`cmnClsfCd` 19387, source-interface.md 5절).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaxCategory {
    NationalTaxBasic,
    NationalTaxCollection,
    Corporate,
    ComprehensiveIncome,
    ValueAdded,
    Capital,
    InheritanceGift,
    SpecialTaxTreatment,
    International,
    ComprehensiveRealEstate,
    Withholding,
    Consumption,
    Liquor,
    Education,
    Other,
}

impl TaxCategory {
    /// 코드표 순서(코드 오름차순)의 전체 값.
    pub const ALL: [TaxCategory; 15] = [
        TaxCategory::NationalTaxBasic,
        TaxCategory::NationalTaxCollection,
        TaxCategory::Corporate,
        TaxCategory::ComprehensiveIncome,
        TaxCategory::ValueAdded,
        TaxCategory::Capital,
        TaxCategory::InheritanceGift,
        TaxCategory::SpecialTaxTreatment,
        TaxCategory::International,
        TaxCategory::ComprehensiveRealEstate,
        TaxCategory::Withholding,
        TaxCategory::Consumption,
        TaxCategory::Liquor,
        TaxCategory::Education,
        TaxCategory::Other,
    ];

    pub fn code(self) -> &'static str {
        self.entry().0
    }

    /// 코드표의 한국어 이름(`cdVvalKrnNm`).
    pub fn name(self) -> &'static str {
        self.entry().1
    }

    pub fn from_code(code: &str) -> Option<TaxCategory> {
        Self::ALL.into_iter().find(|t| t.code() == code)
    }

    pub fn from_name(name: &str) -> Option<TaxCategory> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    fn entry(self) -> (&'static str, &'static str) {
        match self {
            TaxCategory::NationalTaxBasic => ("301", "국세기본"),
            TaxCategory::NationalTaxCollection => ("302", "국세징수"),
            TaxCategory::Corporate => ("303", "법인세"),
            TaxCategory::ComprehensiveIncome => ("305", "종합소득세"),
            TaxCategory::ValueAdded => ("306", "부가가치세"),
            TaxCategory::Capital => ("307", "양도소득세"),
            TaxCategory::InheritanceGift => ("308", "상속증여세"),
            TaxCategory::SpecialTaxTreatment => ("309", "조세특례"),
            TaxCategory::International => ("310", "국제조세"),
            TaxCategory::ComprehensiveRealEstate => ("311", "종합부동산세"),
            TaxCategory::Withholding => ("312", "원천세"),
            TaxCategory::Consumption => ("313", "소비세"),
            TaxCategory::Liquor => ("314", "주세"),
            TaxCategory::Education => ("315", "교육세"),
            TaxCategory::Other => ("999", "기타"),
        }
    }
}

/// `--date-field`: `--from`·`--to`가 걸리는 날짜.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateField {
    /// 생산일자(`DCM_RGT_DTM`).
    Produced,
    /// 등록일자(`FRS_RGT_DTM`).
    Registered,
}

impl DateField {
    /// 원천 `schDtBase`.
    fn source_field(self) -> &'static str {
        match self {
            DateField::Produced => "DCM_RGT_DTM",
            DateField::Registered => "FRS_RGT_DTM",
        }
    }

    /// 출력 계약의 `request.date_field` 값.
    pub fn as_str(self) -> &'static str {
        match self {
            DateField::Produced => "produced",
            DateField::Registered => "registered",
        }
    }
}

/// `--sort`: 정렬 기준과 방향.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    ProducedDesc,
    ProducedAsc,
    RegisteredDesc,
    RegisteredAsc,
}

impl Sort {
    /// 원천 `sortField`.
    fn source_field(self) -> &'static str {
        match self {
            Sort::ProducedDesc => "DCM_RGT_DTM/DESC",
            Sort::ProducedAsc => "DCM_RGT_DTM/ASC",
            Sort::RegisteredDesc => "FRS_RGT_DTM/DESC",
            Sort::RegisteredAsc => "FRS_RGT_DTM/ASC",
        }
    }

    /// 출력 계약의 `request.sort` 값(kebab-case).
    pub fn as_str(self) -> &'static str {
        match self {
            Sort::ProducedDesc => "produced-desc",
            Sort::ProducedAsc => "produced-asc",
            Sort::RegisteredDesc => "registered-desc",
            Sort::RegisteredAsc => "registered-asc",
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
    /// 제외어. 앞뒤 공백을 지우고 중복을 없앤다.
    pub exclude: Vec<String>,
    /// 세목. 여럿이면 합집합(OR)이다.
    pub tax: Vec<TaxCategory>,
    /// `None`은 기본값(생산일자)이다. 직접 준 값은 날짜 범위와 함께만 쓸 수 있다.
    pub date_field: Option<DateField>,
    pub sort: Sort,
}

impl SearchRequest {
    /// 요청을 보내지 않고 인자만 검증한다. `search`가 요청 전에 하는 검증과 같다.
    pub fn validate(&self) -> Result<(), Error> {
        validate(self).map(|_| ())
    }

    /// 검증한 뒤 검색어를 다듬고 제외어·세목의 중복을 없앤 요청을 돌려준다. 출력의 `request`가 이 값을 쓴다.
    pub fn normalized(&self) -> Result<SearchRequest, Error> {
        let validated = validate(self)?;
        Ok(SearchRequest {
            query: validated.query,
            exclude: validated.exclude,
            tax: validated.tax,
            ..self.clone()
        })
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
    /// 출처기관(`NTST_DCM_SRCS_ORGN_CL_CD`). 이름은 출처기관 코드표에서 찾는다.
    pub producing_org: Option<CodeName>,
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
    cache: Option<Rc<ClientCache>>,
}

impl<T: Transport> NtsClient<T> {
    pub fn new(transport: T, base_url: impl Into<String>) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
            cache: None,
        }
    }

    /// 읽기 전에 캐시를 본다. 주지 않으면 매번 원천에 요청한다.
    pub fn with_cache(mut self, cache: Rc<ClientCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    pub fn search(&self, request: &SearchRequest) -> Result<SearchResult, Error> {
        let validated = validate(request)?;
        let param_data = json!({
            "startCount": request.page,
            "viewCount": request.limit,
            "schDtBase": request.date_field.unwrap_or(DateField::Produced).source_field(),
            "bltnStrtDt": validated.from,
            "bltnEndDt": validated.to,
            "collectionName": request.group.collection(),
            "dcmClCdCtl": [format!("001_{}", request.nts_type.code())],
            "icldVcbCtl": [validated.query],
            "exclVcbCtl": validated.exclude,
            "ntstTlawClCdList": validated.tax.iter().map(|t| t.code()).collect::<Vec<_>>(),
            "sortField": request.sort.source_field(),
        });
        let (data, meta, pending) = self.action(SEARCH_ACTION_ID, &param_data, SEARCH_TTL_MS)?;
        let result = parse_search(&data, request, &meta)?;
        pending.commit();
        Ok(result)
    }

    /// `action.do`를 부르고 봉투를 확인해 `data.<actionId>`를 돌려준다.
    /// 캐시가 있으면 먼저 보고, 캐시에서 읽은 본문도 같은 봉투 확인을 다시 거친다.
    /// 새로 받은 응답은 저장을 미뤄 `Pending`으로 돌려준다. 호출한 쪽이 해석을 끝까지 마친 뒤 `commit`해야 `ttl_ms` 동안 저장된다.
    pub(crate) fn action(
        &self,
        action_id: &str,
        param_data: &Value,
        ttl_ms: i64,
    ) -> Result<(Value, Meta, Pending), Error> {
        let key = self
            .cache
            .as_ref()
            .map(|_| cache_key(Source::Nts, action_id, &canonical_json(param_data)));
        let mut missed = false;
        let cached = match (&self.cache, &key) {
            (Some(cache), Some(key)) => match cache.lookup(key) {
                Lookup::Hit(entry) => Some(Response {
                    status: 200,
                    content_type: entry.content_type,
                    body: entry.body,
                    retry_after: None,
                }),
                Lookup::Miss => {
                    missed = true;
                    None
                }
            },
            _ => None,
        };
        let response = match cached {
            Some(response) => response,
            None => {
                let http = Request::post_form(format!("{}/action.do", self.base_url))
                    .header("X-Requested-With", "XMLHttpRequest")
                    .form("actionId", action_id)
                    .form("paramData", param_data.to_string());
                self.transport
                    .send(&http)
                    .map_err(|reason| Error::Network {
                        system: Source::Nts,
                        reason,
                    })?
            }
        };
        let data = check_envelope(&response, action_id)?;
        // 문서가 없다는 응답(`dcmDVO: null`)은 나중에 생길 수 있으므로 저장하지 않는다.
        let absent = data.get("dcmDVO").is_some_and(Value::is_null);
        let pending = match (&self.cache, &key) {
            (Some(cache), Some(key)) if missed && !absent => cache.defer(key, &response, ttl_ms),
            _ => Pending::none(),
        };
        Ok((data, Meta::of(&response), pending))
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
    exclude: Vec<String>,
    tax: Vec<TaxCategory>,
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
    // 날짜 기준만 있고 범위가 없으면 아무 일도 하지 않는 요청이다. 무시하지 않고 거절한다.
    if let Some(field) = request.date_field
        && from.is_none()
        && to.is_none()
    {
        return Err(invalid(
            "--date-field",
            field.as_str(),
            "--from이나 --to와 함께 써야 한다",
        ));
    }
    let compact = |d: Option<&str>| d.map(|d| d.replace('-', "")).unwrap_or_default();
    if request.exclude.len() > MAX_EXCLUDE {
        return Err(invalid(
            "--exclude",
            request.exclude.len().to_string(),
            "제외어는 10개 이하여야 한다",
        ));
    }
    let mut exclude: Vec<String> = Vec::new();
    for word in &request.exclude {
        let word = word.trim();
        if !(1..=MAX_EXCLUDE_CHARS).contains(&word.chars().count()) {
            return Err(invalid(
                "--exclude",
                word,
                "제외어는 1자 이상 50자 이하여야 한다",
            ));
        }
        if !exclude.iter().any(|seen| seen == word) {
            exclude.push(word.to_string());
        }
    }
    let mut tax: Vec<TaxCategory> = Vec::new();
    for category in &request.tax {
        if !tax.contains(category) {
            tax.push(*category);
        }
    }
    Ok(Validated {
        query: query.to_string(),
        from: compact(from),
        to: compact(to),
        exclude,
        tax,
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

/// 쪽 하나의 본문 행. 중복을 뺀 행과, 원천이 보낸 행 수다.
pub(crate) struct PageRows<'a> {
    /// `DOC_ID`가 같은 행은 처음 나온 것만 남긴 `body[]` 원소.
    pub rows: Vec<&'a Value>,
    /// 중복을 빼기 전의 행 수. `total`을 모를 때 다음 쪽이 있는지는 이 수로 판단한다.
    pub raw: usize,
}

/// `data.body`를 읽어 쪽 하나의 행을 돌려준다(검색과 문서번호 조회가 함께 쓴다).
/// 요청한 행 수(`limit`)보다 많이 오면 구조가 예상과 다른 것으로 본다.
pub(crate) fn page_rows<'a>(
    data: &'a Value,
    limit: usize,
    meta: &Meta,
) -> Result<PageRows<'a>, Error> {
    let body = data
        .get("body")
        .and_then(Value::as_array)
        .filter(|body| body.len() <= limit)
        .ok_or_else(|| meta.unexpected())?;
    let mut seen = HashSet::new();
    let rows = body
        .iter()
        .filter(|entry| {
            // ID가 없는 행은 거르지 않는다. 행 해석이 구조 오류로 알린다.
            entry
                .get("dcm")
                .and_then(|dcm| str_field(dcm, "DOC_ID"))
                .is_none_or(|id| seen.insert(id))
        })
        .collect();
    Ok(PageRows {
        rows,
        raw: body.len(),
    })
}

fn parse_search(data: &Value, request: &SearchRequest, meta: &Meta) -> Result<SearchResult, Error> {
    let page = page_rows(
        data,
        usize::try_from(request.limit).unwrap_or(usize::MAX),
        meta,
    )?;
    let items = page
        .rows
        .iter()
        .map(|entry| parse_item(entry.get("dcm").unwrap_or(&Value::Null), request))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| meta.unexpected())?;
    let total = parse_total(data, request.nts_type, page.raw == 0);
    // `has_more`와 `next_page`는 원천이 보낸 행 수로 정한다. 중복을 뺀 수로 정하면 쪽이 가득 찼는데도 끝난 것으로 본다.
    let raw = u32::try_from(page.raw).unwrap_or(u32::MAX);
    let mut pagination = Pagination::new(request.page, request.limit, raw, total);
    pagination.returned = u32::try_from(items.len()).unwrap_or(u32::MAX);
    Ok(SearchResult { items, pagination })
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
        producing_org: optional("NTST_DCM_SRCS_ORGN_CL_CD").map(codes::producing_org),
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
