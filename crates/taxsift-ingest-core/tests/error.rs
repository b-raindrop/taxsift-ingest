mod support;

use std::path::PathBuf;

use taxsift_ingest_core::http::TransportError;
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{Candidate, CheckedCollection, Group};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

fn candidate() -> Candidate {
    Candidate {
        id: "1".into(),
        document_number: "n".into(),
        group: Group::Ruling,
        nts_type: None,
        type_code: "04".into(),
        title: "t".into(),
        produced_date: taxsift_ingest_core::model::DateValue::from_source("20261029"),
        producing_org: None,
    }
}

/// 출력 계약 8절의 원인 코드표. 기대값은 문서에서 옮겼다.
fn cases() -> Vec<(Error, &'static str)> {
    vec![
        (
            Error::ConfigMissing {
                sources_checked: vec![],
            },
            "config_missing",
        ),
        (
            Error::ConfigUnreadable {
                path: PathBuf::from("/x"),
                reason: "r".into(),
            },
            "config_missing",
        ),
        (
            Error::InvalidArgument {
                argument: "--offset",
                value: "9".into(),
                reason: "r".into(),
            },
            "invalid_argument",
        ),
        (
            Error::NotFound {
                target: NotFoundTarget::Document { id: "1".into() },
            },
            "not_found",
        ),
        (
            Error::NotFound {
                target: NotFoundTarget::DocumentNumber {
                    number: "서면-2025-법규재산-4289".into(),
                },
            },
            "not_found",
        ),
        (
            Error::Ambiguous {
                number: "n".into(),
                complete: true,
                candidates: vec![candidate(), candidate()],
            },
            "ambiguous",
        ),
        (
            Error::TypeMismatch {
                expected_group: Group::Ruling,
                actual_group: Group::Precedent,
                candidates: vec![candidate()],
            },
            "type_mismatch",
        ),
        (
            Error::LookupIncomplete {
                number: "n".into(),
                checked: vec![CheckedCollection {
                    collection: Group::Ruling,
                    rows: 100,
                    complete: false,
                }],
                candidates: vec![],
            },
            "lookup_incomplete",
        ),
        (
            Error::SourceAuth {
                source_result: "r".into(),
                source_message: None,
            },
            "source_auth",
        ),
        (
            Error::SourceError {
                system: Source::Nts,
                source_message: None,
            },
            "source_error",
        ),
        (
            Error::SourceFormat {
                system: Source::Law,
                http_status: Some(200),
                content_type: Some("text/html".into()),
                reason: FormatReason::NotJson,
            },
            "source_format",
        ),
        (
            Error::Network {
                system: Source::Nts,
                reason: TransportError::Timeout,
            },
            "network",
        ),
    ]
}

#[test]
fn each_error_maps_to_its_contract_code() {
    for (error, expected) in cases() {
        assert_eq!(error.code(), expected, "{error:?}");
    }
}

#[test]
fn every_error_code_is_listed_in_output_schema() {
    let schema: serde_json::Value =
        serde_json::from_str(&support::sample("schemas/output.schema.json")).unwrap();
    let allowed = schema["$defs"]["error_code"]["enum"].as_array().unwrap();
    for (error, _) in cases() {
        assert!(
            allowed.iter().any(|v| v == error.code()),
            "{} 가 스키마 error_code에 없다",
            error.code()
        );
    }
}
