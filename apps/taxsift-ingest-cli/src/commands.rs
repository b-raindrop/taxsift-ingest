//! 명령 실행. 검증은 core가 하고, 여기서는 인자를 core 요청으로 옮기고 결과를 출력 계약의 JSON으로 만든다.

use std::time::{Duration, UNIX_EPOCH};

use clap::ValueEnum;
use serde_json::{Value, json};
use taxsift_ingest_core::Error;
use taxsift_ingest_core::assembly::{
    self, AssemblyClient, BillPart, BillSearchQuery, MAX_ASSEMBLY, MIN_ASSEMBLY,
};
use taxsift_ingest_core::cache::{self, CACHE_FILE_NAME};
use taxsift_ingest_core::config::LawOc;
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::law::{self, CaseType, LawClient, LawPart};
use taxsift_ingest_core::model::{FullText, Source};
use taxsift_ingest_core::nts::{
    self, AdminRuleGetRequest, AdminRuleSearchRequest, AdminRuleType, BASE_URL, DateField,
    Document, Group, NtsClient, NtsType, RelatedPage, SearchRequest, Sort, TaxCategory,
};
use taxsift_ingest_core::session::Session;

use crate::cli::{
    AdmruleCommand, AdmruleGetArgs, AdmruleSearchArgs, BillCommand, BillGetArgs, BillSearchArgs,
    CacheCommand, CaseCommand, CaseGetArgs, CaseSearchArgs, Cli, Command, DelegationInclude,
    Format, GetArgs, LawArticleArgs, LawCommand, LawDelegationArgs, LawGetArgs, LawHistoryArgs,
    LawSearchArgs, LawVersionsArgs, PrecedentCommand, PrecedentType, RulingCommand, RulingType,
    SearchArgs,
};
use crate::errors::{self, CliError};
use crate::{Context, SCHEMA_VERSION, capabilities, spec, timefmt};

/// 명령 하나가 실행되는 환경: 주입받은 외부 의존, 이 실행의 공용 도구(예산·진단·캐시), `--no-cache`.
struct Env<'a> {
    ctx: &'a Context,
    session: &'a Session,
    bypass: bool,
}

/// `Context`의 전송을 빌려 클라이언트에 넘기는 얇은 껍질.
struct Borrowed<'a>(&'a dyn Transport);

impl Transport for Borrowed<'_> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

/// 국세법령정보시스템 클라이언트. 요청마다 재시도 → 예산 → 간격을 거치고 읽기 전에 캐시를 본다.
fn client<'a>(env: &'a Env) -> NtsClient<impl Transport + 'a> {
    let transport = env.session.transport(
        Borrowed(&*env.ctx.nts),
        Source::Nts,
        nts::MIN_REQUEST_INTERVAL,
    );
    NtsClient::new(transport, BASE_URL).with_cache(env.session.client_cache(env.bypass))
}

const NTS_SOURCE: &str = "taxlaw.nts.go.kr";
/// 국세 출력에 항상 남기는 출처(출력 계약 3·4절, 국세청 저작권정책의 출처 표시, #88).
const NTS_ATTRIBUTION: &str = "국세청 국세법령정보시스템";
const LAW_SOURCE: &str = "law.go.kr";
/// 법령 출력에 항상 남기는 출처(출력 계약 7절).
const LAW_ATTRIBUTION: &str = "법제처 국가법령정보센터";

fn ruling_type(t: RulingType) -> NtsType {
    match t {
        RulingType::Inquiry => NtsType::Inquiry,
        RulingType::AdvanceRuling => NtsType::AdvanceRuling,
        RulingType::StandardAdvice => NtsType::StandardAdvice,
    }
}

fn precedent_type(t: PrecedentType) -> NtsType {
    match t {
        PrecedentType::Review => NtsType::Review,
        PrecedentType::Tribunal => NtsType::Tribunal,
        PrecedentType::Court => NtsType::Court,
    }
}

