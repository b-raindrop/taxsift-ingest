//! taxsift-ingest core library.
//!
//! 원천별 모듈(`nts`: 국세법령정보시스템, `law`: 국가법령정보, `assembly`: 열린국회정보)과 공통 설정·오류를 둔다.
//! 이 crate는 프로세스를 종료하거나 stdout에 쓰지 않는다. 출력은 CLI가 맡는다.

pub mod assembly;
pub mod cache;
pub mod config;
pub mod diagnostics;
mod error;
pub mod html_text;
pub mod http;
pub mod law;
pub mod model;
pub mod nts;
pub mod runtime;
pub mod session;

pub use error::{Error, FormatReason, NotFoundTarget};
