//! 문서번호로 상세 조회(`--number`, cli-spec.md 7절, source-interface.md 7절).

use serde::{Serialize, Serializer};

use super::detail::{MAX_CHARS_LIMIT, check_related_limit};
use serde_json::{Value, json};

use super::codes;
use super::{Document, RelatedPage};
use super::{
    Group, NtsClient, NtsType, SEARCH_ACTION_ID, SEARCH_TTL_MS, invalid, page_rows, str_field,
    strip_highlight,
};
use crate::http::Transport;
use crate::model::{CodeName, DateValue};
use crate::{Error, NotFoundTarget};

/// 문서번호가 일치한 문서 하나. 출력 계약 `$defs/candidate`.
/// 사건번호가 같은 후보를 가릴 수 있게 생산일자와 생산기관을 함께 둔다(#12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub id: String,
    pub document_number: String,
    pub group: Group,
    #[serde(rename = "type")]
    pub nts_type: Option<NtsType>,
    pub type_code: String,
    pub title: String,
    pub produced_date: DateValue,
    pub producing_org: Option<CodeName>,
}

/// 확인한 컬렉션 하나. 출력 계약 `details_lookup_incomplete.checked[]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckedCollection {
    #[serde(serialize_with = "collection_name")]
    pub collection: Group,
    pub rows: u32,
    pub complete: bool,
}

fn collection_name<S: Serializer>(group: &Group, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(group.collection())
}

/// 한 쪽의 행 수. 이 수와 같으면 다음 쪽이 있을 수 있다.
const PAGE_ROWS: usize = 50;
/// 한 컬렉션에서 확인하는 최대 쪽 수.
const MAX_PAGES: u32 = 2;

/// 한 컬렉션을 확인한 결과.
struct Checked {
    matches: Vec<Candidate>,
    rows: u32,
    complete: bool,
}