/// 그룹의 `--type` 값. 유형 표에 없는 문서를 받았을 때 쓸 수 있는 값으로 알려 준다.
fn group_types(group: Group) -> Vec<&'static str> {
    match group {
        Group::Ruling => RulingType::value_variants()
            .iter()
            .map(|t| ruling_type(*t).as_str())
            .collect(),
        Group::Precedent => PrecedentType::value_variants()
            .iter()
            .map(|t| precedent_type(*t).as_str())
            .collect(),
    }
}

/// 성공 문서의 공통 머리 필드를 채운다. `retrieved_at`은 쓴 자료를 원천에서 받은 가장 이른 시각이다
/// (캐시에서 읽은 자료는 처음 받은 시각, 새로 받은 자료는 요청 시각).
fn envelope(kind: &str, source: &str, request: Value, env: &Env) -> Value {
    let retrieved_ms = u64::try_from(env.session.retrieved_at_ms()).unwrap_or(0);
    json!({
        "schema_version": SCHEMA_VERSION,
        "kind": kind,
        "source": source,
        "request": request,
        "retrieved_at": timefmt::utc_timestamp(UNIX_EPOCH + Duration::from_millis(retrieved_ms)),
    })
}

pub fn execute(cli: &Cli, ctx: &Context, session: &Session) -> Result<Value, CliError> {
    let env = &Env {
        ctx,
        session,
        bypass: cli.no_cache,
    };
    if cli.no_cache && !cli.command.reads_cache() {
        return Err(errors::no_cache_unused(command_name(&cli.command)));
    }
    match &cli.command {
        Command::Ruling {
            command: RulingCommand::Search(args),
        } => nts_search(args, Group::Ruling, ruling_type(args.nts_type), env),
        Command::Ruling {
            command: RulingCommand::Get(args),
        } => nts_get(args, Group::Ruling, env),
        Command::Precedent {
            command: PrecedentCommand::Search(args),
        } => nts_search(args, Group::Precedent, precedent_type(args.nts_type), env),
        Command::Precedent {
            command: PrecedentCommand::Get(args),
        } => nts_get(args, Group::Precedent, env),
        Command::Law {
            command: LawCommand::Search(args),
        } => law_search(args, env),
        Command::Law {
            command: LawCommand::Get(args),
        } => law_get(args, env),
        Command::Law {
            command: LawCommand::Article(args),
        } => law_article(args, env),
        Command::Law {
            command: LawCommand::Versions(args),
        } => law_versions(args, env),
        Command::Law {
            command: LawCommand::History(args),
        } => law_history(args, env),
        Command::Law {
            command: LawCommand::Delegation(args),
        } => law_delegation(args, env),
        Command::Case {
            command: CaseCommand::Search(args),
        } => case_search(args, env),
        Command::Case {
            command: CaseCommand::Get(args),
        } => case_get(args, env),
        Command::Bill {
            command: BillCommand::Search(args),
        } => bill_search(args, env),
        Command::Bill {
            command: BillCommand::Get(args),
        } => bill_get(args, env),
        Command::Admrule {
            command: AdmruleCommand::Search(args),
        } => admrule_search(args, env),
        Command::Admrule {
            command: AdmruleCommand::Get(args),
        } => admrule_get(args, env),
        Command::Cache { .. } if cli.format == Format::Text => {
            Err(errors::json_only(command_name(&cli.command)))
        }
        Command::Cache {
            command: CacheCommand::Clear,
        } => cache_clear(env),
        Command::Capabilities if cli.format == Format::Text => {
            Err(errors::json_only(command_name(&cli.command)))
        }
        Command::Capabilities => Ok(capabilities::build()),
    }
}

