//! 열린국회정보 의안 Open API(#74). 명령과 판정은 docs/architecture/cli-spec.md 8절 "의안",
//! 출력 모양은 docs/architecture/output-contract.md 7절 "의안"을 따른다.
//!
//! 인증키(`KEY`)는 요청의 query로만 넣고 출력·오류에 남기지 않는다. 응답은 캐시하지 않는다.

use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::config::AssemblyKey;
use crate::diagnostics::Diagnostics;
use crate::http::{Request, Response, Transport};
use crate::law::text_leaks;
use crate::model::{DateValue, FullTextStatus, MAX_PAGE, Pagination, Source};
use crate::{Error, FormatReason, NotFoundTarget};

/// 운영 기본 주소.
pub const BASE_URL: &str = "https://open.assembly.go.kr";
/// 같은 원천 요청 사이의 최소 간격(cli-spec.md 12절).
pub const MIN_REQUEST_INTERVAL: Duration = Duration::from_secs(3);
/// 지원 대수(2026-11-29 결정).
pub const MIN_ASSEMBLY: u8 = 17;
pub const MAX_ASSEMBLY: u8 = 22;
/// `bill search --limit` 최댓값(실측 100).
pub const MAX_SEARCH_LIMIT: u32 = 100;
/// 포함 목록(`meetings`, `merged-bills`)의 쪽 크기와 최대 쪽 수.
pub const LIST_PAGE_SIZE: u32 = 100;
pub const MAX_LIST_PAGES: u32 = 5;

/// `--proposer-kind`. 원천 `PPSR_KND` 값 `의원`, `정부`, `위원장`과 대응한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProposerKind {
    Member,
    Government,
    CommitteeChair,
}

/// `--result`. 원천 `RGS_CONF_RSLT` 값 `가결`(부분 일치), `원안가결`, `수정가결`과 대응한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BillResultFilter {
    Passed,
    PassedOriginal,
    PassedAmended,
}

/// `bill get --include`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillPart {
    ProposalReason,
    Meetings,
    MergedBills,
}

/// `bill get`이 `unsupported`로 끝나는 이유.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BillUnsupportedReason {
    /// 의안의 대수가 지원 범위(17~22대) 밖이다.
    #[error("제{assembly}대는 지원 대수가 아니다")]
    AssemblyOutOfRange { assembly: u8 },
    /// 의안정보 통합 API(`ALLBILLV2`)에 없는 의안이다(본회의 수정안 등).
    #[error("의안정보 통합 API에 없는 의안이다")]
    NotInIntegratedApi,
}

