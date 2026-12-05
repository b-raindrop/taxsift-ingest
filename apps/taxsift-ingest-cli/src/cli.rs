//! 명령줄 정의. 문법은 docs/architecture/cli-spec.md 3절을 따른다.
//! `capabilities`와 `--help`는 이 정의에서 만든다(cli-spec.md 10절).

use clap::builder::PossibleValuesParser;
use clap::{ArgGroup, Args, ColorChoice, CommandFactory, Parser, Subcommand, ValueEnum};
use taxsift_ingest_core::assembly::{BillPart, BillResultFilter, ProposerKind};
use taxsift_ingest_core::law::{CaseScope, CaseType, LawPart};
use taxsift_ingest_core::nts::{self, AdminRuleType, TaxCategory};

/// 국세·법령·의안 자료를 검색하고 원문을 조회한다.
#[derive(Parser, Debug)]
#[command(name = "taxsift-ingest", version, color = ColorChoice::Never, disable_help_subcommand = true, subcommand_required = true)]
pub struct Cli {
    /// 출력 형식. json은 기계가 읽는 계약 출력이다.
    #[arg(long, global = true, value_enum, default_value = "json")]
    pub format: Format,
    /// 캐시를 읽지 않고 원천에 요청한다. 받은 새 결과는 캐시에 쓴다
    #[arg(long, global = true)]
    pub no_cache: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Text,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// 해석례(사전답변, 질의회신, 과세기준자문)
    Ruling {
        #[command(subcommand)]
        command: RulingCommand,
    },
    /// 결정례·판례(심사청구, 심판청구, 법원 판례)
    Precedent {
        #[command(subcommand)]
        command: PrecedentCommand,
    },
    /// 법률·시행령·시행규칙
    Law {
        #[command(subcommand)]
        command: LawCommand,
    },
    /// 법원 판결·헌법재판소 결정(국가법령정보)
    Case {
        #[command(subcommand)]
        command: CaseCommand,
    },
    /// 국회 의안(열린국회정보)
    Bill {
        #[command(subcommand)]
        command: BillCommand,
    },
    /// 국세청 행정규칙(고시, 훈령)
    Admrule {
        #[command(subcommand)]
        command: AdmruleCommand,
    },
    /// 캐시를 관리한다
    Cache {
        #[command(subcommand)]
        command: CacheCommand,
    },
    /// 명령, 인자, 허용 값, 지원 상태를 JSON으로 출력한다
    Capabilities,
}

#[derive(Subcommand, Debug)]
pub enum CacheCommand {
    /// 캐시 파일을 지운다
    Clear,
}

impl Command {
    /// JSON만 내는 명령(`--format text`를 받지 않는다).
    pub fn is_json_only(&self) -> bool {
        matches!(self, Command::Capabilities | Command::Cache { .. })
    }

    /// 캐시를 읽는 명령. `--no-cache`는 이 명령에만 뜻이 있다(법령·의안은 인증키를 쓰는 원천이라 캐시하지 않는다).
    pub fn reads_cache(&self) -> bool {
        matches!(
            self,
            Command::Ruling { .. } | Command::Precedent { .. } | Command::Admrule { .. }
        )
    }
}

#[derive(Subcommand, Debug)]
pub enum RulingCommand {
    /// 해석례를 검색한다
    Search(SearchArgs<RulingType>),
    /// 해석례 원문을 조회한다
    Get(GetArgs),
}

#[derive(Subcommand, Debug)]
pub enum PrecedentCommand {
    /// 결정례·판례를 검색한다
    Search(SearchArgs<PrecedentType>),
    /// 결정례·판례 원문을 조회한다
    Get(GetArgs),
}

#[derive(Subcommand, Debug)]
pub enum LawCommand {
    /// 법령을 검색한다
    Search(LawSearchArgs),
    /// 법령 전문을 조회한다
    Get(LawGetArgs),
    /// 법령 조문 하나를 조회한다
    Article(LawArticleArgs),
    /// 법령 하나의 시행본 목록(연혁·현행·시행예정)을 조회한다
    Versions(LawVersionsArgs),
    /// 법령 조문 하나의 변경 이력(그 조문이 바뀐 시행본 목록)을 조회한다
    History(LawHistoryArgs),
    /// 법률 조문이 위임한 시행령·시행규칙 조문(위임조문 3단비교, 현행만)을 조회한다
    Delegation(LawDelegationArgs),
}