/// 명령의 이름(오류 문구와 추천 명령에 쓴다). `--no-cache`를 받지 않는 명령과 JSON만 내는 명령에서 쓴다.
fn command_name(command: &Command) -> &'static str {
    match command {
        Command::Cache { .. } => "cache clear",
        Command::Capabilities => "capabilities",
        Command::Case { command } => match command {
            CaseCommand::Search(_) => "case search",
            CaseCommand::Get(_) => "case get",
        },
        Command::Admrule { command } => match command {
            AdmruleCommand::Search(_) => "admrule search",
            AdmruleCommand::Get(_) => "admrule get",
        },
        Command::Bill { command } => match command {
            BillCommand::Search(_) => "bill search",
            BillCommand::Get(_) => "bill get",
        },
        Command::Law { command } => match command {
            LawCommand::Search(_) => "law search",
            LawCommand::Get(_) => "law get",
            LawCommand::Article(_) => "law article",
            LawCommand::Versions(_) => "law versions",
            LawCommand::History(_) => "law history",
            LawCommand::Delegation(_) => "law delegation",
        },
        Command::Ruling { command } => match command {
            RulingCommand::Search(_) => "ruling search",
            RulingCommand::Get(_) => "ruling get",
        },
        Command::Precedent { command } => match command {
            PrecedentCommand::Search(_) => "precedent search",
            PrecedentCommand::Get(_) => "precedent get",
        },
    }
}

/// 캐시 파일과 WAL·SHM을 지운다. 캐시 폴더를 만들지 못하는 환경이면 `path`가 `null`이다.
fn cache_clear(env: &Env) -> Result<Value, CliError> {
    let path = env
        .ctx
        .cache_dir
        .as_ref()
        .map(|dir| dir.join(CACHE_FILE_NAME));
    let removed = match &path {
        Some(path) => cache::clear(path).map_err(|e| errors::cache_unremovable(path, e.kind()))?,
        None => false,
    };
    Ok(json!({
        "schema_version": SCHEMA_VERSION,
        "kind": "cache_result",
        "action": "clear",
        "path": path.map(|p| p.display().to_string()),
        "removed": removed,
    }))
}

/// `ruling get`·`precedent get`. `--id`로 바로, `--number`로는 그룹의 컬렉션을 검색한 뒤 조회한다.
fn nts_get(args: &GetArgs, group: Group, env: &Env) -> Result<Value, CliError> {
    let command = format!("{} get", errors::group_name(group));
    // clap의 ArgGroup이 --id와 --number 중 정확히 하나만 받게 한다.
    let related = RelatedPage {
        offset: args.related_offset,
        limit: args.related_limit,
    };
    let (document, by) = match (&args.id, &args.number) {
        (_, Some(number)) => (
            client(env).get_by_number(group, number, args.max_chars, args.offset, related),
            "number",
        ),
        (id, None) => (
            client(env).get_by_id(
                id.as_deref().unwrap_or_default(),
                args.max_chars,
                args.offset,
                related,
            ),
            "id",
        ),
    };
    let document = document.map_err(|e| errors::from_core(&e, &command))?;
    let mut output = envelope(
        "document",
        NTS_SOURCE,
        json!({
            "group": errors::group_name(group),
            "by": by,
            "id": args.id,
            "number": args.number,
            "max_chars": args.max_chars,
            "offset": args.offset,
            "related_offset": args.related_offset,
            "related_limit": args.related_limit,
        }),
        env,
    );
    check_document(&document, group, &command)?;
    output["document"] = json!(document);
    output["attribution"] = json!(NTS_ATTRIBUTION);
    Ok(output)
}

