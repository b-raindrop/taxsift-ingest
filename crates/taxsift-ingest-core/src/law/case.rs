//! 판례(`target=prec`, 데이터출처 `대법원`)와 헌재결정례(`target=detc`) 조회(#60, cli-spec.md 8절).

use serde::Serialize;

use serde_json::Value;

use super::{
    Body, LawClient, LawTextPart, collection_rows, invalid, optional_text, text_field,
    validate_max_chars, validate_page_limit,
};
use crate::Error;
use crate::NotFoundTarget;
use crate::http::Transport;
use crate::model::{DateValue, FullText, FullTextStatus, Pagination};

/// `--type`. 출력에는 소문자 이름으로 나온다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CaseType {
    Court,
    Constitutional,
}

impl CaseType {
    /// `--type` 값. 출력의 `type`과 같다.
    pub fn as_str(self) -> &'static str {
        match self {
            CaseType::Court => "court",
            CaseType::Constitutional => "constitutional",
        }
    }

    /// 원천 `target` 값이자 `lookup_incomplete`의 `collection`.
    pub fn collection(self) -> &'static str {
        match self {
            CaseType::Court => "prec",
            CaseType::Constitutional => "detc",
        }
    }

    fn search_top(self) -> &'static str {
        match self {
            CaseType::Court => "PrecSearch",
            CaseType::Constitutional => "DetcSearch",
        }
    }

    fn row_key(self) -> &'static str {
        match self {
            CaseType::Court => "prec",
            CaseType::Constitutional => "Detc",
        }
    }

    fn list_id_key(self) -> &'static str {
        match self {
            CaseType::Court => "판례일련번호",
            CaseType::Constitutional => "헌재결정례일련번호",
        }
    }

    fn service_top(self) -> &'static str {
        match self {
            CaseType::Court => "PrecService",
            CaseType::Constitutional => "DetcService",
        }
    }

    fn body_id_key(self) -> &'static str {
        match self {
            CaseType::Court => "판례정보일련번호",
            CaseType::Constitutional => "헌재결정례일련번호",
        }
    }

    /// 판결요지(헌재는 결정요지).
    fn summary_key(self) -> &'static str {
        match self {
            CaseType::Court => "판결요지",
            CaseType::Constitutional => "결정요지",
        }
    }

    /// 판결문 전문(헌재는 전문).
    fn full_text_key(self) -> &'static str {
        match self {
            CaseType::Court => "판례내용",
            CaseType::Constitutional => "전문",
        }
    }

    fn date_key(self) -> &'static str {
        match self {
            CaseType::Court => "선고일자",
            CaseType::Constitutional => "종국일자",
        }
    }
}