/// `bill search`의 입력.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillSearchQuery {
    pub query: String,
    pub assembly: u8,
    pub proposer_kind: Option<ProposerKind>,
    pub result: Option<BillResultFilter>,
    pub page: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposer {
    pub kind: Option<ProposerKind>,
    pub kind_name: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Promulgation {
    pub law_name: Option<String>,
    pub date: Option<DateValue>,
    pub number: Option<String>,
}

/// `bill_item`. 원천은 `ALLBILLV2` 행이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillItem {
    pub id: String,
    pub bill_no: String,
    pub assembly: u8,
    pub name: String,
    pub bill_kind: Option<String>,
    pub proposer: Proposer,
    pub proposed_date: Option<DateValue>,
    pub committee: Option<String>,
    pub plenary_result: Option<String>,
    pub plenary_decided_date: Option<DateValue>,
    pub promulgation: Option<Promulgation>,
    pub detail_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillSearchResult {
    pub items: Vec<BillItem>,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewStage {
    pub referred_date: Option<DateValue>,
    pub presented_date: Option<DateValue>,
    pub processed_date: Option<DateValue>,
    pub result: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlenaryStage {
    pub presented_date: Option<DateValue>,
    pub decided_date: Option<DateValue>,
    pub meeting_name: Option<String>,
    pub result: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillProcess {
    pub committee: ReviewStage,
    pub judiciary_review: ReviewStage,
    pub plenary: PlenaryStage,
    pub government_transfer_date: Option<DateValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileLinks {
    pub hwp: Vec<String>,
    pub pdf: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportLinks {
    pub review_reports: FileLinks,
    pub legal_review_reports: FileLinks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillTextPart {
    pub status: FullTextStatus,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillList<T> {
    pub total: usize,
    pub items: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillMeeting {
    pub meeting_name: Option<String>,
    pub date: Option<DateValue>,
    pub result: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergedBill {
    pub id: String,
    pub bill_no: String,
    pub name: String,
    pub proposer_kind_name: Option<String>,
    pub proposer_name: Option<String>,
    pub proposed_date: Option<DateValue>,
    pub plenary_result: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillDocument {
    pub bill: BillItem,
    pub process: BillProcess,
    pub report_links: ReportLinks,
    pub proposal_reason: Option<BillTextPart>,
    pub meetings: Option<BillList<BillMeeting>>,
    pub merged_bills: Option<BillList<MergedBill>>,
}

/// 검색어 최대 글자 수(앞뒤 공백을 지운 뒤).
const MAX_QUERY_CHARS: usize = 200;
/// 단건 조회(`BILLRCPV2`, `BILLINFODETAIL`, `ALLBILLV2`, `BPMBILLSUMMARY`)의 쪽 크기.
const SINGLE_PAGE_SIZE: u32 = 10;
/// 의안ID 접두어. 뒤에 영문 대문자·숫자 30자가 온다(assembly-interface.md 6절).
const BILL_ID_PREFIXES: [&str; 3] = ["PRC_", "ARC_", "GOV_"];
const BILL_ID_BODY_LEN: usize = 30;
/// 15·16대 표본의 숫자 의안ID 최대 자릿수.
const MAX_NUMERIC_BILL_ID_LEN: usize = 10;

fn invalid(argument: &'static str, value: &str, reason: &str) -> Error {
    Error::InvalidArgument {
        argument,
        value: value.to_string(),
        reason: reason.to_string(),
    }
}

/// `bill search`의 정적 검증. 앞뒤 공백을 지운 검색어를 돌려준다.
pub fn validate_bill_search(
    query: &str,
    assembly: u8,
    page: u32,
    limit: u32,
) -> Result<&str, Error> {
    let trimmed = query.trim();
    let chars = trimmed.chars().count();
    if chars == 0 || chars > MAX_QUERY_CHARS {
        return Err(invalid(
            "<QUERY>",
            query,
            "앞뒤 공백을 지운 뒤 1자 이상 200자 이하여야 한다",
        ));
    }
    if !(MIN_ASSEMBLY..=MAX_ASSEMBLY).contains(&assembly) {
        return Err(invalid(
            "--assembly",
            &assembly.to_string(),
            "17 이상 22 이하여야 한다",
        ));
    }
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(invalid(
            "--page",
            &page.to_string(),
            "1 이상 1000 이하여야 한다",
        ));
    }
    if !(1..=MAX_SEARCH_LIMIT).contains(&limit) {
        return Err(invalid(
            "--limit",
            &limit.to_string(),
            "1 이상 100 이하여야 한다",
        ));
    }
    Ok(trimmed)
}

/// `bill get --id`의 정적 검증. 이 값은 다음 요청의 인자와 오류의 제안 명령에 들어간다.
pub fn validate_bill_id(id: &str) -> Result<(), Error> {
    if is_bill_id(id) {
        Ok(())
    } else {
        Err(invalid(
            "--id",
            id,
            "PRC_·ARC_·GOV_ 뒤에 영문 대문자·숫자 30자, 또는 숫자 1~10자여야 한다",
        ))
    }
}

fn is_bill_id(id: &str) -> bool {
    let prefixed = id.len() == BILL_ID_PREFIXES[0].len() + BILL_ID_BODY_LEN
        && id.is_ascii()
        && BILL_ID_PREFIXES.iter().any(|p| id.starts_with(p))
        && id[BILL_ID_PREFIXES[0].len()..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let numeric =
        (1..=MAX_NUMERIC_BILL_ID_LEN).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
    prefixed || numeric
}

/// 의안번호. 출력 계약 7절의 `bill_no`는 숫자 문자열이다.
fn is_bill_no(bill_no: &str) -> bool {
    !bill_no.is_empty() && bill_no.bytes().all(|b| b.is_ascii_digit())
}

impl ProposerKind {
    fn source_value(self) -> &'static str {
        match self {
            ProposerKind::Member => "의원",
            ProposerKind::Government => "정부",
            ProposerKind::CommitteeChair => "위원장",
        }
    }

    fn from_source(value: &str) -> Option<Self> {
        [
            ProposerKind::Member,
            ProposerKind::Government,
            ProposerKind::CommitteeChair,
        ]
        .into_iter()
        .find(|kind| kind.source_value() == value)
    }
}

impl BillResultFilter {
    fn source_value(self) -> &'static str {
        match self {
            BillResultFilter::Passed => "가결",
            BillResultFilter::PassedOriginal => "원안가결",
            BillResultFilter::PassedAmended => "수정가결",
        }
    }
}

/// 판정을 마친 응답 한 쪽. `rows`가 `None`이면 결과 없음(`INFO-200`)이다.
struct Page {
    status: u16,
    content_type: Option<String>,
    rows: Option<(u64, Vec<Value>)>,
}

impl Page {
    fn unexpected(&self) -> Error {
        Error::SourceFormat {
            system: Source::Assembly,
            http_status: Some(self.status),
            content_type: self.content_type.clone(),
            reason: FormatReason::UnexpectedStructure,
        }
    }
}

/// 열린국회정보 의안 클라이언트.
pub struct AssemblyClient<T: Transport> {
    transport: T,
    base_url: String,
    key: AssemblyKey,
    diagnostics: Option<Rc<Diagnostics>>,
}

impl<T: Transport> AssemblyClient<T> {
    pub fn new(transport: T, base_url: impl Into<String>, key: AssemblyKey) -> Self {
        Self {
            transport,
            base_url: base_url.into(),
            key,
            diagnostics: None,
        }
    }

    pub fn with_diagnostics(mut self, diagnostics: Rc<Diagnostics>) -> Self {
        self.diagnostics = Some(diagnostics);
        self
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// `ALLBILLV2`를 대수·의안명(부분 일치)·제안자 구분·본회의 결과로 거른다. 원천 읽기 1회.
    pub fn bill_search(&self, query: &BillSearchQuery) -> Result<BillSearchResult, Error> {
        let name = validate_bill_search(&query.query, query.assembly, query.page, query.limit)?;
        let mut params = vec![
            ("pIndex", query.page.to_string()),
            ("pSize", query.limit.to_string()),
            ("ERACO", eraco(query.assembly)),
            ("BILL_NM", name.to_string()),
        ];
        if let Some(kind) = query.proposer_kind {
            params.push(("PPSR_KND", kind.source_value().to_string()));
        }
        if let Some(result) = query.result {
            params.push(("RGS_CONF_RSLT", result.source_value().to_string()));
        }
        let page = self.fetch("ALLBILLV2", &params)?;
        let (total, rows) = page.rows.clone().unwrap_or_default();
        // 요청한 쪽 크기보다 많은 행은 원천이 요청을 따르지 않은 것이다. 출력 상한을 넘기지 않는다.
        if rows.len() as u64 > u64::from(query.limit) {
            return Err(page.unexpected());
        }
        let items = rows
            .iter()
            .map(|row| bill_item(row, query.assembly).ok_or_else(|| page.unexpected()))
            .collect::<Result<Vec<_>, _>>()?;
        let returned = u32::try_from(items.len()).map_err(|_| page.unexpected())?;
        Ok(BillSearchResult {
            pagination: Pagination::new(query.page, query.limit, returned, Some(total)),
            items,
        })
    }

    /// `BILLRCPV2`로 대수를 찾고 `ALLBILLV2`로 상세를 읽은 뒤, `parts`에 든 것만 더 읽는다(cli-spec.md 8절 "의안").
    pub fn bill_get(&self, id: &str, parts: &[BillPart]) -> Result<BillDocument, Error> {
        validate_bill_id(id)?;
        let assembly = self.assembly_of(id)?;
        let detail = self.fetch(
            "ALLBILLV2",
            &[
                ("pIndex", "1".to_string()),
                ("pSize", SINGLE_PAGE_SIZE.to_string()),
                ("ERACO", eraco(assembly)),
                ("BILL_ID", id.to_string()),
            ],
        )?;
        let not_integrated = || Error::BillUnsupported {
            id: id.to_string(),
            reason: BillUnsupportedReason::NotInIntegratedApi,
        };
        let rows = detail
            .rows
            .as_ref()
            .map(|(_, rows)| rows.as_slice())
            .unwrap_or_default();
        let matching: Vec<&Value> = rows
            .iter()
            .filter(|row| text(row, "BILL_ID").as_deref() == Some(id))
            .collect();
        let row = match matching.as_slice() {
            [] => return Err(not_integrated()),
            [row] => *row,
            _ => return Err(detail.unexpected()),
        };
        let bill = bill_item(row, assembly).ok_or_else(|| detail.unexpected())?;

        let proposal_reason = parts
            .contains(&BillPart::ProposalReason)
            .then(|| self.proposal_reason(id, &bill.bill_no))
            .transpose()?;
        let meetings = parts
            .contains(&BillPart::Meetings)
            .then(|| self.meetings(id))
            .transpose()?;
        let merged_bills = parts
            .contains(&BillPart::MergedBills)
            .then(|| self.merged_bills(id, assembly))
            .transpose()?;
        Ok(BillDocument {
            process: process(row),
            report_links: report_links(row),
            bill,
            proposal_reason,
            meetings,
            merged_bills,
        })
    }

    /// 의안의 대수. 접수목록에 없으면 의안 상세로 없는 의안과 다루지 않는 의안을 가른다.
    fn assembly_of(&self, id: &str) -> Result<u8, Error> {
        let single = |service: &str| {
            self.fetch(
                service,
                &[
                    ("pIndex", "1".to_string()),
                    ("pSize", SINGLE_PAGE_SIZE.to_string()),
                    ("BILL_ID", id.to_string()),
                ],
            )
        };
        let receipt = single("BILLRCPV2")?;
        let Some((_, rows)) = &receipt.rows else {
            let detail = single("BILLINFODETAIL")?;
            return match &detail.rows {
                None => Err(Error::NotFound {
                    target: NotFoundTarget::Bill { id: id.to_string() },
                }),
                Some((_, rows)) if matches!(rows.as_slice(), [row] if text(row, "BILL_ID").as_deref() == Some(id)) => {
                    Err(Error::BillUnsupported {
                        id: id.to_string(),
                        reason: BillUnsupportedReason::NotInIntegratedApi,
                    })
                }
                Some(_) => Err(detail.unexpected()),
            };
        };
        let [row] = rows.as_slice() else {
            return Err(receipt.unexpected());
        };
        if text(row, "BILL_ID").as_deref() != Some(id) {
            return Err(receipt.unexpected());
        }
        let assembly = text(row, "ERACO")
            .as_deref()
            .and_then(parse_eraco)
            .ok_or_else(|| receipt.unexpected())?;
        if !(MIN_ASSEMBLY..=MAX_ASSEMBLY).contains(&assembly) {
            return Err(Error::BillUnsupported {
                id: id.to_string(),
                reason: BillUnsupportedReason::AssemblyOutOfRange { assembly },
            });
        }
        Ok(assembly)
    }

    fn proposal_reason(&self, id: &str, bill_no: &str) -> Result<BillTextPart, Error> {
        let page = self.fetch(
            "BPMBILLSUMMARY",
            &[
                ("pIndex", "1".to_string()),
                ("pSize", SINGLE_PAGE_SIZE.to_string()),
                ("BILL_NO", bill_no.to_string()),
            ],
        )?;
        let text = page
            .rows
            .as_ref()
            .and_then(|(_, rows)| {
                rows.iter()
                    .find(|row| text(row, "BILL_ID").as_deref() == Some(id))
            })
            .and_then(|row| row.get("SUMMARY").and_then(Value::as_str))
            .map(clean_lines)
            .filter(|text| !text.is_empty());
        Ok(BillTextPart {
            status: if text.is_some() {
                FullTextStatus::Provided
            } else {
                FullTextStatus::NotProvided
            },
            text,
        })
    }

    fn meetings(&self, id: &str) -> Result<BillList<BillMeeting>, Error> {
        self.list("BILLJUDGECONF", &[("BILL_ID", id.to_string())], |row| {
            (text(row, "BILL_ID").as_deref() == Some(id)).then(|| BillMeeting {
                meeting_name: text(row, "JRCMIT_CONF_NM"),
                date: date(row, "JRCMIT_CONF_DT"),
                result: text(row, "JRCMIT_CONF_RSLT"),
            })
        })
    }

    fn merged_bills(&self, id: &str, assembly: u8) -> Result<BillList<MergedBill>, Error> {
        self.list(
            "TVBPMBILL11",
            &[
                ("AGE", assembly.to_string()),
                ("BILL_ID_REF", id.to_string()),
            ],
            |row| {
                Some(MergedBill {
                    id: text(row, "BILL_ID").filter(|id| is_bill_id(id))?,
                    bill_no: text(row, "BILL_NO").filter(|no| is_bill_no(no))?,
                    name: text(row, "BILL_NAME")?,
                    proposer_kind_name: text(row, "PROPOSER_KIND"),
                    proposer_name: text(row, "PROPOSER"),
                    proposed_date: date(row, "PROPOSE_DT"),
                    plenary_result: text(row, "PROC_RESULT_CD"),
                })
            },
        )
    }

    /// 포함 목록을 `LIST_PAGE_SIZE`행씩 끝까지 받는다. 끝까지 받지 못하거나 쪽이 어긋나면 일부를 내지 않는다.
    fn list<I>(
        &self,
        service: &str,
        params: &[(&str, String)],
        item: impl Fn(&Value) -> Option<I>,
    ) -> Result<BillList<I>, Error> {
        let max_rows = u64::from(LIST_PAGE_SIZE * MAX_LIST_PAGES);
        let mut items = Vec::new();
        let mut expected_total = None;
        for page_no in 1..=MAX_LIST_PAGES {
            let mut all = vec![
                ("pIndex", page_no.to_string()),
                ("pSize", LIST_PAGE_SIZE.to_string()),
            ];
            all.extend(params.iter().map(|(k, v)| (*k, v.clone())));
            let page = self.fetch(service, &all)?;
            let Some((total, rows)) = &page.rows else {
                return if page_no == 1 {
                    Ok(BillList { total: 0, items })
                } else {
                    Err(page.unexpected())
                };
            };
            let total = *total;
            if expected_total.is_some_and(|t| t != total)
                || total > max_rows
                || rows.len() > LIST_PAGE_SIZE as usize
                || (rows.is_empty() && total > 0)
            {
                return Err(page.unexpected());
            }
            expected_total = Some(total);
            for row in rows {
                items.push(item(row).ok_or_else(|| page.unexpected())?);
            }
            let received = items.len() as u64;
            if received > total {
                return Err(page.unexpected());
            }
            if received == total {
                return Ok(BillList {
                    total: items.len(),
                    items,
                });
            }
        }
        // MAX_LIST_PAGES쪽을 받고도 전체 건수에 이르지 못했다.
        Err(Error::SourceFormat {
            system: Source::Assembly,
            http_status: None,
            content_type: None,
            reason: FormatReason::UnexpectedStructure,
        })
    }

    /// 요청을 보내고 cli-spec.md 8절 "의안"의 응답 판정을 한다. 인증키는 `KEY` query로만 넣는다.
    fn fetch(&self, service: &str, params: &[(&str, String)]) -> Result<Page, Error> {
        let mut request = Request::get(format!(
            "{}/portal/openapi/{service}",
            self.base_url.trim_end_matches('/')
        ))
        .query("KEY", self.key.expose())
        .query("Type", "json");
        for (key, value) in params {
            request = request.query(*key, value.as_str());
        }
        let response = self
            .transport
            .send(&request)
            .map_err(|reason| Error::Network {
                system: Source::Assembly,
                reason,
            })?;
        if let Some(diagnostics) = &self.diagnostics
            && let Some(sent_at) = diagnostics.last_sent_ms()
        {
            diagnostics.record_fetch_time(sent_at);
        }
        self.judge(service, &response)
    }

    fn judge(&self, service: &str, response: &Response) -> Result<Page, Error> {
        let key = self.key.expose();
        // 원천이 헤더에 인증키를 되돌려 보내도 오류에 남기지 않는다.
        let content_type = response
            .content_type
            .clone()
            .filter(|ct| !text_leaks(ct, key));
        let mut page = Page {
            status: response.status,
            content_type: content_type.clone(),
            rows: None,
        };
        let format_error = |reason| Error::SourceFormat {
            system: Source::Assembly,
            http_status: Some(response.status),
            content_type: content_type.clone(),
            reason,
        };
        if response.status != 200 {
            return Err(format_error(FormatReason::HttpStatus));
        }
        // 성공과 오류 모두 text/html로 온다(실측). Content-Type이 아니라 본문으로 판단한다.
        let value: Value = serde_json::from_slice(&response.body)
            .map_err(|_| format_error(FormatReason::NotJson))?;
        // 인증키가 되돌아온 응답은 판정 전에 거절한다. 오류 문구에도 남기지 않는다.
        if value_leaks(&value, key) {
            return Err(page.unexpected());
        }
        if let Some(result) = value.get("RESULT") {
            let code = result
                .get("CODE")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let message = result
                .get("MESSAGE")
                .and_then(Value::as_str)
                .map(str::to_string);
            return match code {
                "INFO-200" => Ok(page),
                "ERROR-290" | "ERROR-990" | "INFO-300" => Err(Error::AssemblyAuth {
                    source_result: code.to_string(),
                    source_message: message,
                }),
                _ if code.starts_with("ERROR-") => Err(Error::AssemblySourceError {
                    source_result: code.to_string(),
                    source_message: message,
                }),
                _ => Err(page.unexpected()),
            };
        }
        let parts = value
            .get(service)
            .and_then(Value::as_array)
            .ok_or_else(|| page.unexpected())?;
        let head = parts
            .iter()
            .find_map(|part| part.get("head"))
            .and_then(Value::as_array)
            .ok_or_else(|| page.unexpected())?;
        let total = head
            .iter()
            .find_map(|h| h.get("list_total_count"))
            .and_then(Value::as_u64)
            .ok_or_else(|| page.unexpected())?;
        let code = head
            .iter()
            .find_map(|h| h.get("RESULT"))
            .and_then(|r| r.get("CODE"))
            .and_then(Value::as_str);
        if code != Some("INFO-000") {
            return Err(page.unexpected());
        }
        let rows = match parts.iter().find_map(|part| part.get("row")) {
            Some(rows) => rows.as_array().cloned().ok_or_else(|| page.unexpected())?,
            None if total == 0 => Vec::new(),
            None => return Err(page.unexpected()),
        };
        if rows.len() as u64 > total {
            return Err(page.unexpected());
        }
        page.rows = Some((total, rows));
        Ok(page)
    }
}

/// 해석한 JSON의 문자열 값, 숫자 값(숫자만으로 된 키가 건수 칸으로 돌아오는 경우), 키 이름에서 인증키를 찾는다.
fn value_leaks(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => text_leaks(s, key),
        Value::Number(n) => text_leaks(&n.to_string(), key),
        Value::Array(items) => items.iter().any(|v| value_leaks(v, key)),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| text_leaks(k, key) || value_leaks(v, key)),
        Value::Null | Value::Bool(_) => false,
    }
}

fn eraco(assembly: u8) -> String {
    format!("제{assembly}대")
}

/// `제21대` → 21.
fn parse_eraco(value: &str) -> Option<u8> {
    let digits = value.strip_prefix('제')?.strip_suffix('대')?;
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// 문자열 칸. 앞뒤 공백을 지우고, 비면 `None`이다.
fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn date(row: &Value, key: &str) -> Option<DateValue> {
    text(row, key).map(|raw| DateValue::from_dashed(&raw))
}

/// `ALLBILLV2` 행. 필수 칸이 없거나 대수가 다르거나 의안ID·의안번호 형식이 아니면 `None`이다.
fn bill_item(row: &Value, assembly: u8) -> Option<BillItem> {
    let id = text(row, "BILL_ID").filter(|id| is_bill_id(id))?;
    let row_assembly = text(row, "ERACO").as_deref().and_then(parse_eraco)?;
    if row_assembly != assembly {
        return None;
    }
    let kind_name = text(row, "PPSR_KND");
    let promulgation = Promulgation {
        law_name: text(row, "PROM_LAW_NM"),
        date: date(row, "PROM_DT"),
        number: text(row, "PROM_NO"),
    };
    let promulgated = promulgation.law_name.is_some()
        || promulgation.date.is_some()
        || promulgation.number.is_some();
    Some(BillItem {
        id,
        bill_no: text(row, "BILL_NO").filter(|no| is_bill_no(no))?,
        assembly,
        name: text(row, "BILL_NM")?,
        bill_kind: text(row, "BILL_KND"),
        proposer: Proposer {
            kind: kind_name.as_deref().and_then(ProposerKind::from_source),
            kind_name,
            name: text(row, "PPSR_NM"),
        },
        proposed_date: date(row, "PPSL_DT"),
        committee: text(row, "JRCMIT_NM"),
        plenary_result: text(row, "RGS_CONF_RSLT"),
        plenary_decided_date: date(row, "RGS_RSLN_DT"),
        promulgation: promulgated.then_some(promulgation),
        detail_url: text(row, "LINK_URL"),
    })
}

fn review_stage(row: &Value, prefix: &str) -> ReviewStage {
    ReviewStage {
        referred_date: date(row, &format!("{prefix}_CMMT_DT")),
        presented_date: date(row, &format!("{prefix}_PRSNT_DT")),
        processed_date: date(row, &format!("{prefix}_PROC_DT")),
        result: text(row, &format!("{prefix}_PROC_RSLT")),
    }
}

fn process(row: &Value) -> BillProcess {
    BillProcess {
        committee: review_stage(row, "JRCMIT"),
        judiciary_review: review_stage(row, "LAW"),
        plenary: PlenaryStage {
            presented_date: date(row, "RGS_PRSNT_DT"),
            decided_date: date(row, "RGS_RSLN_DT"),
            meeting_name: text(row, "RGS_CONF_NM"),
            result: text(row, "RGS_CONF_RSLT"),
        },
        government_transfer_date: date(row, "GVRN_TRSF_DT"),
    }
}

/// 칸 하나에 쉼표로 이어진 주소들. 값이 없으면 빈 목록이다.
fn links(row: &Value, key: &str) -> Vec<String> {
    text(row, key)
        .map(|joined| {
            joined
                .split(',')
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn report_links(row: &Value) -> ReportLinks {
    ReportLinks {
        review_reports: FileLinks {
            hwp: links(row, "HWP_URL1"),
            pdf: links(row, "PDF_URL1"),
        },
        legal_review_reports: FileLinks {
            hwp: links(row, "HWP_URL2"),
            pdf: links(row, "PDF_URL2"),
        },
    }
}

/// 줄바꿈(`\r\n`, `\r`, `\n`)으로 나누고 줄마다 앞뒤 공백을 지운 뒤 빈 줄을 빼고 `\n`으로 잇는다.
fn clean_lines(text: &str) -> String {
    text.split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