/// `admrule search`.
fn admrule_search(args: &AdmruleSearchArgs, env: &Env) -> Result<Value, CliError> {
    let rule_type = AdminRuleType::from(args.kind);
    let request = AdminRuleSearchRequest {
        rule_type,
        query: args.query.trim().to_string(),
        page: args.page,
        limit: args.limit,
    };
    let result = client(env)
        .search_admin_rules(&request)
        .map_err(|e| errors::from_core(&e, "admrule search"))?;
    let mut document = envelope(
        "admin_rule_search_result",
        NTS_SOURCE,
        json!({
            "type": rule_type.as_str(),
            "query": request.query,
            "page": request.page,
            "limit": request.limit,
        }),
        env,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    document["attribution"] = json!(NTS_ATTRIBUTION);
    Ok(document)
}

/// `admrule get`. 연혁과 판 상세를 읽는다.
fn admrule_get(args: &AdmruleGetArgs, env: &Env) -> Result<Value, CliError> {
    let rule_type = AdminRuleType::from(args.kind);
    let request = AdminRuleGetRequest {
        rule_type,
        id: args.id.clone(),
        version: args.version_id.clone(),
        max_chars: args.max_chars,
        offset: args.offset,
    };
    let document = client(env)
        .get_admin_rule(&request)
        .map_err(|e| errors::from_core(&e, "admrule get"))?;
    let mut output = envelope(
        "admin_rule_document",
        NTS_SOURCE,
        json!({
            "type": rule_type.as_str(),
            "id": request.id,
            "version": request.version,
            "max_chars": request.max_chars,
            "offset": request.offset,
        }),
        env,
    );
    output["rule"] = json!(document.rule);
    output["version"] = json!(document.version);
    output["versions"] = json!(document.versions);
    output["full_text"] = json!(document.full_text);
    output["file_id"] = json!(document.file_id);
    output["url"] = json!(document.url);
    output["attribution"] = json!(NTS_ATTRIBUTION);
    Ok(output)
}

/// `ruling search`·`precedent search`.
fn nts_search<T>(
    args: &SearchArgs<T>,
    group: Group,
    nts_type: NtsType,
    env: &Env,
) -> Result<Value, CliError>
where
    T: clap::ValueEnum + Clone + Send + Sync + 'static,
{
    let raw = search_request(args, group, nts_type);
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, &format!("{} search", errors::group_name(group)));
        exclude_count_range(&mut error, e, raw.exclude.len());
        error.suggested_commands.extend(clamped_search(&raw, e));
        error
    };
    // 출력의 `request`는 검증·정리를 마친 값이다(검색어 공백, 제외어·세목 중복).
    let request = raw.normalized().map_err(|e| fail(&e))?;
    let result = client(env).search(&request).map_err(|e| fail(&e))?;
    let mut document = envelope(
        "search_result",
        NTS_SOURCE,
        json!({
            "group": errors::group_name(group),
            "type": nts_type.as_str(),
            "query": request.query,
            "page": request.page,
            "limit": request.limit,
            "sort": request.sort.as_str(),
            "from": request.from,
            "to": request.to,
            "exclude": request.exclude,
            "tax": request.tax.iter().map(|t| t.name()).collect::<Vec<_>>(),
            "date_field": request.date_field.unwrap_or(DateField::Produced).as_str(),
        }),
        env,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    document["attribution"] = json!(NTS_ATTRIBUTION);
    Ok(document)
}

/// 검색 인자를 검증 전의 core 요청으로 옮긴다.
fn search_request<T>(args: &SearchArgs<T>, group: Group, nts_type: NtsType) -> SearchRequest
where
    T: clap::ValueEnum + Clone + Send + Sync + 'static,
{
    SearchRequest {
        group,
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
        date_field: args.filters.date_field.map(Into::into),
        sort: args.sort.into(),
    }
}

/// 상세 응답의 문서가 이 그룹의 `get`으로 돌려줄 수 있는 문서인지 판정한다(cli-spec.md 7절 `--id`).
/// 그룹의 유형은 모두 지원한다. 유형 표에 없는 문서구분 코드는 `unsupported`, 다른 그룹은 `type_mismatch`다.
fn check_document(document: &Document, expected: Group, command: &str) -> Result<(), CliError> {
    let (Some(group), Some(document_type)) = (document.group, document.nts_type) else {
        return Err(errors::unsupported_argument(
            command,
            "--id",
            &document.id,
            &group_types(expected),
            format!(
                "문서 {}의 문서구분 코드 {}는 유형 표에 없어 지원하지 않는다.",
                document.id, document.type_code
            ),
        ));
    };
    if group != expected {
        return Err(errors::type_mismatch(
            document,
            expected,
            group,
            document_type,
        ));
    }
    Ok(())
}

