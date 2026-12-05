//! 국세청 행정규칙(고시·훈령) 검색과 조회(#106).

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};

use super::{Meta, NtsClient, SEARCH_TTL_MS, invalid, str_field};
use crate::html_text::{MAX_HTML_BYTES, html_to_text};
use crate::http::Transport;
use crate::model::{CodeName, DateValue, FullText, MAX_PAGE, Pagination};
use crate::{Error, NotFoundTarget};

const SEARCH_ACTION_ID: &str = "ASISTF001MR01";
const HISTORY_ACTION_ID: &str = "ASISTA011PR03";
const DETAIL_ACTION_ID: &str = "ASISTA011PR02";
/// 연혁 응답을 캐시에 두는 시간: 1시간(검색과 같다).
const HISTORY_TTL_MS: i64 = SEARCH_TTL_MS;
/// 판 하나의 상세 응답을 캐시에 두는 시간: 7일.
const DETAIL_TTL_MS: i64 = super::DETAIL_TTL_MS;
const MAX_QUERY_CHARS: usize = 200;
const MAX_LIMIT: u32 = 100;
const MAX_CHARS_LIMIT: usize = super::detail::MAX_CHARS_LIMIT;
/// 고시·훈령의 목록 화면. 문서 화면은 팝업이라 주소를 확인하지 못했다(output-contract.md 4절).
const NOTICE_URL: &str = "https://taxlaw.nts.go.kr/st/USESTF001M.do";
const DIRECTIVE_URL: &str = "https://taxlaw.nts.go.kr/st/USESTG001M.do";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdminRuleType {
    Notice,
    Directive,
}

