//! 국세 상세 조회(`ASIQTB002PR01`, source-interface.md 6절, output-contract.md 4절).

use serde::Serialize;
use serde_json::{Value, json};

use super::codes::{self, decision_type_name};
use super::{
    DETAIL_TTL_MS, DOCUMENT_URL, Group, Meta, NtsClient, NtsType, TaxCategory, invalid, str_field,
    strip_highlight,
};
use crate::html_text::{MAX_HTML_BYTES, html_to_text};
use crate::http::Transport;
use crate::model::{CodeName, DateValue, FullText, LocalDateTime};
use crate::{Error, NotFoundTarget};

const DETAIL_ACTION_ID: &str = "ASIQTB002PR01";
pub(super) const MAX_CHARS_LIMIT: usize = 200_000;
/// `--related-limit`의 기본값. 1.3까지 `related_documents`에 고정으로 넣던 건수와 같다.
pub const DEFAULT_RELATED_LIMIT: usize = 20;
/// `--related-limit`의 최댓값.
pub const MAX_RELATED_LIMIT: usize = 1000;
/// 원천이 `ntstDcmCntn`에 안내 문장만 줄 때의 문장 목록. 정확히 같을 때만 `notice_only`다.
/// 판례는 #1에서, 심사청구는 2026-11-21(#12) 실측에서 본 문장이다.
const NOTICE_ONLY: [&str; 2] = [
    "판결 내용은 붙임과 같습니다.",
    "결정내용은 붙임과 같습니다.",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConclusionStatus {
    Provided,
    NoticeOnly,
    NotProvided,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conclusion {
    pub status: ConclusionStatus,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedLaw {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedDocument {
    pub id: String,
    pub document_number: String,
    pub produced_date: DateValue,
    /// 심급구분(`ntstDcmIntcClCd`). 이름은 공통코드 19374에서 찾는다.
    pub instance: Option<CodeName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedDocuments {
    pub total: usize,
    pub offset: usize,
    pub returned: usize,
    /// 이번 쪽 뒤에 남은 항목이 있으면 `true`.
    pub truncated: bool,
    pub next_offset: Option<usize>,
    pub items: Vec<RelatedDocument>,
}

/// `related_documents`에 담을 범위(`--related-offset`, `--related-limit`). 출력 계약 4절.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelatedPage {
    pub offset: usize,
    pub limit: usize,
}

impl Default for RelatedPage {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: DEFAULT_RELATED_LIMIT,
        }
    }
}

/// 국세 상세 문서. 필드 이름은 출력 계약 `$defs/document`와 같다.
///
/// `group`·`nts_type`·`type_name`은 문서구분 코드가 유형 표에 없으면 `None`이다(그 판정은 CLI가 한다).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Document {
    pub id: String,
    pub document_number: String,
    pub group: Option<Group>,
    #[serde(rename = "type")]
    pub nts_type: Option<NtsType>,
    pub type_code: String,
    pub type_name: Option<&'static str>,
    pub title: String,
    pub summary: Option<String>,
    pub conclusion: Conclusion,
    /// `name`은 세목 코드표(`TaxCategory`)에서 찾고, 표에 없는 코드면 `None`이다.
    pub tax_category: Option<CodeName>,
    pub decision_type_code: Option<String>,
    /// 결정구분 코드의 이름(공통코드 19375). 코드가 없거나 표에 없으면 `None`.
    pub decision_type_name: Option<&'static str>,
    /// 심급구분(`ntstDcmIntcClCd`). 이름은 공통코드 19374에서 찾는다.
    pub instance: Option<CodeName>,
    pub producing_org: Option<CodeName>,
    pub produced_date: DateValue,
    pub registered_at: Option<LocalDateTime>,
    pub related_laws: Vec<RelatedLaw>,
    pub related_documents: RelatedDocuments,
    /// 첨부는 해석하지 않으므로 항상 `None`(직렬화하면 `null`).
    pub attachments: Option<()>,
    pub full_text: FullText,
    pub url: String,
}

impl<T: Transport> NtsClient<T> {
    /// `--id`로 상세를 읽는다. 본문은 `offset`글자부터 `max_chars`글자까지,
    /// 관련 문서는 `related`가 가리키는 범위만 담는다.
    pub fn get_by_id(
        &self,
        id: &str,
        max_chars: usize,
        offset: usize,
        related: RelatedPage,
    ) -> Result<Document, Error> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid("--id", id, "숫자로 된 문서 ID여야 한다"));
        }
        if !(1..=MAX_CHARS_LIMIT).contains(&max_chars) {
            return Err(invalid(
                "--max-chars",
                max_chars.to_string(),
                "1 이상 200000 이하여야 한다",
            ));
        }
        check_related_limit(related.limit)?;
        let param_data = json!({"dcmDVO": {"ntstDcmId": id}});
        let (data, meta, pending) = self.action(DETAIL_ACTION_ID, &param_data, DETAIL_TTL_MS)?;
        match data.get("dcmDVO") {
            Some(Value::Null) => Err(Error::NotFound {
                target: NotFoundTarget::Document { id: id.to_string() },
            }),
            Some(dcm) => {
                let document = parse_document(&data, dcm, max_chars, offset, related, &meta)?;
                // 원천이 다른 문서를 돌려주면 요청한 문서인 것처럼 내보내지 않는다.
                if document.id != id {
                    return Err(meta.unexpected());
                }
                pending.commit();
                Ok(document)
            }
            None => Err(meta.unexpected()),
        }
    }
}

