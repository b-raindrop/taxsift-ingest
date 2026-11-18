//! 명령줄 정의. 문법은 docs/architecture/cli-spec.md 3절을 따른다.
//! `capabilities`와 `--help`는 이 정의에서 만든다(cli-spec.md 10절).

use clap::{ArgGroup, Args, ColorChoice, CommandFactory, Parser, Subcommand, ValueEnum};

/// 국세·법령 자료를 검색하고 원문을 조회한다.
#[derive(Parser, Debug)]
#[command(name = "taxsift-ingest", version, color = ColorChoice::Never, disable_help_subcommand = true, subcommand_required = true)]
pub struct Cli {
    /// 출력 형식. json은 기계가 읽는 계약 출력이다.
    #[arg(long, global = true, value_enum, default_value = "json")]
    pub format: Format,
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
    /// 명령, 인자, 허용 값, 지원 상태를 JSON으로 출력한다
    Capabilities,
}

#[derive(Subcommand, Debug)]
pub enum RulingCommand {
    /// 해석례를 검색한다
    Search(RulingSearchArgs),
    /// 해석례 원문을 조회한다
    Get(GetArgs),
}

#[derive(Subcommand, Debug)]
pub enum PrecedentCommand {
    /// 결정례·판례를 검색한다
    Search(PrecedentSearchArgs),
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
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulingType {
    Inquiry,
    AdvanceRuling,
    StandardAdvice,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecedentType {
    Review,
    Tribunal,
    Court,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    ProducedDesc,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateField {
    Produced,
    Registered,
}

impl DateField {
    pub fn as_str(self) -> &'static str {
        match self {
            DateField::Produced => "produced",
            DateField::Registered => "registered",
        }
    }
}

#[derive(Args, Debug)]
pub struct RulingSearchArgs {
    /// 검색어(1자 이상 200자 이하)
    pub query: String,
    /// 자료 유형
    #[arg(long = "type", value_enum, required = true)]
    pub nts_type: RulingType,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
    /// 정렬. 생산일자 내림차순만 쓸 수 있다
    #[arg(long, value_enum, default_value = "produced-desc")]
    pub sort: Sort,
    /// 생산일자 시작(YYYY-MM-DD, 그날 포함)
    #[arg(long)]
    pub from: Option<String>,
    /// 생산일자 끝(YYYY-MM-DD, 그날 포함)
    #[arg(long)]
    pub to: Option<String>,
    /// 제외어(예정)
    #[arg(long)]
    pub exclude: Option<String>,
    /// 세목(예정)
    #[arg(long)]
    pub tax: Option<String>,
    /// 날짜 기준(예정)
    #[arg(long, value_enum)]
    pub date_field: Option<DateField>,
}

#[derive(Args, Debug)]
pub struct PrecedentSearchArgs {
    /// 검색어(1자 이상 200자 이하)
    pub query: String,
    /// 자료 유형
    #[arg(long = "type", value_enum, required = true)]
    pub nts_type: PrecedentType,
    /// 페이지 번호
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    /// 한 번에 받을 최대 건수
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
    /// 정렬. 생산일자 내림차순만 쓸 수 있다
    #[arg(long, value_enum, default_value = "produced-desc")]
    pub sort: Sort,
    /// 생산일자 시작(YYYY-MM-DD, 그날 포함)
    #[arg(long)]
    pub from: Option<String>,
    /// 생산일자 끝(YYYY-MM-DD, 그날 포함)
    #[arg(long)]
    pub to: Option<String>,
}

#[derive(Args, Debug)]
#[command(group(ArgGroup::new("target").required(true).args(["id", "number"])))]
pub struct GetArgs {
    /// 문서 ID(검색 결과의 id)
    #[arg(long)]
    pub id: Option<String>,
    /// 문서번호(예정)
    #[arg(long)]
    pub number: Option<String>,
    /// 본문에 넣을 최대 글자 수
    #[arg(long, default_value_t = 20000)]
    pub max_chars: usize,
    /// 본문에서 건너뛸 글자 수
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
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

/// 명령 정의. `capabilities`가 이 정의를 읽는다.
pub fn command() -> clap::Command {
    Cli::command()
}
