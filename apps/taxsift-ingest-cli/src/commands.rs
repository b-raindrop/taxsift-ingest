//! 명령 실행. 검증은 core가 하고, 여기서는 인자를 core 요청으로 옮기고 결과를 출력 계약의 JSON으로 만든다.

use serde_json::{Value, json};
use taxsift_ingest_core::Error;
use taxsift_ingest_core::config::LawOc;
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::law::{self, LawClient};
use taxsift_ingest_core::model::FullText;
use taxsift_ingest_core::nts::{
    self, BASE_URL, DateField, Document, Group, NtsClient, NtsType, SearchRequest, Sort,
    TaxCategory,
};

use crate::cli::{
    Cli, Command, Format, GetArgs, LawArticleArgs, LawCommand, LawGetArgs, LawSearchArgs,
    PrecedentCommand, RulingCommand, RulingSearchArgs, RulingType,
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

const NTS_SOURCE: &str = "taxlaw.nts.go.kr";
const LAW_SOURCE: &str = "law.go.kr";
/// 법령 출력에 항상 남기는 출처(출력 계약 7절).
const LAW_ATTRIBUTION: &str = "법제처 국가법령정보센터";

fn nts_type(t: RulingType) -> NtsType {
    match t {
        RulingType::Inquiry => NtsType::Inquiry,
        RulingType::AdvanceRuling => NtsType::AdvanceRuling,
        RulingType::StandardAdvice => NtsType::StandardAdvice,
    }
}

/// 성공 문서의 공통 머리 필드를 채운다.
fn envelope(kind: &str, source: &str, request: Value, ctx: &Context) -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "kind": kind,
        "source": source,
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
        Command::Law {
            command: LawCommand::Search(args),
        } => law_search(args, ctx),
        Command::Law {
            command: LawCommand::Get(args),
        } => law_get(args, ctx),
        Command::Law {
            command: LawCommand::Article(args),
        } => law_article(args, ctx),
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
        NTS_SOURCE,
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
    check_date_field(args)?;
    check_search_supported(args, nts_type)?;
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "ruling search");
        error.suggested_commands.extend(clamped_search(args, e));
        error
    };
    // 출력의 `request`는 검증·정리를 마친 값이다(검색어 공백, 제외어·세목 중복).
    let request = search_request(args, nts_type)
        .normalized()
        .map_err(|e| fail(&e))?;
    let result = client(ctx).search(&request).map_err(|e| fail(&e))?;
    let mut document = envelope(
        "search_result",
        NTS_SOURCE,
        json!({
            "group": "ruling",
            "type": nts_type.as_str(),
            "query": request.query,
            "page": request.page,
            "limit": request.limit,
            "sort": request.sort.as_str(),
            "from": request.from,
            "to": request.to,
            "exclude": request.exclude,
            "tax": request.tax.iter().map(|t| t.name()).collect::<Vec<_>>(),
            "date_field": request.date_field.as_str(),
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
        exclude: args.filters.exclude.clone(),
        // clap이 세목 이름만 통과시키므로 모두 코드표에서 찾는다.
        tax: args
            .filters
            .tax
            .iter()
            .filter_map(|label| TaxCategory::from_name(label))
            .collect(),
        date_field: args
            .filters
            .date_field
            .map_or(nts::DateField::Produced, Into::into),
        sort: args.sort.into(),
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

/// 예정 상태인 유형을 요청 전에 거절한다.
fn check_search_supported(args: &RulingSearchArgs, nts_type: NtsType) -> Result<(), CliError> {
    if let Some(issue) = spec::type_status(nts_type).issue() {
        let mut error = errors::unsupported_argument(
            "ruling search",
            "--type",
            nts_type.as_str(),
            Some(issue),
            &[NtsType::Inquiry.as_str()],
            format!("--type {}은(는) 아직 지원하지 않는다.", nts_type.as_str()),
        );
        // inquiry로 바꾼 명령은 나머지 인자도 통과할 때만 추천한다.
        error
            .suggested_commands
            .extend(validated_command(&search_request(args, NtsType::Inquiry)));
        return Err(error);
    }
    Ok(())
}

/// `--date-field`를 직접 줬는데 날짜 범위가 없으면 거절한다. 기준만 있고 범위가 없는 요청은 아무 일도 하지 않으므로
/// 무시하지 않고 알린다. 기본값(`produced`)은 이 검사 뒤에 채우므로 직접 줬는지 구별할 수 있다.
fn check_date_field(args: &RulingSearchArgs) -> Result<(), CliError> {
    match args.filters.date_field {
        Some(field) if args.from.is_none() && args.to.is_none() => {
            let value = nts::DateField::from(field).as_str();
            Err(errors::from_core(
                &Error::InvalidArgument {
                    argument: "--date-field",
                    value: value.to_string(),
                    reason: "--from이나 --to와 함께 써야 한다".to_string(),
                },
                "ruling search",
            ))
        }
        _ => Ok(()),
    }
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
    let mut request = search_request(args, nts_type(args.nts_type));
    (request.page, request.limit) = (page, limit);
    validated_command(&request)
}

/// 검증한 요청을 다시 실행하는 명령. 기본값과 같은 옵션은 생략한다.
/// 검색어는 계약 예시처럼 맨 앞에 둔다. `-`로 시작하면 옵션으로 읽히므로 `--` 뒤 맨 끝에 둔다.
/// 제외어도 `-`로 시작하면 옵션으로 읽히므로 `--exclude=<값>` 꼴로 쓴다.
fn search_command(request: &SearchRequest) -> String {
    let query = request.query.trim();
    let dash = query.starts_with('-');
    let mut command = String::from("taxsift-ingest ruling search");
    if !dash {
        command.push_str(&format!(" {}", shell_quote(query)));
    }
    command.push_str(&format!(" --type {}", request.nts_type.as_str()));
    if request.page != 1 {
        command.push_str(&format!(" --page {}", request.page));
    }
    if request.limit != 10 {
        command.push_str(&format!(" --limit {}", request.limit));
    }
    for (name, value) in [("--from", &request.from), ("--to", &request.to)] {
        if let Some(value) = value {
            command.push_str(&format!(" {name} {}", shell_quote(value)));
        }
    }
    for word in &request.exclude {
        let separator = if word.starts_with('-') { '=' } else { ' ' };
        command.push_str(&format!(" --exclude{separator}{}", shell_quote(word)));
    }
    for category in &request.tax {
        command.push_str(&format!(" --tax {}", shell_quote(category.name())));
    }
    if request.date_field != DateField::Produced {
        command.push_str(&format!(" --date-field {}", request.date_field.as_str()));
    }
    if request.sort != Sort::ProducedDesc {
        command.push_str(&format!(" --sort {}", request.sort.as_str()));
    }
    if dash {
        command.push_str(&format!(" -- {}", shell_quote(query)));
    }
    command
}

/// 요청이 검증을 통과할 때만 그 요청을 다시 실행하는 명령을 돌려준다. 그대로 실패할 명령은 주지 않는다.
fn validated_command(request: &SearchRequest) -> Option<String> {
    request.normalized().ok().map(|r| search_command(&r))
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

// ---------- law ----------

/// 인자 검증을 마친 뒤에만 부른다. 키가 없으면 요청 전에 `config_missing`이다.
fn law_client<'a>(ctx: &'a Context) -> Result<LawClient<Borrowed<'a>>, CliError> {
    let oc: LawOc = (ctx.law_oc)().map_err(|e| errors::from_core(&e, "law"))?;
    Ok(LawClient::new(Borrowed(&*ctx.law), law::BASE_URL, oc))
}

fn law_envelope(kind: &str, request: Value, ctx: &Context) -> Value {
    let mut document = envelope(kind, LAW_SOURCE, request, ctx);
    document["attribution"] = json!(LAW_ATTRIBUTION);
    document
}

fn law_search(args: &LawSearchArgs, ctx: &Context) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law search");
        error.suggested_commands.extend(clamped_law_search(args, e));
        error
    };
    law::validate_search(&args.query, args.page, args.limit).map_err(|e| fail(&e))?;
    let query = args.query.trim();
    let result = law_client(ctx)?
        .search(query, args.page, args.limit)
        .map_err(|e| fail(&e))?;
    let mut document = law_envelope(
        "law_search_result",
        json!({"query": query, "page": args.page, "limit": args.limit}),
        ctx,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    Ok(document)
}

fn validate_law_get(law_id: &str, args: &LawGetArgs) -> Result<(), Error> {
    law::validate_law_id(law_id)?;
    if let Some(as_of) = &args.as_of {
        law::validate_as_of(as_of)?;
    }
    law::validate_max_chars(args.max_chars)
}

fn law_get(args: &LawGetArgs, ctx: &Context) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law get");
        error.suggested_commands.extend(
            padded_law_id(e, &args.law_id)
                .filter(|id| validate_law_get(id, args).is_ok())
                .map(|id| law_get_command(&id, args)),
        );
        error
    };
    validate_law_get(&args.law_id, args).map_err(|e| fail(&e))?;
    let document = law_client(ctx)?
        .get(&args.law_id, args.as_of.as_deref())
        .map_err(|e| fail(&e))?;
    let full_text =
        FullText::slice(Some(&document.text), args.offset, args.max_chars).map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "law_document",
        json!({
            "law_id": args.law_id,
            "as_of": args.as_of,
            "max_chars": args.max_chars,
            "offset": args.offset,
        }),
        ctx,
    );
    output["law"] = json!(document.law);
    output["full_text"] = json!(full_text);
    Ok(output)
}