/// 입력과 결과 문서번호를 견줄 때 쓰는 형태. 강조 표시, 모든 공백, `-`를 지운다.
fn normalize(number: &str) -> String {
    strip_highlight(number)
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

fn incomplete(number: &str, checked: Vec<(Group, &Checked)>, candidates: Vec<Candidate>) -> Error {
    Error::LookupIncomplete {
        number: number.to_string(),
        checked: checked
            .into_iter()
            .map(|(collection, c)| CheckedCollection {
                collection,
                rows: c.rows,
                complete: c.complete,
            })
            .collect(),
        candidates,
    }
}

fn other(group: Group) -> Group {
    match group {
        Group::Ruling => Group::Precedent,
        Group::Precedent => Group::Ruling,
    }
}

impl<T: Transport> NtsClient<T> {
    /// `--number`로 상세를 읽는다. 검색은 최대 4회, 상세는 1회 보낸다.
    pub fn get_by_number(
        &self,
        group: Group,
        number: &str,
        max_chars: usize,
        offset: usize,
        related: RelatedPage,
    ) -> Result<Document, Error> {
        let number = number.trim();
        if number.is_empty() {
            return Err(invalid(
                "--number",
                number,
                "문서번호는 1자 이상이어야 한다",
            ));
        }
        if !(1..=MAX_CHARS_LIMIT).contains(&max_chars) {
            return Err(invalid(
                "--max-chars",
                max_chars.to_string(),
                "1 이상 200000 이하여야 한다",
            ));
        }
        check_related_limit(related.limit)?;
        let checked = self.check_collection(group, number)?;
        match checked.matches.as_slice() {
            [_, _, ..] => Err(Error::Ambiguous {
                number: number.to_string(),
                complete: checked.complete,
                candidates: checked.matches,
            }),
            [only] if checked.complete => self.get_by_id(&only.id, max_chars, offset, related),
            [_] => Err(incomplete(
                number,
                vec![(group, &checked)],
                checked.matches.clone(),
            )),
            // 한도에 걸려 부재를 확정하지 못하면 다른 그룹은 보지 않는다.
            [] if !checked.complete => Err(incomplete(number, vec![(group, &checked)], vec![])),
            [] => {
                let other_group = other(group);
                let other_checked = self.check_collection(other_group, number)?;
                if !other_checked.matches.is_empty() {
                    return Err(Error::TypeMismatch {
                        expected_group: group,
                        actual_group: other_group,
                        candidates: other_checked.matches,
                    });
                }
                if other_checked.complete {
                    return Err(Error::NotFound {
                        target: NotFoundTarget::DocumentNumber {
                            number: number.to_string(),
                        },
                    });
                }
                Err(incomplete(
                    number,
                    vec![(group, &checked), (other_group, &other_checked)],
                    vec![],
                ))
            }
        }
    }

    /// 한 컬렉션을 문서번호로 검색해 정확히 일치한 행을 모은다. 최대 `MAX_PAGES`쪽을 본다.
    fn check_collection(&self, group: Group, number: &str) -> Result<Checked, Error> {
        let wanted = normalize(number);
        let mut checked = Checked {
            matches: Vec::new(),
            rows: 0,
            complete: false,
        };
        for page in 1..=MAX_PAGES {
            let param_data = json!({
                "startCount": page,
                "viewCount": PAGE_ROWS,
                "schDtBase": "DCM_RGT_DTM",
                "bltnStrtDt": "",
                "bltnEndDt": "",
                "collectionName": group.collection(),
                "dcmClCdCtl": [],
                "icldVcbCtl": [number],
                "exclVcbCtl": [],
                "ntstTlawClCdList": [],
                "sortField": "DCM_RGT_DTM/DESC",
            });
            let (data, meta, pending) =
                self.action(SEARCH_ACTION_ID, &param_data, SEARCH_TTL_MS)?;
            let page = page_rows(&data, PAGE_ROWS, &meta)?;
            for entry in &page.rows {
                let candidate = parse_row(entry.get("dcm").unwrap_or(&Value::Null), group)
                    .ok_or_else(|| meta.unexpected())?;
                // 쪽 사이에서 같은 문서가 두 쪽에 나올 수 있다. 같은 ID는 한 번만 센다.
                // 문서번호가 빈 행(실측: 문서구분 `31`)은 견줄 번호가 없으므로 후보가 아니다. 확인한 행 수에는 넣는다.
                let found = normalize(&candidate.document_number);
                if !found.is_empty()
                    && found == wanted
                    && !checked.matches.iter().any(|m| m.id == candidate.id)
                {
                    checked.matches.push(candidate);
                }
            }
            // 쪽 해석이 끝났으니 저장한다.
            pending.commit();
            // 확인한 행 수와 마지막 쪽 판정은 원천이 보낸 행 수로 한다. 중복을 뺀 수로 하면 가득 찬 쪽을 끝으로 오판한다.
            checked.rows = checked
                .rows
                .saturating_add(u32::try_from(page.raw).unwrap_or(u32::MAX));
            if page.raw < PAGE_ROWS {
                checked.complete = true;
                break;
            }
        }
        Ok(checked)
    }
}

/// 검색 행 하나를 후보로 바꾼다. 필수 필드가 없거나 형식이 다르면 `None`.
/// 문서번호는 키가 있으면 빈 문자열도 받는다. 대조는 `check_collection`이 한다.
/// 문서 구분은 거르지 않는다(유형 필터 없이 검색하므로). 표에 없는 코드는 `type`이 `None`이다.
fn parse_row(dcm: &Value, group: Group) -> Option<Candidate> {
    let required = |key: &str| {
        str_field(dcm, key)
            .map(strip_highlight)
            .filter(|s| !s.is_empty())
    };
    let id = str_field(dcm, "DOC_ID")?;
    let code = str_field(dcm, "NTST_DCM_CL_CD")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Candidate {
        id: id.to_string(),
        document_number: str_field(dcm, "NTST_DCM_DSCM_CNTN").map(strip_highlight)?,
        group,
        nts_type: NtsType::from_code(code),
        type_code: code.to_string(),
        title: required("TTL")?,
        produced_date: DateValue::from_source(str_field(dcm, "DCM_RGT_DTM")?),
        producing_org: str_field(dcm, "NTST_DCM_SRCS_ORGN_CL_CD")
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(|code| codes::producing_org(code.to_string())),
    })
}