/// `--scope`. `Body`만 `search=2`를 보낸다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseScope {
    Name,
    Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseItem {
    #[serde(rename = "type")]
    pub case_type: CaseType,
    pub id: String,
    pub case_number: String,
    pub case_name: String,
    pub court_name: Option<String>,
    pub decided_date: DateValue,
    pub decision_type: Option<String>,
    pub case_type_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseSearchResult {
    pub items: Vec<CaseItem>,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseDocument {
    pub case: CaseItem,
    pub holdings: LawTextPart,
    pub summary: LawTextPart,
    pub referenced_provisions: LawTextPart,
    pub referenced_cases: LawTextPart,
    pub target_provisions: Option<LawTextPart>,
    pub full_text: FullText,
}

/// 검색어를 앞뒤 공백을 지운 값으로 돌려준다. 1자 이상 200자 이하, `--page` 1~1000, `--limit` 1~100.
pub fn validate_case_search(query: &str, page: u32, limit: u32) -> Result<&str, Error> {
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return Err(invalid(
            "<QUERY>",
            query,
            "공백을 지운 뒤 1자 이상 200자 이하여야 한다",
        ));
    }
    validate_page_limit(page, limit)?;
    Ok(trimmed)
}

/// `--id`는 숫자 1자 이상 10자 이하. 앞의 0을 지우지 않는다.
pub fn validate_case_id(id: &str) -> Result<(), Error> {
    if (1..=10).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    Err(invalid("--id", id, "숫자 1자 이상 10자 이하여야 한다"))
}

/// `--number`에서 공백을 모두 지운 값. 지운 뒤 1자 이상 50자 이하여야 한다.
pub fn normalize_case_number(number: &str) -> Result<String, Error> {
    let compact: String = number.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() || compact.chars().count() > 50 {
        return Err(invalid(
            "--number",
            number,
            "공백을 모두 지운 뒤 1자 이상 50자 이하여야 한다",
        ));
    }
    Ok(compact)
}

/// 원천 날짜. 목록은 `YYYY.MM.DD`, 본문은 `YYYYMMDD`다. `raw`는 원천 값 그대로 둔다.
fn case_date(raw: &str) -> DateValue {
    let b = raw.as_bytes();
    let dotted = b.len() == 10 && b[4] == b'.' && b[7] == b'.';
    let value = if dotted {
        let compact: Option<String> = (|| {
            let mut compact = String::with_capacity(8);
            compact.push_str(raw.get(0..4)?);
            compact.push_str(raw.get(5..7)?);
            compact.push_str(raw.get(8..10)?);
            Some(compact)
        })();
        compact.and_then(|compact| DateValue::from_source(&compact).value)
    } else {
        DateValue::from_source(raw).value
    };
    DateValue {
        value,
        raw: raw.to_string(),
    }
}

/// `<br/>`(`<br>`, `<br />`, 대소문자 무관)를 줄바꿈으로 바꾸고, 줄마다 앞뒤 공백을 지우고 빈 줄을 뺀다.
/// 그 밖의 글자는 바꾸지 않는다.
fn clean_text(raw: &str) -> String {
    let mut broken = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        broken.push_str(&rest[..start]);
        let tag = &rest[start..];
        match break_tag_len(tag) {
            Some(len) => {
                broken.push('\n');
                rest = &tag[len..];
            }
            None => {
                broken.push('<');
                rest = &tag[1..];
            }
        }
    }
    broken.push_str(rest);
    let mut out = String::with_capacity(broken.len());
    for line in broken.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

/// `tag`가 `<br>`, `<br/>`, `<br />`(대소문자 무관)로 시작하면 그 길이.
fn break_tag_len(tag: &str) -> Option<usize> {
    let bytes = tag.as_bytes();
    if bytes.len() < 4 || !bytes[1..3].eq_ignore_ascii_case(b"br") {
        return None;
    }
    let mut i = 3;
    while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
        i += 1;
    }
    if bytes.get(i) == Some(&b'/') {
        i += 1;
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
    }
    (bytes.get(i) == Some(&b'>')).then_some(i + 1)
}

/// 문자열 필드를 정리한 값. 없거나 `null`이면 `Some(None)`, 문자열이 아니면 `None`(구조 오류)이다.
fn cleaned_field(doc: &Value, key: &str) -> Option<Option<String>> {
    match doc.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(clean_text(s))),
        Some(_) => None,
    }
}

/// 본문 항목. 없거나 정리한 뒤 비면 `not_provided`다.
fn case_part(doc: &Value, key: &str) -> Option<LawTextPart> {
    let text = cleaned_field(doc, key)?.filter(|text| !text.is_empty());
    let status = if text.is_some() {
        FullTextStatus::Provided
    } else {
        FullTextStatus::NotProvided
    };
    Some(LawTextPart { status, text })
}

/// 목록 행 하나. `id_key`는 목록과 본문이 다르다.
fn case_item(case_type: CaseType, row: &Value, id_key: &str) -> Option<CaseItem> {
    let court = case_type == CaseType::Court;
    // 이 값은 다음 요청의 `ID`와 제안 명령에 들어가므로 `--id`와 같은 규칙으로 거른다.
    let id = text_field(row, id_key).filter(|id| validate_case_id(id).is_ok())?;
    Some(CaseItem {
        case_type,
        id: id.to_string(),
        case_number: text_field(row, "사건번호")?.to_string(),
        case_name: text_field(row, "사건명")?.to_string(),
        court_name: if court {
            optional_text(row, "법원명")
        } else {
            None
        },
        decided_date: case_date(text_field(row, case_type.date_key())?),
        decision_type: if court {
            optional_text(row, "판결유형")
        } else {
            None
        },
        case_type_name: optional_text(row, "사건종류명"),
    })
}

