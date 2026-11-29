mod support;

use support::assert_matches_schema_def;
use taxsift_ingest_core::Error;
use taxsift_ingest_core::model::{
    DateValue, FullText, FullTextStatus, LocalDateTime, MAX_PAGE, Pagination, Source,
};

#[test]
fn date_with_time_suffix_is_normalized_to_iso_date() {
    let date = DateValue::from_source("20261029000000");

    assert_eq!(date.value.as_deref(), Some("2026-10-29"));
    assert_eq!(date.raw, "20261029000000");
}

#[test]
fn eight_digit_date_is_normalized_to_iso_date() {
    assert_eq!(
        DateValue::from_source("20261029").value.as_deref(),
        Some("2026-10-29")
    );
}

#[test]
fn unparseable_date_keeps_raw_and_has_no_value() {
    for raw in ["", "2026-10-29", "20261332", "abcdefgh"] {
        let date = DateValue::from_source(raw);
        assert_eq!(date.value, None, "{raw}");
        assert_eq!(date.raw, raw);
    }
}

#[test]
fn source_datetime_is_normalized_without_timezone() {
    let at = LocalDateTime::from_source("20261029134135");

    assert_eq!(at.value.as_deref(), Some("2026-10-29T13:41:35"));
    assert_eq!(at.raw, "20261029134135");
}

#[test]
fn unparseable_datetime_keeps_raw_and_has_no_value() {
    for raw in ["20261029", "20261029246000", "x"] {
        assert_eq!(LocalDateTime::from_source(raw).value, None, "{raw}");
    }
}

#[test]
fn non_ascii_source_values_do_not_panic_and_keep_raw() {
    // "20261029한글"은 14바이트다. 바이트 길이만 보고 자르면 한글 중간에서 끊긴다.
    let raw = "20261029한글";
    assert_eq!(raw.len(), 14);

    assert_eq!(LocalDateTime::from_source(raw).value, None);
    assert_eq!(DateValue::from_source(raw).value, None);
    assert_eq!(LocalDateTime::from_source(raw).raw, raw);
}

#[test]
fn full_text_shorter_than_limit_is_returned_whole() {
    let text = FullText::slice(Some("가나다"), 0, 10).unwrap();

    assert_eq!(text.status, FullTextStatus::Provided);
    assert_eq!(text.text.as_deref(), Some("가나다"));
    assert_eq!(
        (
            text.returned_chars,
            text.total_chars,
            text.truncated,
            text.next_offset
        ),
        (3, Some(3), false, None)
    );
}

#[test]
fn full_text_longer_than_limit_is_cut_by_characters_with_next_offset() {
    let text = FullText::slice(Some("가나다라마"), 0, 2).unwrap();

    assert_eq!(text.text.as_deref(), Some("가나"));
    assert_eq!(
        (
            text.returned_chars,
            text.total_chars,
            text.truncated,
            text.next_offset
        ),
        (2, Some(5), true, Some(2))
    );
}

#[test]
fn full_text_continues_from_offset_to_the_end() {
    let text = FullText::slice(Some("가나다라마"), 2, 10).unwrap();

    assert_eq!(text.text.as_deref(), Some("다라마"));
    assert_eq!(text.offset, 2);
    assert_eq!((text.truncated, text.next_offset), (false, None));
}

#[test]
fn missing_full_text_is_not_provided() {
    let text = FullText::slice(None, 0, 10).unwrap();

    assert_eq!(text.status, FullTextStatus::NotProvided);
    assert_eq!((text.text, text.total_chars), (None, None));
}

#[test]
fn empty_full_text_at_offset_zero_is_provided_with_zero_chars() {
    let text = FullText::slice(Some(""), 0, 10).unwrap();

    assert_eq!(text.status, FullTextStatus::Provided);
    assert_eq!(text.total_chars, Some(0));
}

#[test]
fn positive_offset_at_or_beyond_total_is_invalid_argument() {
    for (body, offset) in [(Some("가나"), 2), (Some("가나"), 9), (None, 1)] {
        let err = FullText::slice(body, offset, 10).unwrap_err();
        assert_eq!(err.code(), "invalid_argument", "{body:?} {offset}");
        assert!(
            matches!(
                err,
                Error::InvalidArgument {
                    argument: "--offset",
                    ..
                }
            ),
            "{err:?}"
        );
    }
}

#[test]
fn full_text_serializes_to_contract_shape() {
    for text in [
        FullText::slice(Some("가나다"), 0, 2).unwrap(),
        FullText::slice(None, 0, 2).unwrap(),
    ] {
        assert_matches_schema_def(&serde_json::to_value(&text).unwrap(), "full_text");
    }
}

#[test]
fn known_total_with_more_rows_points_to_next_page() {
    let page = Pagination::new(1, 2, 2, Some(6636));

    assert_eq!((page.has_more, page.next_page), (Some(true), Some(2)));
}

#[test]
fn known_total_reached_has_no_next_page() {
    let page = Pagination::new(2, 10, 3, Some(13));

    assert_eq!((page.has_more, page.next_page), (Some(false), None));
}

#[test]
fn unknown_total_with_full_page_may_have_more() {
    let page = Pagination::new(3, 10, 10, None);

    assert_eq!((page.has_more, page.next_page), (None, Some(4)));
}

#[test]
fn unknown_total_with_short_page_has_no_more() {
    let page = Pagination::new(3, 10, 4, None);

    assert_eq!((page.has_more, page.next_page), (Some(false), None));
}

#[test]
fn last_allowed_page_has_more_but_no_next_page() {
    let page = Pagination::new(MAX_PAGE, 1, 1, Some(6636));

    assert_eq!((page.has_more, page.next_page), (Some(true), None));
}

#[test]
fn pagination_serializes_to_contract_shape() {
    for page in [
        Pagination::new(1, 2, 2, Some(6636)),
        Pagination::new(1, 10, 0, Some(0)),
        Pagination::new(3, 10, 10, None),
    ] {
        assert_matches_schema_def(&serde_json::to_value(&page).unwrap(), "pagination");
    }
}

#[test]
fn assembly_source_is_named_open_assembly_go_kr() {
    assert_eq!(Source::Assembly.as_str(), "open.assembly.go.kr");
    assert_eq!(
        serde_json::to_value(Source::Assembly).unwrap(),
        serde_json::json!("open.assembly.go.kr")
    );
}

#[test]
fn dashed_iso_date_from_assembly_keeps_value_and_raw() {
    let date = DateValue::from_dashed("2022-09-15");
    assert_eq!(date.value.as_deref(), Some("2022-09-15"));
    assert_eq!(date.raw, "2022-09-15");
}

#[test]
fn dashed_date_that_is_not_a_calendar_date_or_not_dashed_has_no_value() {
    for raw in ["2022-02-30", "20220915", "2022/09/15", "", "２０２２-09-15"] {
        let date = DateValue::from_dashed(raw);
        assert_eq!(date.value, None, "{raw}");
        assert_eq!(date.raw, raw);
    }
}
