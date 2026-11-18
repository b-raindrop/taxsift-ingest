//! 명령 실행. 검증은 core가 하고, 여기서는 인자를 core 요청으로 옮기고 결과를 출력 계약의 JSON으로 만든다.

use serde_json::{Value, json};
use taxsift_ingest_core::Error;
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::nts::{BASE_URL, Document, Group, NtsClient, NtsType, SearchRequest};

use crate::cli::{
    Cli, Command, DateField, Format, GetArgs, LawCommand, PrecedentCommand, RulingCommand,
    RulingSearchArgs, RulingType,
};
use crate::errors::{self, CliError};
use crate::{Context, SCHEMA_VERSION, capabilities, spec, timefmt};

/// `Context`의 전송을 빌려 `NtsClient`에 넘기는 얇은 껍질.
struct Borrowed<'a>(&'a dyn Transport);

impl Transport for Borrowed<'_> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

fn client<'a>(ctx: &'a Context) -> NtsClient<Borrowed<'a>> {
    NtsClient::new(Borrowed(&*ctx.nts), BASE_URL)
}

fn nts_type(t: RulingType) -> NtsType {
    match t {
        RulingType::Inquiry => NtsType::Inquiry,
        RulingType::AdvanceRuling => NtsType::AdvanceRuling,
        RulingType::StandardAdvice => NtsType::StandardAdvice,
    }
}

/// 성공 문서의 공통 머리 필드를 채운다.
fn envelope(kind: &str, request: Value, ctx: &Context) -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "kind": kind,
        "source": "taxlaw.nts.go.kr",
        "request": request,
        "retrieved_at": timefmt::utc_timestamp((ctx.now)()),
    })
}

pub fn execute(cli: &Cli, ctx: &Context) -> Result<Value, CliError> {
    match &cli.command {
        Command::Ruling {
            command: RulingCommand::Search(args),
        } => ruling_search(args, ctx),
        Command::Ruling {
            command: RulingCommand::Get(args),
        } => ruling_get(args, ctx),
        Command::Precedent { command } => Err(planned(match command {
            PrecedentCommand::Search(_) => "precedent search",
            PrecedentCommand::Get(_) => "precedent get",
        })),
        Command::Law { command } => Err(planned(match command {
            LawCommand::Search(_) => "law search",
            LawCommand::Get(_) => "law get",
            LawCommand::Article(_) => "law article",
        })),
        Command::Capabilities if cli.format == Format::Text => Err(errors::capabilities_text()),
        Command::Capabilities => Ok(capabilities::build()),
    }
}

/// 문법은 받지만 아직 실행하지 않는 명령.
fn planned(command: &str) -> CliError {
    errors::unsupported_command(command, spec::command_status(command).issue())
}

fn ruling_get(args: &GetArgs, ctx: &Context) -> Result<Value, CliError> {
    // clap의 ArgGroup이 --id와 --number 중 정확히 하나만 받게 한다.
    let (document, by) = match (&args.id, &args.number) {
        (_, Some(number)) => (
            client(ctx).get_by_number(Group::Ruling, number, args.max_chars, args.offset),
            "number",
        ),
        (id, None) => (
            client(ctx).get_by_id(
                id.as_deref().unwrap_or_default(),
                args.max_chars,
                args.offset,
            ),
            "id",
        ),
    };
    let document = document.map_err(|e| errors::from_core(&e, "ruling get"))?;
    let mut output = envelope(
        "document",
        json!({
            "group": "ruling",
            "by": by,
            "id": args.id,
            "number": args.number,
            "max_chars": args.max_chars,
            "offset": args.offset,
        }),
        ctx,
    );
    check_ruling_document(&document)?;
    output["document"] = json!(document);
    Ok(output)
}