impl<T: Transport> LawClient<T> {
    /// 목록 요청. 법원 판결은 데이터출처 `대법원` 행만 받는다.
    fn case_list(
        &self,
        case_type: CaseType,
        extra: &[(&str, &str)],
    ) -> Result<(Body, Vec<CaseItem>, u64), Error> {
        let mut params = vec![("target", case_type.collection())];
        if case_type == CaseType::Court {
            params.push(("datSrcNm", "대법원"));
        }
        params.extend_from_slice(extra);
        let body = self.fetch("lawSearch.do", &params)?;
        let (total, rows) = collection_rows(&body, case_type.search_top(), case_type.row_key())?;
        // 받은 행이 전체 건수보다 많으면 원천이 요청대로 처리하지 않은 것이다.
        if rows.len() as u64 > total {
            return Err(body.unexpected());
        }
        let items = rows
            .iter()
            .map(|row| {
                case_item(case_type, row, case_type.list_id_key()).ok_or_else(|| body.unexpected())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.reject_echoed_oc(&body, &items)?;
        Ok((body, items, total))
    }

    pub fn case_search(
        &self,
        case_type: CaseType,
        query: &str,
        scope: CaseScope,
        page: u32,
        limit: u32,
    ) -> Result<CaseSearchResult, Error> {
        let query = validate_case_search(query, page, limit)?;
        let (display, page_text) = (limit.to_string(), page.to_string());
        let mut params = vec![("query", query)];
        if scope == CaseScope::Body {
            params.push(("search", "2"));
        }
        params.push(("display", &display));
        params.push(("page", &page_text));
        let (body, items, total) = self.case_list(case_type, &params)?;
        let returned = u32::try_from(items.len()).map_err(|_| body.unexpected())?;
        Ok(CaseSearchResult {
            pagination: Pagination::new(page, limit, returned, Some(total)),
            items,
        })
    }

    pub fn case_get_by_id(
        &self,
        case_type: CaseType,
        id: &str,
        max_chars: usize,
        offset: usize,
    ) -> Result<CaseDocument, Error> {
        validate_case_id(id)?;
        validate_max_chars(max_chars)?;
        self.case_document(case_type, id, max_chars, offset)
    }

    /// 검증을 마친 `id`의 본문을 읽는다.
    fn case_document(
        &self,
        case_type: CaseType,
        id: &str,
        max_chars: usize,
        offset: usize,
    ) -> Result<CaseDocument, Error> {
        let body = self.fetch(
            "lawService.do",
            &[("target", case_type.collection()), ("ID", id)],
        )?;
        let not_found = || Error::NotFound {
            target: NotFoundTarget::CaseId {
                case_type,
                id: id.to_string(),
            },
        };
        let object = body.value.as_object().ok_or_else(|| body.unexpected())?;
        let Some(doc) = object.get(case_type.service_top()) else {
            return Err(if object.contains_key("Law") {
                not_found()
            } else {
                body.unexpected()
            });
        };
        let case =
            case_item(case_type, doc, case_type.body_id_key()).ok_or_else(|| body.unexpected())?;
        let part = |key| case_part(doc, key).ok_or_else(|| body.unexpected());
        let holdings = part("판시사항")?;
        let summary = part(case_type.summary_key())?;
        let referenced_provisions = part("참조조문")?;
        let referenced_cases = part("참조판례")?;
        let target_provisions = (case_type == CaseType::Constitutional)
            .then(|| part("심판대상조문"))
            .transpose()?;
        let text =
            cleaned_field(doc, case_type.full_text_key()).ok_or_else(|| body.unexpected())?;
        // 인증키는 잘라 내기 전의 전체 본문에서 찾는다.
        self.reject_echoed_oc(
            &body,
            &(
                &case,
                &holdings,
                &summary,
                &referenced_provisions,
                &referenced_cases,
                &target_provisions,
                &text,
            ),
        )?;
        Ok(CaseDocument {
            case,
            holdings,
            summary,
            referenced_provisions,
            referenced_cases,
            target_provisions,
            full_text: FullText::slice(text.as_deref(), offset, max_chars)?,
        })
    }

    pub fn case_get_by_number(
        &self,
        case_type: CaseType,
        number: &str,
        max_chars: usize,
        offset: usize,
    ) -> Result<CaseDocument, Error> {
        let number = normalize_case_number(number)?;
        validate_max_chars(max_chars)?;
        let (_, items, total) =
            self.case_list(case_type, &[("nb", &number), ("display", "100")])?;
        let rows = items.len() as u64;
        let complete = rows == total;
        let matches: Vec<CaseItem> = items
            .into_iter()
            .filter(|item| {
                item.case_number
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .eq(number.chars())
            })
            .collect();
        match matches.len() {
            0 if complete => Err(Error::NotFound {
                target: NotFoundTarget::CaseNumber { case_type, number },
            }),
            1 if complete => self.case_document(case_type, &matches[0].id, max_chars, offset),
            0 | 1 => Err(Error::CaseLookupIncomplete {
                number,
                collection: case_type.collection(),
                rows,
                candidates: matches,
            }),
            _ => Err(Error::CaseAmbiguous {
                number,
                complete,
                candidates: matches,
            }),
        }
    }
}