#[derive(Subcommand, Debug)]
pub enum CaseCommand {
    /// 법원 판결이나 헌법재판소 결정을 검색한다
    Search(CaseSearchArgs),
    /// 법원 판결이나 헌법재판소 결정의 원문을 조회한다
    Get(CaseGetArgs),
}

#[derive(Subcommand, Debug)]
pub enum BillCommand {
    /// 의안을 대수와 의안명으로 검색한다
    Search(BillSearchArgs),
    /// 의안 하나의 상세와 고른 항목을 조회한다
    Get(BillGetArgs),
}

#[derive(Subcommand, Debug)]
pub enum AdmruleCommand {
    /// 국세청 고시나 훈령을 이름으로 검색한다
    Search(AdmruleSearchArgs),
    /// 국세청 고시나 훈령 하나의 판 목록과 본문을 조회한다
    Get(AdmruleGetArgs),
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulingType {
    /// 질의회신(서면-…)
    Inquiry,
    /// 사전답변(사전-…)
    AdvanceRuling,
    /// 과세기준자문(기준-…)
    StandardAdvice,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecedentType {
    /// 심사청구
    Review,
    /// 심판청구(조세심판원)
    Tribunal,
    /// 판례(법원)
    Court,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    ProducedDesc,
    ProducedAsc,
    RegisteredDesc,
    RegisteredAsc,
}

impl From<Sort> for nts::Sort {
    fn from(sort: Sort) -> Self {
        match sort {
            Sort::ProducedDesc => nts::Sort::ProducedDesc,
            Sort::ProducedAsc => nts::Sort::ProducedAsc,
            Sort::RegisteredDesc => nts::Sort::RegisteredDesc,
            Sort::RegisteredAsc => nts::Sort::RegisteredAsc,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateField {
    Produced,
    Registered,
}

impl From<DateField> for nts::DateField {
    fn from(field: DateField) -> Self {
        match field {
            DateField::Produced => nts::DateField::Produced,
            DateField::Registered => nts::DateField::Registered,
        }
    }
}

/// 세목 이름만 받는 값 해석기. 허용 값은 core의 세목 코드표(`TaxCategory`)에서 온다.
fn tax_label() -> PossibleValuesParser {
    PossibleValuesParser::new(TaxCategory::ALL.map(TaxCategory::name))
}

/// 검색 필터. 국세 검색 명령이 함께 쓴다.
#[derive(Args, Debug)]
pub struct SearchFilters {
    /// 제외어. 여러 번 쓸 수 있다(1자 이상 50자 이하, 최대 10개)
    #[arg(long)]
    pub exclude: Vec<String>,
    /// 세목. 여러 번 쓰면 합집합(OR)이다
    #[arg(long, value_parser = tax_label())]
    pub tax: Vec<String>,
    /// 날짜 범위가 걸리는 날짜(기본 produced). --from이나 --to와 함께만 쓴다
    #[arg(long, value_enum)]
    pub date_field: Option<DateField>,
}

/// 국세 검색 인자. `ruling search`와 `precedent search`는 `--type` 값만 다르다.
#[derive(Args, Debug)]
pub struct SearchArgs<T: ValueEnum + Clone + Send + Sync + 'static> {
    /// 검색어(1자 이상 200자 이하)
    pub query: String,
    /// 자료 유형
    #[arg(long = "type", value_enum, required = true)]
    pub nts_type: T,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
    /// 정렬 기준과 방향
    #[arg(long, value_enum, default_value = "produced-desc")]
    pub sort: Sort,
    /// 날짜 범위의 시작(YYYY-MM-DD, 그날 포함). 기준은 --date-field(기본 생산일자)
    #[arg(long)]
    pub from: Option<String>,
    /// 날짜 범위의 끝(YYYY-MM-DD, 그날 포함). 기준은 --date-field(기본 생산일자)
    #[arg(long)]
    pub to: Option<String>,
    #[command(flatten)]
    pub filters: SearchFilters,
}

#[derive(Args, Debug)]
#[command(group(ArgGroup::new("target").required(true).args(["id", "number"])))]
pub struct GetArgs {
    /// 문서 ID(검색 결과의 id)
    #[arg(long)]
    pub id: Option<String>,
    /// 문서번호(하이픈형 서면-2025-법규재산-4289, 압축형 서면2025법규재산4289 모두 받는다)
    #[arg(long)]
    pub number: Option<String>,
    /// 본문에 넣을 최대 글자 수
    #[arg(long, default_value_t = 20000)]
    pub max_chars: usize,
    /// 본문에서 건너뛸 글자 수
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    /// 관련 문서 목록에서 건너뛸 건수
    #[arg(long, default_value_t = 0)]
    pub related_offset: usize,
    /// 관련 문서 목록에 넣을 최대 건수
    #[arg(long, default_value_t = nts::DEFAULT_RELATED_LIMIT)]
    pub related_limit: usize,
}

#[derive(Args, Debug)]
pub struct LawSearchArgs {
    /// 검색어(1자 이상 200자 이하)
    pub query: String,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
}

#[derive(Args, Debug)]
pub struct LawGetArgs {
    /// 법령ID(6자리)
    #[arg(long, required = true)]
    pub law_id: String,
    /// 기준일(YYYY-MM-DD). 없으면 현행
    #[arg(long)]
    pub as_of: Option<String>,
    /// 본문에 넣을 최대 글자 수
    #[arg(long, default_value_t = 20000)]
    pub max_chars: usize,
    /// 본문에서 건너뛸 글자 수
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    /// 함께 받을 원천 항목. 여러 번 쓸 수 있고, --max-chars·--offset과 상관없이 전부 낸다
    #[arg(long, value_enum)]
    pub include: Vec<LawInclude>,
}

/// `law get --include` 값(#52). 선언 순서가 `request.include`에 쓰는 고정 순서다.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LawInclude {
    /// 부칙
    SupplementaryProvisions,
    /// 개정문
    AmendmentText,
    /// 제개정이유
    RevisionReason,
}

impl LawInclude {
    /// 명령줄 값 이름(`supplementary-provisions` 등).
    pub fn name(self) -> String {
        self.to_possible_value()
            .map(|value| value.get_name().to_string())
            .unwrap_or_default()
    }
}

impl From<LawInclude> for LawPart {
    fn from(include: LawInclude) -> Self {
        match include {
            LawInclude::SupplementaryProvisions => LawPart::SupplementaryProvisions,
            LawInclude::AmendmentText => LawPart::AmendmentText,
            LawInclude::RevisionReason => LawPart::RevisionReason,
        }
    }
}

impl LawGetArgs {
    /// `--include` 값을 중복 없이 고정 순서로.
    pub fn includes(&self) -> Vec<LawInclude> {
        let mut includes = self.include.clone();
        includes.sort_unstable();
        includes.dedup();
        includes
    }
}

#[derive(Args, Debug)]
pub struct LawArticleArgs {
    /// 법령ID(6자리)
    #[arg(long, required = true)]
    pub law_id: String,
    /// 조문 번호(18, 18의2, 제18조, 제18조의2)
    #[arg(long, required = true)]
    pub article: String,
    /// 기준일(YYYY-MM-DD). 없으면 현행
    #[arg(long)]
    pub as_of: Option<String>,
}

#[derive(Args, Debug)]
pub struct LawVersionsArgs {
    /// 법령ID(6자리)
    #[arg(long, required = true)]
    pub law_id: String,
}

#[derive(Args, Debug)]
pub struct LawHistoryArgs {
    /// 법령ID(6자리)
    #[arg(long, required = true)]
    pub law_id: String,
    /// 조문 번호(18, 18의2, 제18조, 제18조의2)
    #[arg(long, required = true)]
    pub article: String,
}

#[derive(Args, Debug)]
pub struct LawDelegationArgs {
    /// 법률의 법령ID(6자리)
    #[arg(long, required = true)]
    pub law_id: String,
    /// 조문 번호(18, 18의2, 제18조, 제18조의2). 없으면 모든 조문
    #[arg(long)]
    pub article: Option<String>,
    /// 함께 받을 원천 항목. 여러 번 쓸 수 있다. admin-rules는 조문마다 위임 행정규칙의 이름과 조번호를 낸다
    #[arg(long, value_enum)]
    pub include: Vec<DelegationInclude>,
}

/// `law delegation --include` 값(#106). 선언 순서가 `request.include`에 쓰는 고정 순서다.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DelegationInclude {
    /// 위임 행정규칙(인용조문 3단비교)
    AdminRules,
}

impl DelegationInclude {
    /// 명령줄 값 이름(`admin-rules`).
    pub fn name(self) -> String {
        self.to_possible_value()
            .map(|value| value.get_name().to_string())
            .unwrap_or_default()
    }
}

impl LawDelegationArgs {
    /// `--include` 값을 중복 없이 고정 순서로.
    pub fn includes(&self) -> Vec<DelegationInclude> {
        let mut includes = self.include.clone();
        includes.sort_unstable();
        includes.dedup();
        includes
    }
}

/// `admrule --type` 값. 출력의 `type`과 같다.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmruleKind {
    /// 고시
    Notice,
    /// 훈령
    Directive,
}

impl From<AdmruleKind> for AdminRuleType {
    fn from(kind: AdmruleKind) -> Self {
        match kind {
            AdmruleKind::Notice => AdminRuleType::Notice,
            AdmruleKind::Directive => AdminRuleType::Directive,
        }
    }
}

#[derive(Args, Debug)]
pub struct AdmruleSearchArgs {
    /// 규칙 이름 검색어(앞뒤 공백을 지운 뒤 1자 이상 200자 이하). 부분 일치
    pub query: String,
    /// 행정규칙 유형
    #[arg(long = "type", value_enum, required = true)]
    pub kind: AdmruleKind,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
}

#[derive(Args, Debug)]
pub struct AdmruleGetArgs {
    /// 행정규칙 유형
    #[arg(long = "type", value_enum, required = true)]
    pub kind: AdmruleKind,
    /// 행정규칙 ID(검색 결과의 id)
    #[arg(long, required = true)]
    pub id: String,
    /// 판 ID(조회 결과 versions의 id). 없으면 발령일이 가장 늦은 판
    #[arg(long = "version")]
    pub version_id: Option<String>,
    /// 본문에 넣을 최대 글자 수
    #[arg(long, default_value_t = 20000)]
    pub max_chars: usize,
    /// 본문에서 건너뛸 글자 수
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
}

/// `case --type` 값. 출력의 `type`과 같다.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseKind {
    /// 법원 판결(데이터출처 대법원, 하급심 포함)
    Court,
    /// 헌법재판소 결정
    Constitutional,
}