/// 앞뒤 공백을 지운 문자열. 비어 있으면 `None`.
fn text_field(obj: &Value, key: &str) -> Option<String> {
    str_field(obj, key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn highlight_field(obj: &Value, key: &str) -> Option<String> {
    str_field(obj, key)
        .map(strip_highlight)
        .filter(|s| !s.is_empty())
}

fn parse_document(
    data: &Value,
    dcm: &Value,
    max_chars: usize,
    offset: usize,
    related: RelatedPage,
    meta: &Meta,
) -> Result<Document, Error> {
    let bad = || meta.unexpected();
    let id = text_field(dcm, "ntstDcmId")
        .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(bad)?;
    let type_code = text_field(dcm, "ntstDcmClCd").ok_or_else(bad)?;
    let nts_type = NtsType::from_code(&type_code);
    let document = Document {
        document_number: highlight_field(dcm, "ntstDcmDscmCntn").ok_or_else(bad)?,
        group: nts_type.map(NtsType::group),
        nts_type,
        type_name: nts_type.map(NtsType::name),
        title: highlight_field(dcm, "ntstDcmTtl").ok_or_else(bad)?,
        summary: highlight_field(dcm, "ntstDcmGistCntn"),
        conclusion: conclusion(str_field(dcm, "ntstDcmCntn")),
        tax_category: text_field(dcm, "ntstTlawClCd").map(|code| {
            let name = TaxCategory::from_code(&code).map(|t| t.name().to_string());
            CodeName { code, name }
        }),
        decision_type_name: str_field(dcm, "ntstDcmDcsClCd")
            .map(str::trim)
            .and_then(decision_type_name),
        decision_type_code: text_field(dcm, "ntstDcmDcsClCd"),
        instance: text_field(dcm, "ntstDcmIntcClCd").map(codes::instance),
        producing_org: text_field(dcm, "ntstDcmSrcsOrgnClCd").map(codes::producing_org),
        produced_date: text_field(dcm, "ntstDcmRgtDt")
            .map(|raw| DateValue::from_source(&raw))
            .ok_or_else(bad)?,
        registered_at: text_field(dcm, "frsRgtDtm").map(|raw| LocalDateTime::from_source(&raw)),
        related_laws: related_laws(data).ok_or_else(bad)?,
        related_documents: related_documents(data, related, meta)?,
        attachments: None,
        full_text: FullText::slice(
            html_text(data).ok_or_else(bad)?.as_deref(),
            offset,
            max_chars,
        )?,
        url: format!("{DOCUMENT_URL}{id}"),
        type_code,
        id,
    };
    Ok(document)
}

fn conclusion(raw: Option<&str>) -> Conclusion {
    let text = raw.map(str::trim).filter(|s| !s.is_empty());
    let status = match text {
        None => ConclusionStatus::NotProvided,
        Some(text) if NOTICE_ONLY.contains(&text) => ConclusionStatus::NoticeOnly,
        Some(_) => ConclusionStatus::Provided,
    };
    Conclusion {
        status,
        text: text.map(str::to_string),
    }
}

/// 목록이 `null`이거나 없으면 빈 목록이고, 배열이 아니면 `None`.
fn list<'a>(data: &'a Value, key: &str) -> Option<&'a [Value]> {
    match data.get(key) {
        None | Some(Value::Null) => Some(&[]),
        Some(Value::Array(items)) => Some(items),
        Some(_) => None,
    }
}