fn ruling_search(args: &RulingSearchArgs, ctx: &Context) -> Result<Value, CliError> {
    let nts_type = nts_type(args.nts_type);
    check_search_supported(args, nts_type)?;
    let request = search_request(args, nts_type);
    let result = client(ctx).search(&request).map_err(|e| {
        let mut error = errors::from_core(&e, "ruling search");
        error.suggested_commands.extend(clamped_search(args, &e));
        error
    })?;
    let mut document = envelope(
        "search_result",
        json!({
            "group": "ruling",
            "type": nts_type.as_str(),
            "query": args.query.trim(),
            "page": args.page,
            "limit": args.limit,
            "sort": "produced-desc",
            "from": args.from,
            "to": args.to,
        }),
        ctx,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    Ok(document)
}

fn search_request(args: &RulingSearchArgs, nts_type: NtsType) -> SearchRequest {
    SearchRequest {
        group: Group::Ruling,
        nts_type,
        query: args.query.clone(),
        page: args.page,
        limit: args.limit,
        from: args.from.clone(),
        to: args.to.clone(),
    }
}

/// 상세 응답의 문서가 `ruling get`으로 돌려줄 수 있는 문서인지 판정한다(cli-spec.md 7절 `--id`).
fn check_ruling_document(document: &Document) -> Result<(), CliError> {
    let unsupported = |issue: Option<u32>, message: String| {
        errors::unsupported_argument(
            "ruling get",
            "--id",
            &document.id,
            issue,
            &[NtsType::Inquiry.as_str()],
            message,
        )
    };
    let (Some(group), Some(nts_type)) = (document.group, document.nts_type) else {
        return Err(unsupported(
            None,
            format!(
                "문서 {}의 문서구분 코드 {}는 유형 표에 없어 지원하지 않는다.",
                document.id, document.type_code
            ),
        ));
    };
    if group != Group::Ruling {
        return Err(errors::type_mismatch(document, group, nts_type));
    }
    match spec::type_status(nts_type) {
        spec::Status::Supported => Ok(()),
        spec::Status::Planned(issue) => Err(unsupported(
            Some(issue),
            format!(
                "문서 {}의 유형 {}은(는) 아직 지원하지 않는다.",
                document.id,
                nts_type.name()
            ),
        )),
    }
}

/// 예정 상태인 유형과 옵션을 요청 전에 거절한다.
fn check_search_supported(args: &RulingSearchArgs, nts_type: NtsType) -> Result<(), CliError> {
    // inquiry로 바꾼 명령은 나머지 인자도 통과할 때만 추천한다. 그대로 실패할 명령은 주지 않는다.
    let inquiry = || {
        search_request(args, NtsType::Inquiry)
            .validate()
            .is_ok()
            .then(|| search_command(args, NtsType::Inquiry, args.page, args.limit))
    };
    if let Some(issue) = spec::type_status(nts_type).issue() {
        let mut error = errors::unsupported_argument(
            "ruling search",
            "--type",
            nts_type.as_str(),
            Some(issue),
            &[NtsType::Inquiry.as_str()],
            format!("--type {}은(는) 아직 지원하지 않는다.", nts_type.as_str()),
        );
        error.suggested_commands.extend(inquiry());
        return Err(error);
    }
    let planned = [
        ("--exclude", args.exclude.as_deref()),
        ("--tax", args.tax.as_deref()),
        ("--date-field", args.date_field.map(DateField::as_str)),
    ];
    for (option, value) in planned {
        if let Some(value) = value {
            let mut error = errors::unsupported_argument(
                "ruling search",
                option,
                value,
                spec::arg_status("ruling search", option).issue(),
                &[],
                format!("{option}은(는) 아직 지원하지 않는다."),
            );
            error.suggested_commands.extend(inquiry());
            return Err(error);
        }
    }
    Ok(())
}

/// `--page`·`--limit`이 범위를 벗어났을 때, 그 값만 가까운 경계로 고친 검색 명령.
/// 고친 요청이 나머지 인자 검증까지 통과할 때만 돌려준다.
fn clamped_search(args: &RulingSearchArgs, error: &Error) -> Option<String> {
    let Error::InvalidArgument { argument, .. } = error else {
        return None;
    };
    let (min, max) = spec::limits("ruling search", argument);
    let clamp = |value: u32| {
        let value = i64::from(value).max(min?);
        u32::try_from(max.map_or(value, |max| value.min(max))).ok()
    };
    let (mut page, mut limit) = (args.page, args.limit);
    match *argument {
        "--page" => page = clamp(page)?,
        "--limit" => limit = clamp(limit)?,
        _ => return None,
    }
    let nts_type = nts_type(args.nts_type);
    let mut request = search_request(args, nts_type);
    (request.page, request.limit) = (page, limit);
    request.validate().ok()?;
    Some(search_command(args, nts_type, page, limit))
}

/// 입력한 검색을 다시 실행하는 명령. 예정 옵션은 넣지 않고, 기본값과 같은 `--page`·`--limit`은 생략한다.
/// 검색어는 계약 예시처럼 맨 앞에 둔다. `-`로 시작하면 옵션으로 읽히므로 `--` 뒤 맨 끝에 둔다.
fn search_command(args: &RulingSearchArgs, nts_type: NtsType, page: u32, limit: u32) -> String {
    let query = args.query.trim();
    let dash = query.starts_with('-');
    let mut command = String::from("taxsift-ingest ruling search");
    if !dash {
        command.push_str(&format!(" {}", shell_quote(query)));
    }
    command.push_str(&format!(" --type {}", nts_type.as_str()));
    if page != 1 {
        command.push_str(&format!(" --page {page}"));
    }
    if limit != 10 {
        command.push_str(&format!(" --limit {limit}"));
    }
    for (name, value) in [("--from", &args.from), ("--to", &args.to)] {
        if let Some(value) = value {
            command.push_str(&format!(" {name} {}", shell_quote(value)));
        }
    }
    if dash {
        command.push_str(&format!(" -- {}", shell_quote(query)));
    }
    command
}

/// 셸에서 그대로 읽히도록 필요할 때만 작은따옴표로 감싼다.
fn shell_quote(text: &str) -> String {
    let safe = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || "-_./:=@%+,".contains(c));
    if safe {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}