/// `--exclude` 위반이 개수인지 글자 수인지는 입력한 개수로 정한다(core는 개수를 먼저 검사한다).
/// 글자 수 범위는 `spec::limits`가 이미 details에 넣었으므로 개수 위반일 때만 최댓값을 고친다.
fn exclude_count_range(error: &mut CliError, cause: &Error, given: usize) {
    if matches!(
        cause,
        Error::InvalidArgument {
            argument: "--exclude",
            ..
        }
    ) && given > nts::MAX_EXCLUDE
    {
        error.details["max"] = json!(nts::MAX_EXCLUDE);
    }
}

/// `--page`·`--limit`이 범위를 벗어났을 때, 그 값만 가까운 경계로 고친 검색 명령.
/// 고친 요청이 나머지 인자 검증까지 통과할 때만 돌려준다.
fn clamped_search(raw: &SearchRequest, error: &Error) -> Option<String> {
    let Error::InvalidArgument { argument, .. } = error else {
        return None;
    };
    let (min, max) = spec::limits(
        &format!("{} search", errors::group_name(raw.group)),
        argument,
    );
    let clamp = |value: u32| {
        let value = i64::from(value).max(min?);
        u32::try_from(max.map_or(value, |max| value.min(max))).ok()
    };
    let mut request = raw.clone();
    match *argument {
        "--page" => request.page = clamp(request.page)?,
        "--limit" => request.limit = clamp(request.limit)?,
        _ => return None,
    }
    validated_command(&request)
}

/// 검증한 요청을 다시 실행하는 명령. 기본값과 같은 옵션은 생략한다.
/// 검색어는 계약 예시처럼 맨 앞에 둔다. `-`로 시작하면 옵션으로 읽히므로 `--` 뒤 맨 끝에 둔다.
/// 제외어도 `-`로 시작하면 옵션으로 읽히므로 `--exclude=<값>` 꼴로 쓴다.
fn search_command(request: &SearchRequest) -> String {
    let query = request.query.trim();
    let dash = query.starts_with('-');
    let mut command = format!(
        "taxsift-ingest {} search",
        errors::group_name(request.group)
    );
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
    if request.date_field == Some(DateField::Registered) {
        command.push_str(&format!(
            " --date-field {}",
            nts::DateField::Registered.as_str()
        ));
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
pub(crate) fn shell_quote(text: &str) -> String {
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
fn law_client<'a>(env: &'a Env) -> Result<LawClient<impl Transport + 'a>, CliError> {
    let oc: LawOc = (env.ctx.law_oc)().map_err(|e| errors::from_core(&e, "law"))?;
    let transport = env.session.transport(
        Borrowed(&*env.ctx.law),
        Source::Law,
        law::MIN_REQUEST_INTERVAL,
    );
    Ok(LawClient::new(transport, law::BASE_URL, oc).with_diagnostics(env.session.diagnostics()))
}

fn law_envelope(kind: &str, request: Value, env: &Env) -> Value {
    let mut document = envelope(kind, LAW_SOURCE, request, env);
    document["attribution"] = json!(LAW_ATTRIBUTION);
    document
}

fn law_search(args: &LawSearchArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law search");
        error.suggested_commands.extend(clamped_law_search(args, e));
        error
    };
    law::validate_search(&args.query, args.page, args.limit).map_err(|e| fail(&e))?;
    let query = args.query.trim();
    let result = law_client(env)?
        .search(query, args.page, args.limit)
        .map_err(|e| fail(&e))?;
    let mut document = law_envelope(
        "law_search_result",
        json!({"query": query, "page": args.page, "limit": args.limit}),
        env,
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

fn law_get(args: &LawGetArgs, env: &Env) -> Result<Value, CliError> {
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
    let includes = args.includes();
    let parts: Vec<LawPart> = includes.iter().map(|&include| include.into()).collect();
    let document = law_client(env)?
        .get(&args.law_id, args.as_of.as_deref(), &parts)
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
            "include": includes.iter().map(|include| include.name()).collect::<Vec<_>>(),
        }),
        env,
    );
    output["law"] = json!(document.law);
    output["full_text"] = json!(full_text);
    output["supplementary_provisions"] = json!(document.supplementary_provisions);
    output["amendment_text"] = json!(document.amendment_text);
    output["revision_reason"] = json!(document.revision_reason);
    Ok(output)
}