fn related_laws(data: &Value) -> Option<Vec<RelatedLaw>> {
    Some(
        list(data, "dcmRltnStttList")?
            .iter()
            .filter_map(|law| text_field(law, "ntstTextNm"))
            .map(|name| RelatedLaw { name })
            .collect(),
    )
}

/// `--related-limit`이 1 이상 [`MAX_RELATED_LIMIT`] 이하인지 요청 전에 본다.
pub(super) fn check_related_limit(limit: usize) -> Result<(), Error> {
    if (1..=MAX_RELATED_LIMIT).contains(&limit) {
        return Ok(());
    }
    Err(invalid(
        "--related-limit",
        limit.to_string(),
        "1 이상 1000 이하여야 한다",
    ))
}

/// `page`가 가리키는 범위만 해석한다. 그 안에서 ID·문서번호·생산일자가 빠진 행이 있으면 구조 오류다.
/// 0보다 큰 `page.offset`이 전체 건수 이상이면 `InvalidArgument`다(본문 `--offset`과 같은 규칙).
fn related_documents(
    data: &Value,
    page: RelatedPage,
    meta: &Meta,
) -> Result<RelatedDocuments, Error> {
    let rows = list(data, "trilPsagList").ok_or_else(|| meta.unexpected())?;
    if page.offset > 0 && page.offset >= rows.len() {
        return Err(invalid(
            "--related-offset",
            page.offset.to_string(),
            &format!("관련 문서는 {}건이다", rows.len()),
        ));
    }
    let items = rows
        .iter()
        .skip(page.offset)
        .take(page.limit)
        .map(|row| {
            Some(RelatedDocument {
                id: text_field(row, "ntstDcmId")
                    .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))?,
                document_number: highlight_field(row, "ntstDcmDscmCntn")?,
                produced_date: DateValue::from_source(&text_field(row, "ntstDcmRgtDt")?),
                instance: text_field(row, "ntstDcmIntcClCd").map(codes::instance),
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| meta.unexpected())?;
    let end = page.offset + items.len();
    let truncated = end < rows.len();
    Ok(RelatedDocuments {
        total: rows.len(),
        offset: page.offset,
        returned: items.len(),
        truncated,
        next_offset: truncated.then_some(end),
        items,
    })
}

/// `dcmFleTy`가 `html`인 본문 파일을 텍스트로 바꾼다.
/// 바깥 `None`은 구조 오류다: 목록이 배열이 아니거나, 본문이 [`MAX_HTML_BYTES`]보다 길다.
/// 안쪽 `None`은 원천이 본문을 주지 않은 것이고(목록이 없거나, html 항목이나 `dcmFleByte`가 없음),
/// 빈 문자열 본문은 `Some("")`로 provided가 된다(출력 계약 5절).
fn html_text(data: &Value) -> Option<Option<String>> {
    let html = list(data, "dcmHwpEditorDVOList")?
        .iter()
        .find(|file| str_field(file, "dcmFleTy") == Some("html"))
        .and_then(|file| str_field(file, "dcmFleByte"));
    match html {
        Some(html) if html.len() > MAX_HTML_BYTES => None,
        html => Some(html.map(html_to_text)),
    }
}