impl From<CaseKind> for CaseType {
    fn from(kind: CaseKind) -> Self {
        match kind {
            CaseKind::Court => CaseType::Court,
            CaseKind::Constitutional => CaseType::Constitutional,
        }
    }
}

/// `case search --scope` 값.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseScopeArg {
    /// 사건명
    Name,
    /// 본문
    Body,
}

impl CaseScopeArg {
    /// 명령줄 값 이름. 출력의 `request.scope`다.
    pub fn name(self) -> &'static str {
        match self {
            CaseScopeArg::Name => "name",
            CaseScopeArg::Body => "body",
        }
    }
}

impl From<CaseScopeArg> for CaseScope {
    fn from(scope: CaseScopeArg) -> Self {
        match scope {
            CaseScopeArg::Name => CaseScope::Name,
            CaseScopeArg::Body => CaseScope::Body,
        }
    }
}

#[derive(Args, Debug)]
pub struct CaseSearchArgs {
    /// 검색어(앞뒤 공백을 지운 뒤 1자 이상 200자 이하)
    pub query: String,
    /// 자료 유형
    #[arg(long = "type", value_enum, required = true)]
    pub case_type: CaseKind,
    /// 검색 범위. name은 사건명, body는 본문
    #[arg(long, value_enum, default_value = "name")]
    pub scope: CaseScopeArg,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
}