fn validate_law_article(law_id: &str, args: &LawArticleArgs) -> Result<(), Error> {
    law::validate_law_id(law_id)?;
    if let Some(as_of) = &args.as_of {
        law::validate_as_of(as_of)?;
    }
    law::parse_article(&args.article).map(drop)
}

fn law_article(args: &LawArticleArgs, ctx: &Context) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law article");
        error.suggested_commands.extend(
            padded_law_id(e, &args.law_id)
                .filter(|id| validate_law_article(id, args).is_ok())
                .map(|id| law_article_command(&id, args)),
        );
        error
    };
    validate_law_article(&args.law_id, args).map_err(|e| fail(&e))?;
    let result = law_client(ctx)?
        .article(&args.law_id, &args.article, args.as_of.as_deref())
        .map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "law_article",
        json!({
            "law_id": args.law_id,
            "article": args.article,
            "as_of": args.as_of,
        }),
        ctx,
    );
    output["law"] = json!(result.law);
    output["article"] = json!(result.article);
    Ok(output)
}

/// 0을 뺀 숫자 법령ID라면 앞을 0으로 채운 6자리 값.
fn padded_law_id(error: &Error, law_id: &str) -> Option<String> {
    let Error::InvalidArgument {
        argument: "--law-id",
        ..
    } = error
    else {
        return None;
    };
    let digits = !law_id.is_empty() && law_id.bytes().all(|b| b.is_ascii_digit());
    (digits && law_id.len() < 6).then(|| format!("{law_id:0>6}"))
}