impl AdminRuleType {
    /// 명령줄과 출력의 `type` 값.
    pub fn as_str(self) -> &'static str {
        match self {
            AdminRuleType::Notice => "notice",
            AdminRuleType::Directive => "directive",
        }
    }

    /// 원천의 `ntarClCd`.
    pub fn code(self) -> &'static str {
        match self {
            AdminRuleType::Notice => "01",
            AdminRuleType::Directive => "03",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "01" => Some(AdminRuleType::Notice),
            "03" => Some(AdminRuleType::Directive),
            _ => None,
        }
    }

    fn url(self) -> &'static str {
        match self {
            AdminRuleType::Notice => NOTICE_URL,
            AdminRuleType::Directive => DIRECTIVE_URL,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRuleSearchRequest {
    pub rule_type: AdminRuleType,
    pub query: String,
    pub page: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRuleItem {
    pub id: String,
    #[serde(rename = "type")]
    pub rule_type: AdminRuleType,
    pub name: String,
    pub issued_date: DateValue,
    pub department: Option<String>,
    pub subject: Option<CodeName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRuleSearchResult {
    pub items: Vec<AdminRuleItem>,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRuleGetRequest {
    pub rule_type: AdminRuleType,
    pub id: String,
    pub version: Option<String>,
    pub max_chars: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRuleVersion {
    pub id: String,
    pub issued_date: DateValue,
    pub issue_no: Option<String>,
    pub effective_date: Option<DateValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRuleRef {
    pub id: String,
    #[serde(rename = "type")]
    pub rule_type: AdminRuleType,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRuleDocument {
    pub rule: AdminRuleRef,
    pub version: AdminRuleVersion,
    pub versions: Vec<AdminRuleVersion>,
    pub full_text: FullText,
    pub file_id: Option<String>,
    pub url: &'static str,
}

impl<T: Transport> NtsClient<T> {
    /// 고시·훈령 이름 검색(`ASISTF001MR01`). 결과는 원천 순서 그대로다.
    pub fn search_admin_rules(
        &self,
        request: &AdminRuleSearchRequest,
    ) -> Result<AdminRuleSearchResult, Error> {
        let query = request.query.trim();
        let query_chars = query.chars().count();
        if !(1..=MAX_QUERY_CHARS).contains(&query_chars) {
            return Err(invalid(
                "<QUERY>",
                query,
                "앞뒤 공백을 지운 뒤 1자 이상 200자 이하여야 한다",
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
                "1 이상 100 이하여야 한다",
            ));
        }
        let param_data = json!({
            "ntarClCd": request.rule_type.code(),
            "searchKeyword": query,
            "pageIndex": request.page,
            "recordCountPerPage": request.limit,
            "ntstSjtClCd": "All",
        });
        let (data, meta, pending) = self.action(SEARCH_ACTION_ID, &param_data, SEARCH_TTL_MS)?;
        let result = parse_search(&data, request, &meta)?;
        pending.commit();
        Ok(result)
    }

    /// 규칙의 연혁(`ASISTA011PR03`)에서 판을 고르고, 그 판의 상세(`ASISTA011PR02`)를 읽는다. 원천 읽기는 2회다.
    pub fn get_admin_rule(
        &self,
        request: &AdminRuleGetRequest,
    ) -> Result<AdminRuleDocument, Error> {
        let id = request.id.as_str();
        if !is_digits(id) {
            return Err(invalid("--id", id, "숫자로 된 행정규칙 ID여야 한다"));
        }
        if let Some(version) = &request.version
            && !is_digits(version)
        {
            return Err(invalid("--version", version, "숫자로 된 판 ID여야 한다"));
        }
        if !(1..=MAX_CHARS_LIMIT).contains(&request.max_chars) {
            return Err(invalid(
                "--max-chars",
                request.max_chars.to_string(),
                "1 이상 200000 이하여야 한다",
            ));
        }

        let history_param = json!({ "ntarBscId": id, "ntarClCd": request.rule_type.code() });
        let (history_data, history_meta, history_pending) =
            self.action(HISTORY_ACTION_ID, &history_param, HISTORY_TTL_MS)?;
        let versions = parse_history(&history_data, id, &history_meta)?;
        // 빈 연혁은 규칙이 없거나 유형을 틀린 것이다. 나중에 생길 수 있으므로 저장하지 않는다.
        if versions.is_empty() {
            return Err(Error::NotFound {
                target: NotFoundTarget::AdminRule {
                    rule_type: request.rule_type,
                    id: id.to_string(),
                },
            });
        }
        let chosen = match &request.version {
            Some(version) => versions
                .iter()
                .position(|v| v.id == *version)
                .ok_or_else(|| Error::NotFound {
                    target: NotFoundTarget::AdminRuleVersion {
                        rule_type: request.rule_type,
                        id: id.to_string(),
                        version_id: version.clone(),
                    },
                })?,
            None => latest_version(&versions, &history_meta)?,
        };
        history_pending.commit();
        let version = versions[chosen].clone();

        let detail_param = json!({ "ntarBscId": id, "ntarBrkdId": version.id });
        let (detail_data, detail_meta, detail_pending) =
            self.action(DETAIL_ACTION_ID, &detail_param, DETAIL_TTL_MS)?;
        let document = parse_detail(&detail_data, request, version, versions, &detail_meta)?;
        detail_pending.commit();
        Ok(document)
    }
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

/// 앞뒤 공백을 지운 문자열. 비어 있으면 `None`.
fn text_field(obj: &Value, key: &str) -> Option<String> {
    str_field(obj, key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 값이 없어도 되는 문자열 필드. 없거나 `null`·빈 문자열이면 `Some(None)`, 문자열이 아니면 `None`(구조 오류)이다.
/// 형식이 깨진 값을 "원천에 값이 없음"으로 내지 않으려는 것이다.
fn optional_text(obj: &Value, key: &str) -> Option<Option<String>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(raw)) => {
            let raw = raw.trim();
            Some((!raw.is_empty()).then(|| raw.to_string()))
        }
        Some(_) => None,
    }
}

/// `YYYYMMDD` 8자리이고 달력에 있는 날짜.
fn strict_date(obj: &Value, key: &str) -> Option<DateValue> {
    let raw = text_field(obj, key)?;
    let date = DateValue::from_source(&raw);
    (raw.len() == 8 && date.value.is_some()).then_some(date)
}

/// 액션의 행 목록 필드. 원천은 결과가 없어도 빈 배열을 준다(source-interface.md 12절).
/// 없거나 `null`이거나 배열이 아니면 구조가 예상과 다른 것이라 `None`이다.
fn list<'a>(data: &'a Value, key: &str) -> Option<&'a [Value]> {
    data.get(key)?.as_array().map(Vec::as_slice)
}

fn parse_search(
    data: &Value,
    request: &AdminRuleSearchRequest,
    meta: &Meta,
) -> Result<AdminRuleSearchResult, Error> {
    let bad = || meta.unexpected();
    let rows = list(data, "notcFeldDVOList").ok_or_else(bad)?;
    if rows.len() > request.limit as usize {
        return Err(bad());
    }
    let total = data
        .get("recordCount")
        .and_then(Value::as_u64)
        .ok_or_else(bad)?;
    let items = rows
        .iter()
        .map(|row| parse_item(row, request.rule_type))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    let returned = items.len() as u32;
    Ok(AdminRuleSearchResult {
        items,
        pagination: Pagination::new(request.page, request.limit, returned, Some(total)),
    })
}

fn parse_item(row: &Value, requested: AdminRuleType) -> Option<AdminRuleItem> {
    let rule_type = AdminRuleType::from_code(&text_field(row, "ntarClCd")?)?;
    if rule_type != requested {
        return None;
    }
    // 주제는 코드와 이름이 모두 있을 때만 낸다.
    let subject = match (
        optional_text(row, "ntstSjtClCd")?,
        optional_text(row, "ntstSjtClNm")?,
    ) {
        (Some(code), Some(name)) => Some(CodeName {
            code,
            name: Some(name),
        }),
        _ => None,
    };
    Some(AdminRuleItem {
        id: text_field(row, "ntarBscId").filter(|id| is_digits(id))?,
        rule_type,
        name: text_field(row, "ntarNm")?,
        issued_date: strict_date(row, "ntarPmgDt")?,
        department: optional_text(row, "ntstJrsdDnoNm")?,
        subject,
    })
}

/// 연혁 행을 원천 순서대로 읽는다. 행의 규칙 ID가 요청과 다르거나, 판 ID·발령일이 없거나 형식이 다르거나,
/// 판 ID가 겹치면 구조 오류다.
fn parse_history(data: &Value, id: &str, meta: &Meta) -> Result<Vec<AdminRuleVersion>, Error> {
    let bad = || meta.unexpected();
    let rows = list(data, "ntarHsryInqrCtlDVOList").ok_or_else(bad)?;
    let mut versions: Vec<AdminRuleVersion> = Vec::with_capacity(rows.len());
    let mut seen: HashSet<String> = HashSet::with_capacity(rows.len());
    for row in rows {
        if text_field(row, "ntarBscId").as_deref() != Some(id) {
            return Err(bad());
        }
        let version = AdminRuleVersion {
            id: text_field(row, "ntarBrkdId")
                .filter(|v| is_digits(v))
                .ok_or_else(bad)?,
            issued_date: strict_date(row, "ntarPmgDt").ok_or_else(bad)?,
            issue_no: optional_text(row, "ntarPmgNo").ok_or_else(bad)?,
            effective_date: optional_text(row, "ntarEnfrDt")
                .ok_or_else(bad)?
                .map(|raw| DateValue::from_source(&raw)),
        };
        if !seen.insert(version.id.clone()) {
            return Err(bad());
        }
        versions.push(version);
    }
    Ok(versions)
}

/// 발령일이 가장 늦은 판의 위치. 같은 날 판이 여럿이면 발령번호(숫자)가 가장 큰 판이다.
/// 그래도 하나로 정해지지 않으면 구조 오류다.
fn latest_version(versions: &[AdminRuleVersion], meta: &Meta) -> Result<usize, Error> {
    // 발령일은 `YYYYMMDD`로 검증했으므로 문자열 순서가 날짜 순서다.
    let latest_date = versions
        .iter()
        .map(|v| v.issued_date.raw.as_str())
        .max()
        .ok_or_else(|| meta.unexpected())?;
    let tied: Vec<usize> = (0..versions.len())
        .filter(|&i| versions[i].issued_date.raw == latest_date)
        .collect();
    if let [only] = tied[..] {
        return Ok(only);
    }
    let mut numbered = Vec::with_capacity(tied.len());
    for &i in &tied {
        let number = versions[i]
            .issue_no
            .as_deref()
            .filter(|n| is_digits(n))
            .and_then(|n| n.parse::<u128>().ok())
            .ok_or_else(|| meta.unexpected())?;
        numbered.push((number, i));
    }
    let top = numbered.iter().map(|(n, _)| *n).max().unwrap_or(0);
    let mut best = numbered.iter().filter(|(n, _)| *n == top);
    match (best.next(), best.next()) {
        (Some((_, i)), None) => Ok(*i),
        _ => Err(meta.unexpected()),
    }
}

fn parse_detail(
    data: &Value,
    request: &AdminRuleGetRequest,
    version: AdminRuleVersion,
    versions: Vec<AdminRuleVersion>,
    meta: &Meta,
) -> Result<AdminRuleDocument, Error> {
    let bad = || meta.unexpected();
    let rows = list(data, "mndtAmstRuleDetailDVOList").ok_or_else(bad)?;
    let first = rows.first().ok_or_else(bad)?;
    for row in rows {
        if text_field(row, "ntarBscId").as_deref() != Some(request.id.as_str())
            || text_field(row, "ntarBrkdId").as_deref() != Some(version.id.as_str())
        {
            return Err(bad());
        }
    }
    let name = text_field(first, "ntarNm").ok_or_else(bad)?;
    // 없거나 `null`·빈 문자열이면 첨부 없음. 문자열이 아니거나 숫자가 아니면 구조 오류다.
    let file_id = optional_text(first, "fleId").ok_or_else(bad)?;
    if file_id.as_deref().is_some_and(|id| !is_digits(id)) {
        return Err(bad());
    }
    let text = join_text(rows).ok_or_else(bad)?;
    Ok(AdminRuleDocument {
        rule: AdminRuleRef {
            id: request.id.clone(),
            rule_type: request.rule_type,
            name,
        },
        version,
        versions,
        full_text: FullText::slice(text.as_deref(), request.offset, request.max_chars)?,
        file_id,
        url: request.rule_type.url(),
    })
}

/// 행 순서대로 `ntarTextCntn`을 텍스트로 바꿔 줄을 바꿔 잇는다. 본문이 있는 행이 없으면 `Some(None)`(원천이 본문을
/// 주지 않음). 값이 문자열·`null`·없음이 아니거나, 전체 HTML이 [`MAX_HTML_BYTES`]보다 길면 `None`(구조 오류)이다.
fn join_text(rows: &[Value]) -> Option<Option<String>> {
    let cells = rows
        .iter()
        .map(|row| match row.get("ntarTextCntn") {
            None | Some(Value::Null) => Some(None),
            Some(Value::String(html)) => Some(Some(html.as_str())),
            Some(_) => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let total: usize = cells.iter().flatten().map(|html| html.len()).sum();
    if total > MAX_HTML_BYTES {
        return None;
    }
    let parts: Vec<String> = cells
        .into_iter()
        .flatten()
        .filter(|html| !html.trim().is_empty())
        .map(html_to_text)
        .filter(|text| !text.is_empty())
        .collect();
    Some((!parts.is_empty()).then(|| parts.join("\n")))
}