#[derive(Args, Debug)]
#[command(group(ArgGroup::new("target").required(true).args(["id", "number"])))]
pub struct CaseGetArgs {
    /// 자료 유형
    #[arg(long = "type", value_enum, required = true)]
    pub case_type: CaseKind,
    /// 일련번호(검색 결과의 id, 숫자 1~10자)
    #[arg(long)]
    pub id: Option<String>,
    /// 사건번호(법원·재판소 이름 없이 2021두55364처럼. 공백은 모두 지운다)
    #[arg(long)]
    pub number: Option<String>,
    /// 본문에 넣을 최대 글자 수
    #[arg(long, default_value_t = 20000)]
    pub max_chars: usize,
    /// 본문에서 건너뛸 글자 수
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
}

/// `bill search --proposer-kind` 값.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposerKindArg {
    /// 의원
    Member,
    /// 정부
    Government,
    /// 위원장
    CommitteeChair,
}

impl From<ProposerKindArg> for ProposerKind {
    fn from(kind: ProposerKindArg) -> Self {
        match kind {
            ProposerKindArg::Member => ProposerKind::Member,
            ProposerKindArg::Government => ProposerKind::Government,
            ProposerKindArg::CommitteeChair => ProposerKind::CommitteeChair,
        }
    }
}

/// `bill search --result` 값.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillResultArg {
    /// 가결(원안가결과 수정가결)
    Passed,
    /// 원안가결
    PassedOriginal,
    /// 수정가결
    PassedAmended,
}