fn validate_law_article(law_id: &str, args: &LawArticleArgs) -> Result<(), Error> {
    law::validate_law_id(law_id)?;
    if let Some(as_of) = &args.as_of {
        law::validate_as_of(as_of)?;
    }
    law::parse_article(&args.article).map(drop)
}

fn law_article(args: &LawArticleArgs, env: &Env) -> Result<Value, CliError> {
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
    let result = law_client(env)?
        .article(&args.law_id, &args.article, args.as_of.as_deref())
        .map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "law_article",
        json!({
            "law_id": args.law_id,
            "article": args.article,
            "as_of": args.as_of,
        }),
        env,
    );
    output["law"] = json!(result.law);
    output["article"] = json!(result.article);
    Ok(output)
}

/// `law versions`: 법령ID 하나의 시행본 목록(#53).
fn law_versions(args: &LawVersionsArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law versions");
        error.suggested_commands.extend(
            padded_law_id(e, &args.law_id)
                .filter(|id| law::validate_law_id(id).is_ok())
                .map(|id| format!("taxsift-ingest law versions --law-id {id}")),
        );
        error
    };
    law::validate_law_id(&args.law_id).map_err(|e| fail(&e))?;
    let list = law_client(env)?
        .versions(&args.law_id)
        .map_err(|e| fail(&e))?;
    let mut output = law_envelope("law_version_list", json!({"law_id": args.law_id}), env);
    output["total"] = json!(list.total);
    output["items"] = json!(list.items);
    Ok(output)
}

fn validate_law_history(law_id: &str, args: &LawHistoryArgs) -> Result<(), Error> {
    law::validate_law_id(law_id)?;
    law::parse_article(&args.article).map(drop)
}

/// `law history`: 조문 하나의 변경 이력(#92). `request.article`은 정규화한 조문 표시다.
fn law_history(args: &LawHistoryArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law history");
        error.suggested_commands.extend(
            padded_law_id(e, &args.law_id)
                .filter(|id| validate_law_history(id, args).is_ok())
                .map(|id| {
                    format!(
                        "taxsift-ingest law history --law-id {id} --article {}",
                        shell_quote(&args.article)
                    )
                }),
        );
        error
    };
    validate_law_history(&args.law_id, args).map_err(|e| fail(&e))?;
    let history = law_client(env)?
        .history(&args.law_id, &args.article)
        .map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "law_article_history",
        json!({"law_id": args.law_id, "article": history.article.label}),
        env,
    );
    output["law"] = json!(history.law);
    output["article"] = json!(history.article);
    output["total"] = json!(history.total);
    output["items"] = json!(history.items);
    Ok(output)
}

fn validate_law_delegation(law_id: &str, args: &LawDelegationArgs) -> Result<(), Error> {
    law::validate_law_id(law_id)?;
    args.article
        .as_deref()
        .map_or(Ok(()), |article| law::parse_article(article).map(drop))
}