fn law_get_command(law_id: &str, args: &LawGetArgs) -> String {
    let mut command = format!("taxsift-ingest law get --law-id {law_id}");
    if let Some(as_of) = &args.as_of {
        command.push_str(&format!(" --as-of {}", shell_quote(as_of)));
    }
    if args.max_chars != 20000 {
        command.push_str(&format!(" --max-chars {}", args.max_chars));
    }
    if args.offset != 0 {
        command.push_str(&format!(" --offset {}", args.offset));
    }
    command
}

fn law_article_command(law_id: &str, args: &LawArticleArgs) -> String {
    let mut command = format!(
        "taxsift-ingest law article --law-id {law_id} --article {}",
        shell_quote(&args.article)
    );
    if let Some(as_of) = &args.as_of {
        command.push_str(&format!(" --as-of {}", shell_quote(as_of)));
    }
    command
}

/// `--page`·`--limit`이 범위를 벗어났을 때, 그 값만 가까운 경계로 고친 검색 명령.
/// 고친 요청이 검증을 통과할 때만 돌려준다.
fn clamped_law_search(args: &LawSearchArgs, error: &Error) -> Option<String> {
    let Error::InvalidArgument { argument, .. } = error else {
        return None;
    };
    let (min, max) = spec::limits("law search", argument);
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
    law::validate_search(&args.query, page, limit).ok()?;
    Some(law_search_command(args.query.trim(), page, limit))
}

/// 검색을 다시 실행하는 명령. 기본값과 같은 `--page`·`--limit`은 생략한다.
/// `-`로 시작하는 검색어는 옵션으로 읽히므로 `--` 뒤 맨 끝에 둔다.
fn law_search_command(query: &str, page: u32, limit: u32) -> String {
    let dash = query.starts_with('-');
    let mut command = String::from("taxsift-ingest law search");
    if !dash {
        command.push_str(&format!(" {}", shell_quote(query)));
    }
    if page != 1 {
        command.push_str(&format!(" --page {page}"));
    }
    if limit != 10 {
        command.push_str(&format!(" --limit {limit}"));
    }
    if dash {
        command.push_str(&format!(" -- {}", shell_quote(query)));
    }
    command
}