impl From<BillResultArg> for BillResultFilter {
    fn from(result: BillResultArg) -> Self {
        match result {
            BillResultArg::Passed => BillResultFilter::Passed,
            BillResultArg::PassedOriginal => BillResultFilter::PassedOriginal,
            BillResultArg::PassedAmended => BillResultFilter::PassedAmended,
        }
    }
}

#[derive(Args, Debug)]
pub struct BillSearchArgs {
    /// 의안명 검색어(앞뒤 공백을 지운 뒤 1자 이상 200자 이하). 부분 일치
    pub query: String,
    /// 국회 대수(17~22)
    #[arg(long, required = true)]
    pub assembly: u32,
    /// 제안자 구분
    #[arg(long, value_enum)]
    pub proposer_kind: Option<ProposerKindArg>,
    /// 본회의 처리 결과. passed는 원안가결과 수정가결을 함께 찾는다
    #[arg(long, value_enum)]
    pub result: Option<BillResultArg>,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
}

#[derive(Args, Debug)]
pub struct BillGetArgs {
    /// 의안ID(검색 결과의 id)
    #[arg(long, required = true)]
    pub id: String,
    /// 함께 받을 항목. 여러 번 쓸 수 있고, 항목마다 원천 요청이 늘어난다
    #[arg(long, value_enum)]
    pub include: Vec<BillInclude>,
}

/// `bill get --include` 값. 선언 순서가 `request.include`에 쓰는 고정 순서다.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BillInclude {
    /// 제안이유 및 주요내용
    ProposalReason,
    /// 소관위원회 심사 회의 이력
    Meetings,
    /// 이 대안에 반영되어 폐기된 의안
    MergedBills,
}

impl BillInclude {
    /// 명령줄 값 이름(`proposal-reason` 등).
    pub fn name(self) -> String {
        self.to_possible_value()
            .map(|value| value.get_name().to_string())
            .unwrap_or_default()
    }
}

impl From<BillInclude> for BillPart {
    fn from(include: BillInclude) -> Self {
        match include {
            BillInclude::ProposalReason => BillPart::ProposalReason,
            BillInclude::Meetings => BillPart::Meetings,
            BillInclude::MergedBills => BillPart::MergedBills,
        }
    }
}

impl BillGetArgs {
    /// `--include` 값을 중복 없이 고정 순서로.
    pub fn includes(&self) -> Vec<BillInclude> {
        let mut includes = self.include.clone();
        includes.sort_unstable();
        includes.dedup();
        includes
    }
}

/// 명령 정의. `capabilities`가 이 정의를 읽는다.
pub fn command() -> clap::Command {
    Cli::command()
}