/// `law delegation`: 위임조문 3단비교(#100). `request.article`은 정규화한 조문 표시이고, 없으면 `null`이다.
fn law_delegation(args: &LawDelegationArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| {
        let mut error = errors::from_core(e, "law delegation");
        error.suggested_commands.extend(
            padded_law_id(e, &args.law_id)
                .filter(|id| validate_law_delegation(id, args).is_ok())
                .map(|id| {
                    let mut command = format!("taxsift-ingest law delegation --law-id {id}");
                    if let Some(article) = &args.article {
                        command.push_str(&format!(" --article {}", shell_quote(article)));
                    }
                    for include in args.includes() {
                        command.push_str(&format!(" --include {}", include.name()));
                    }
                    command
                }),
        );
        error
    };
    validate_law_delegation(&args.law_id, args).map_err(|e| fail(&e))?;
    let article = args
        .article
        .as_deref()
        .map(law::parse_article)
        .transpose()
        .map_err(|e| fail(&e))?
        .map(|(number, branch)| law::article_label(number, branch));
    let includes = args.includes();
    let delegation = law_client(env)?
        .delegation(
            &args.law_id,
            args.article.as_deref(),
            includes.contains(&DelegationInclude::AdminRules),
        )
        .map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "law_delegation",
        json!({
            "law_id": args.law_id,
            "article": article,
            "include": includes.iter().map(|include| include.name()).collect::<Vec<_>>(),
        }),
        env,
    );
    output["law"] = json!(delegation.law);
    output["available"] = json!(delegation.available);
    output["articles"] = json!(delegation.articles);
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
    for include in args.includes() {
        command.push_str(&format!(" --include {}", include.name()));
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

// ---------- case ----------

/// `case search`: 법원 판결이나 헌법재판소 결정 검색(#60).
fn case_search(args: &CaseSearchArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| errors::from_core(e, "case search");
    let query =
        law::validate_case_search(&args.query, args.page, args.limit).map_err(|e| fail(&e))?;
    let case_type = CaseType::from(args.case_type);
    let result = law_client(env)?
        .case_search(case_type, query, args.scope.into(), args.page, args.limit)
        .map_err(|e| fail(&e))?;
    let mut document = law_envelope(
        "case_search_result",
        json!({
            "type": case_type.as_str(),
            "query": query,
            "scope": args.scope.name(),
            "page": args.page,
            "limit": args.limit,
        }),
        env,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    Ok(document)
}

/// `case get`: 일련번호나 사건번호로 원문 조회(#60). 인자 검증은 키를 읽기 전에 끝낸다.
fn case_get(args: &CaseGetArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| errors::from_core(e, "case get");
    let case_type = CaseType::from(args.case_type);
    /// 검증을 마친 조회 방법.
    enum Lookup<'a> {
        Id(&'a str),
        Number(String),
    }
    // clap의 필수 인자 그룹이 `--id`와 `--number` 가운데 정확히 하나를 보장한다.
    let lookup = match (args.id.as_deref(), args.number.as_deref()) {
        (Some(id), _) => {
            law::validate_case_id(id).map_err(|e| fail(&e))?;
            Lookup::Id(id)
        }
        (None, Some(number)) => {
            Lookup::Number(law::normalize_case_number(number).map_err(|e| fail(&e))?)
        }
        (None, None) => unreachable!("--id나 --number 하나는 clap이 보장한다"),
    };
    law::validate_max_chars(args.max_chars).map_err(|e| fail(&e))?;
    let client = law_client(env)?;
    let (by, id, number, result) = match &lookup {
        Lookup::Id(id) => (
            "id",
            Some(*id),
            None,
            client.case_get_by_id(case_type, id, args.max_chars, args.offset),
        ),
        Lookup::Number(number) => (
            "number",
            None,
            Some(number.as_str()),
            client.case_get_by_number(case_type, number, args.max_chars, args.offset),
        ),
    };
    let document = result.map_err(|e| fail(&e))?;
    let mut output = law_envelope(
        "case_document",
        json!({
            "type": case_type.as_str(),
            "by": by,
            "id": id,
            "number": number,
            "max_chars": args.max_chars,
            "offset": args.offset,
        }),
        env,
    );
    output["case"] = json!(document.case);
    output["holdings"] = json!(document.holdings);
    output["summary"] = json!(document.summary);
    output["referenced_provisions"] = json!(document.referenced_provisions);
    output["referenced_cases"] = json!(document.referenced_cases);
    output["target_provisions"] = json!(document.target_provisions);
    output["prior_decisions"] = json!(document.prior_decisions);
    output["full_text"] = json!(document.full_text);
    Ok(output)
}

// ---------- bill ----------

/// 의안 출력에 항상 남기는 출처(출력 계약 7절 "의안", 열린국회정보 이용약관 제7조).
const ASSEMBLY_ATTRIBUTION: &str = "열린국회정보";

/// 인자 검증을 마친 뒤에만 부른다. 키가 없으면 요청 전에 `config_missing`이다.
fn assembly_client<'a>(
    env: &'a Env,
    command: &str,
) -> Result<AssemblyClient<impl Transport + 'a>, CliError> {
    let key = (env.ctx.assembly_key)().map_err(|e| errors::from_core(&e, command))?;
    let transport = env.session.transport(
        Borrowed(&*env.ctx.assembly),
        Source::Assembly,
        assembly::MIN_REQUEST_INTERVAL,
    );
    Ok(AssemblyClient::new(transport, assembly::BASE_URL, key)
        .with_diagnostics(env.session.diagnostics()))
}

