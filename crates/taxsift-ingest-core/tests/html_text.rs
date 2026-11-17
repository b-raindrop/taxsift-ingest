mod support;

use taxsift_ingest_core::html_text::html_to_text;

#[test]
fn paragraphs_become_separate_lines() {
    assert_eq!(html_to_text("<p>가</p><p>나</p>"), "가\n나");
}

#[test]
fn br_breaks_line() {
    assert_eq!(html_to_text("가<br>나<br/>다"), "가\n나\n다");
}

#[test]
fn table_cells_each_on_own_line() {
    let html = "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>";
    assert_eq!(html_to_text(html), "A\nB\n1\n2");
}

#[test]
fn list_items_and_headings_each_on_own_line() {
    assert_eq!(
        html_to_text("<h1>제목</h1><ul><li>하나</li><li>둘</li></ul>"),
        "제목\n하나\n둘"
    );
}

#[test]
fn script_and_style_content_removed() {
    let html = "<style>p{color:red}</style><p>본문</p><script>var a = 1;</script>";
    assert_eq!(html_to_text(html), "본문");
}

#[test]
fn named_entities_decoded_and_nbsp_becomes_space() {
    assert_eq!(
        html_to_text("<p>a&nbsp;b &amp; c &lt;d&gt;</p>"),
        "a b & c <d>"
    );
}

#[test]
fn numeric_entities_decoded() {
    assert_eq!(html_to_text("<p>&#65;&#x42;&#xAC00;</p>"), "AB가");
}

#[test]
fn nested_inline_tags_keep_text_on_one_line() {
    assert_eq!(
        html_to_text("<p><span>상속인 </span><b>甲</b><a href=\"x\">은</a> 사망</p>"),
        "상속인 甲은 사망"
    );
}

#[test]
fn line_edges_trimmed_and_blank_lines_dropped() {
    assert_eq!(
        html_to_text("<p>  가  </p><p>&nbsp;</p><p>   </p><div>\n\n</div><p>나</p>"),
        "가\n나"
    );
}

#[test]
fn text_is_not_rewritten_otherwise() {
    assert_eq!(html_to_text("<p>A  b “Q” ‘x’ ①</p>"), "A  b “Q” ‘x’ ①");
}

#[test]
fn malformed_html_does_not_panic() {
    for html in [
        "<p>열림",
        "<div><p>가</div></span>",
        "<<>>&",
        "<table><td>x",
        "</p></p>",
        "&#xFFFFFFFF;",
        "<script>",
    ] {
        let _ = html_to_text(html);
    }
    assert_eq!(html_to_text("<p>열림<div>다음"), "열림\n다음");
}

#[test]
fn empty_input_gives_empty_string() {
    assert_eq!(html_to_text(""), "");
}

#[test]
fn advance_ruling_sample_html_converts_to_text_lines() {
    let sample: serde_json::Value = serde_json::from_str(&support::sample(
        "source-samples/detail-advance-ruling.response.json",
    ))
    .unwrap();
    let list = sample["data"]["ASIQTB002PR01"]["dcmHwpEditorDVOList"]
        .as_array()
        .unwrap();
    let html = list
        .iter()
        .find(|e| e["dcmFleTy"] == "html")
        .and_then(|e| e["dcmFleByte"].as_str())
        .unwrap();

    let text = html_to_text(html);

    // 태그 잔재 없음(`&lt;개정 …&gt;`는 글자 `<`가 되므로 태그 시작 모양만 본다).
    for tag_start in ["<p", "</", "<span", "<a ", "<body", "<html"] {
        assert!(!text.contains(tag_start), "tag remnant {tag_start}");
    }
    // 아래 구절은 표본 HTML을 읽고 옮겼다.
    assert!(text.contains("1. 사실관계"));
    assert!(text.contains("○ 2026.6월 甲의 父 사망"));
    assert!(text.contains("<개정 2024.03.15.>"));
    assert!(text.lines().count() > 1);
}

#[test]
fn deeply_nested_html_converts_without_stack_overflow() {
    // 원천이 깊게 중첩된 HTML을 보내도 프로세스가 죽지 않아야 한다(보안 리뷰).
    let depth = 200_000;
    let html = format!("{}x{}", "<span>".repeat(depth), "</span>".repeat(depth));

    assert_eq!(html_to_text(&html), "x");
}

#[test]
fn tag_like_text_inside_textarea_is_kept_as_text() {
    // textarea는 RCDATA다. 안의 <script>는 태그가 아니라 글자이고 지우면 원문이 바뀐다.
    let html = "<textarea>법률상 <script>중요 내용</script></textarea><p>다음 문단</p>";

    assert_eq!(
        html_to_text(html),
        "법률상 <script>중요 내용</script>\n다음 문단"
    );
}

#[test]
fn title_is_rcdata_with_entities_decoded_and_tags_kept() {
    assert_eq!(
        html_to_text("<title>a &amp; <b>b</b></title>"),
        "a & <b>b</b>"
    );
}

#[test]
fn tag_like_text_inside_rawtext_elements_is_kept() {
    for tag in ["xmp", "iframe", "noembed", "noframes", "noscript"] {
        let html = format!("<{tag}><p>그대로 &amp;</p></{tag}>");
        assert_eq!(html_to_text(&html), "<p>그대로 &amp;</p>", "{tag}");
    }
}

#[test]
fn everything_after_plaintext_is_text() {
    assert_eq!(html_to_text("<plaintext><p>a</p>"), "<p>a</p>");
}