fn assembly_envelope(kind: &str, request: Value, env: &Env) -> Value {
    let mut document = envelope(kind, Source::Assembly.as_str(), request, env);
    document["attribution"] = json!(ASSEMBLY_ATTRIBUTION);
    document
}

/// clap은 `--assembly`를 다른 정수 인자처럼 u32로 받는다. u8에 들지 않는 값은 core와 같은 범위 오류다.
fn assembly_number(value: u32) -> Result<u8, Error> {
    u8::try_from(value).map_err(|_| Error::InvalidArgument {
        argument: "--assembly",
        value: value.to_string(),
        reason: format!("{MIN_ASSEMBLY} 이상 {MAX_ASSEMBLY} 이하여야 한다"),
    })
}

/// `bill search`: 대수와 의안명으로 의안 검색(#74). 원천 읽기 1회.
fn bill_search(args: &BillSearchArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| errors::from_core(e, "bill search");
    let number = assembly_number(args.assembly).map_err(|e| fail(&e))?;
    let query = assembly::validate_bill_search(&args.query, number, args.page, args.limit)
        .map_err(|e| fail(&e))?;
    let request = BillSearchQuery {
        query: query.to_string(),
        assembly: number,
        proposer_kind: args.proposer_kind.map(Into::into),
        result: args.result.map(Into::into),
        page: args.page,
        limit: args.limit,
    };
    let result = assembly_client(env, "bill search")?
        .bill_search(&request)
        .map_err(|e| fail(&e))?;
    let mut document = assembly_envelope(
        "bill_search_result",
        json!({
            "query": request.query,
            "assembly": request.assembly,
            "proposer_kind": request.proposer_kind,
            "result": request.result,
            "page": request.page,
            "limit": request.limit,
        }),
        env,
    );
    document["pagination"] = json!(result.pagination);
    document["items"] = json!(result.items);
    Ok(document)
}

/// `bill get`: 의안ID로 상세와 `--include` 항목을 조회(#74). 인자 검증은 키를 읽기 전에 끝낸다.
fn bill_get(args: &BillGetArgs, env: &Env) -> Result<Value, CliError> {
    let fail = |e: &Error| errors::from_core(e, "bill get");
    assembly::validate_bill_id(&args.id).map_err(|e| fail(&e))?;
    let includes = args.includes();
    let parts: Vec<BillPart> = includes.iter().map(|&include| include.into()).collect();
    let document = assembly_client(env, "bill get")?
        .bill_get(&args.id, &parts)
        .map_err(|e| fail(&e))?;
    let mut output = assembly_envelope(
        "bill_document",
        json!({
            "id": args.id,
            "include": includes.iter().map(|include| include.name()).collect::<Vec<_>>(),
        }),
        env,
    );
    output["bill"] = json!(document.bill);
    output["process"] = json!(document.process);
    output["report_links"] = json!(document.report_links);
    output["proposal_reason"] = json!(document.proposal_reason);
    output["meetings"] = json!(document.meetings);
    output["merged_bills"] = json!(document.merged_bills);
    Ok(output)
}
