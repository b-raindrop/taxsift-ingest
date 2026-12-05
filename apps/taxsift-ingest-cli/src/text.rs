//! `--format text`: 사람이 읽는 간단한 출력. 계약 대상이 아니므로 JSON 문서에서 필요한 값만 골라 쓴다.

use serde_json::Value;

/// 본문처럼 줄바꿈이 있는 값. 이스케이프하지 않은 원문이다.
fn raw<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// 한 줄짜리 필드(번호·제목·날짜 등). 줄바꿈과 탭도 글자로 바꿔 다른 줄을 끼워 넣지 못하게 한다.
fn field(value: &Value, pointer: &str) -> String {
    escape_inline(raw(value, pointer))
}

/// `{value, raw}` 날짜는 해석한 값을 쓰고, 해석하지 못했으면 원천 값을 쓴다.
fn date(value: &Value, pointer: &str) -> String {
    match raw(value, &format!("{pointer}/value")) {
        "" => field(value, &format!("{pointer}/raw")),
        parsed => escape_inline(parsed),
    }
}

/// 성공 JSON 문서를 사람이 읽는 텍스트로 바꾼다.
pub fn render(document: &Value) -> String {
    let mut text = match raw(document, "/kind") {
        "search_result" => search(document),
        "document" => detail(document),
        "law_search_result" => law_search(document),
        "law_document" => law_detail(document),
        "law_article" => law_article(document),
        "law_version_list" => law_versions(document),
        "law_article_history" => law_history(document),
        "law_delegation" => law_delegation(document),
        "case_search_result" => case_search(document),
        "case_document" => case_detail(document),
        "bill_search_result" => bill_search(document),
        "bill_document" => bill_detail(document),
        "admin_rule_search_result" => admin_rule_search(document),
        "admin_rule_document" => admin_rule_detail(document),
        _ => format!("{document}\n"),
    };
    // 국세·법령·의안 출력에는 출처를 남긴다(cli-spec 9절). JSON의 attribution을 그대로 쓴다.
    if document.get("attribution").is_some() {
        text.push_str(&format!("출처: {}\n", field(document, "/attribution")));
    }
    escape_controls(&text)
}

/// 터미널에 그대로 내보내면 안 되는 글자: 제어 문자와, 글자 순서를 바꿔 보이게 하는 양방향 서식 문자
/// (U+061C, U+200E·U+200F, U+202A~U+202E, U+2066~U+2069). 서식 문자는 `is_control`에 들지 않는다.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// 한 줄로 보여야 하는 값의 제어 문자와 양방향 서식 문자를 모두 글자로 바꾼다. 줄바꿈은 `\n`, 탭은 `\t`로 쓴다.
pub fn escape_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if is_unsafe(c) => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// 터미널이 해석할 수 있는 제어 문자와 양방향 서식 문자를 `\u{1b}` 같은 글자로 바꾼다. 원천 문자열과 인자는 믿지 않는다.
/// 줄바꿈과 탭은 본문 모양에 필요해서 남긴다. JSON 출력은 serde가 이미 이스케이프한다.
pub fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_unsafe(c) && c != '\n' && c != '\t' {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

fn search(document: &Value) -> String {
    let mut out = String::new();
    for item in document["items"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{}  {}  {}\n",
            field(item, "/document_number"),
            field(item, "/title"),
            date(item, "/produced_date")
        ));
    }
    out.push_str(&page_info(document));
    out
}

/// `페이지 1 (이번 3건, 전체 3건, 다음 페이지 없음)` 한 줄.
fn page_info(document: &Value) -> String {
    let page = &document["pagination"];
    let total = page["total"]
        .as_u64()
        .map_or("전체 알 수 없음".to_string(), |t| {
            format!("전체 {t}건")
        });
    let next = page["next_page"]
        .as_u64()
        .map_or("다음 페이지 없음".to_string(), |n| {
            format!("다음 페이지 {n}")
        });
    format!(
        "페이지 {} (이번 {}건, {total}, {next})\n",
        page["page"], page["returned"]
    )
}

fn law_search(document: &Value) -> String {
    let mut out = String::new();
    for item in document["items"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{}  {}  {}  시행 {}\n",
            field(item, "/law_id"),
            field(item, "/name"),
            field(item, "/law_kind"),
            date(item, "/effective_date")
        ));
    }
    out.push_str(&page_info(document));
    out
}

fn law_detail(document: &Value) -> String {
    let law = &document["law"];
    let mut out = format!(
        "법령명: {}\n구분: {}\n시행일자: {}\n법령ID: {}\n\n",
        field(law, "/name"),
        field(law, "/law_kind"),
        date(law, "/effective_date"),
        field(law, "/law_id")
    );
    let full_text = &document["full_text"];
    out.push_str(raw(full_text, "/text"));
    out.push('\n');
    if let Some(next) = full_text["next_offset"].as_u64() {
        out.push_str(&format!("(본문이 잘렸다. 이어 읽기: --offset {next})\n"));
    }
    out.push_str(&law_parts(document));
    out
}

/// `--include`로 요청한 부칙·개정문·제개정이유. 요청하지 않은 항목(`null`)은 쓰지 않는다.
fn law_parts(document: &Value) -> String {
    const NOT_PROVIDED: &str = "원천이 주지 않았다";
    let mut out = String::new();
    let provisions = &document["supplementary_provisions"];
    if !provisions.is_null() {
        let texts: Vec<&str> = provisions["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| raw(item, "/text"))
            .collect();
        match texts.len() {
            0 => out.push_str(&format!("\n[부칙] {NOT_PROVIDED}\n")),
            count => out.push_str(&format!("\n[부칙 {count}건]\n{}\n", texts.join("\n\n"))),
        }
    }
    for (key, title) in [
        ("amendment_text", "개정문"),
        ("revision_reason", "제개정이유"),
    ] {
        let part = &document[key];
        if part.is_null() {
            continue;
        }
        match part["text"].as_str() {
            Some(text) => out.push_str(&format!("\n[{title}]\n{text}\n")),
            None => out.push_str(&format!("\n[{title}] {NOT_PROVIDED}\n")),
        }
    }
    out
}

fn law_article(document: &Value) -> String {
    let (law, article) = (&document["law"], &document["article"]);
    let title = match field(article, "/title") {
        title if title.is_empty() => String::new(),
        title => format!(" {title}"),
    };
    format!(
        "법령명: {}\n법령ID: {}\n조문: {}{title}\n시행일자: {}\n\n{}\n",
        field(law, "/name"),
        field(law, "/law_id"),
        field(article, "/label"),
        date(article, "/effective_date"),
        raw(article, "/text")
    )
}

/// 시행본마다 한 줄: 시행일, 상태, 공포일·공포번호, 제개정 구분, 법령일련번호.
fn law_versions(document: &Value) -> String {
    let items = document["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let first = items.first().unwrap_or(&Value::Null);
    let mut out = format!(
        "법령명: {}\n법령ID: {}\n\n",
        field(first, "/name"),
        field(document, "/request/law_id")
    );
    for item in items {
        out.push_str(&format!(
            "시행 {}  {}  공포 {} 제{}호  {}  법령일련번호 {}\n",
            date(item, "/effective_date"),
            field(item, "/status"),
            date(item, "/promulgation_date"),
            field(item, "/promulgation_no"),
            field(item, "/revision_type"),
            field(item, "/law_serial_no")
        ));
    }
    out.push_str(&format!("시행본 {}건\n", document["total"]));
    out
}

/// 변경마다 한 줄: 조문변경일, 변경사유, 공포일·공포번호, 제개정 구분, 법령일련번호.
/// 공포본의 시행일이 조문변경일과 다르면(늦춘 시행) 그 시행일을 덧붙인다.
fn law_history(document: &Value) -> String {
    let mut out = format!(
        "법령명: {}\n법령ID: {}\n조문: {}\n\n",
        field(document, "/law/name"),
        field(document, "/law/law_id"),
        field(document, "/article/label")
    );
    let items = document["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for item in items {
        out.push_str(&format!(
            "변경 {}  {}  공포 {} 제{}호  {}  법령일련번호 {}",
            date(item, "/effective_date"),
            field(item, "/change_reason"),
            date(item, "/promulgation_date"),
            field(item, "/promulgation_no"),
            field(item, "/revision_type"),
            field(item, "/law_serial_no")
        ));
        let law_effective = raw(item, "/law_effective_date/raw");
        if !law_effective.is_empty() && law_effective != raw(item, "/effective_date/raw") {
            out.push_str(&format!(
                "  법령 시행 {}",
                date(item, "/law_effective_date")
            ));
        }
        out.push('\n');
    }
    out.push_str(&format!("변경 이력 {}건\n", document["total"]));
    out
}

/// 하위 조문 하나: `소득세법 시행령(003956) 제38조`. 법령ID를 찾지 못했으면 `?`를 쓴다.
fn delegated(article: &Value) -> String {
    let law_id = match raw(article, "/law_id") {
        "" => "?".to_string(),
        _ => field(article, "/law_id"),
    };
    format!(
        "{}({law_id}) {}",
        field(article, "/law_name"),
        field(article, "/label")
    )
}

/// 위임 연결마다 한 줄: `법률 조문 → 시행령 조문[ → 시행규칙 조문]`, 직접 위임은 `법률 조문 → 시행규칙 조문`.
/// 위임한 조문이 없는 법률 조문은 `→ 없음`이다. 3단비교가 현행만 준다는 것을 머리에 적는다.
fn law_delegation(document: &Value) -> String {
    let mut out = format!(
        "법령명: {}\n법령ID: {}\n기준: 현행(3단비교 시행일 {})\n\n",
        field(document, "/law/name"),
        field(document, "/law/law_id"),
        date(document, "/law/effective_date")
    );
    if document["available"] != Value::Bool(true) {
        out.push_str("3단비교 없음\n");
        return out;
    }
    fn list(value: &Value) -> &[Value] {
        value.as_array().map(Vec::as_slice).unwrap_or(&[])
    }
    for article in list(&document["articles"]) {
        let label = field(article, "/article/label");
        let decrees = list(&article["decrees"]);
        let direct_rules = list(&article["direct_rules"]);
        for decree in decrees {
            let head = format!("{label} → {}", delegated(&decree["article"]));
            let rules = list(&decree["rules"]);
            if rules.is_empty() {
                out.push_str(&format!("{head}\n"));
            }
            for rule in rules {
                out.push_str(&format!("{head} → {}\n", delegated(rule)));
            }
        }
        for rule in direct_rules {
            out.push_str(&format!("{label} → {}\n", delegated(rule)));
        }
        if decrees.is_empty() && direct_rules.is_empty() {
            out.push_str(&format!("{label} → 없음\n"));
        }
        // `--include admin-rules`로 요청했을 때만 배열이다. 요청하지 않으면 `null`이다.
        for rule in list(&article["admin_rules"]) {
            out.push_str(&format!(
                "{label} ⇒ {} ({})\n",
                field(rule, "/name"),
                field(rule, "/label")
            ));
        }
    }
    out
}

fn detail(document: &Value) -> String {
    let doc = &document["document"];
    let mut out = format!(
        "문서번호: {}\n제목: {}\n유형: {}\n생산일자: {}\nID: {}\n\n",
        field(doc, "/document_number"),
        field(doc, "/title"),
        field(doc, "/type_name"),
        date(doc, "/produced_date"),
        field(doc, "/id")
    );
    let full_text = &doc["full_text"];
    match full_text["text"].as_str() {
        Some(text) => out.push_str(text),
        None => out.push_str("(원천이 본문을 제공하지 않았다)"),
    }
    out.push('\n');
    if let Some(next) = full_text["next_offset"].as_u64() {
        out.push_str(&format!("(본문이 잘렸다. 이어 읽기: --offset {next})\n"));
    }
    out
}

/// 규칙마다 한 줄: ID, 발령일, 이름, 소관 부서(없으면 생략).
fn admin_rule_search(document: &Value) -> String {
    let mut out = String::new();
    for item in document["items"].as_array().into_iter().flatten() {
        let department = field(item, "/department");
        let department = if department.is_empty() {
            String::new()
        } else {
            format!(" ({department})")
        };
        out.push_str(&format!(
            "{} {} {}{department}\n",
            field(item, "/id"),
            date(item, "/issued_date"),
            field(item, "/name"),
        ));
    }
    out.push_str(&page_info(document));
    out
}

/// 규칙 이름, 유형, 고른 판, 첨부 파일 ID, 본문.
fn admin_rule_detail(document: &Value) -> String {
    let rule = &document["rule"];
    let version = &document["version"];
    let type_name = match raw(rule, "/type") {
        "notice" => "고시",
        "directive" => "훈령",
        other => other,
    };
    let issue_no = field(version, "/issue_no");
    let issue_no = if issue_no.is_empty() {
        String::new()
    } else {
        format!(", 발령번호 {issue_no}")
    };
    let mut out = format!(
        "규칙: {}\n유형: {}\nID: {}\n판: {} (발령 {}{issue_no})\n",
        field(rule, "/name"),
        escape_inline(type_name),
        field(rule, "/id"),
        field(version, "/id"),
        date(version, "/issued_date"),
    );
    let file_id = field(document, "/file_id");
    if !file_id.is_empty() {
        out.push_str(&format!("첨부 파일ID: {file_id}\n"));
    }
    out.push('\n');
    let full_text = &document["full_text"];
    match full_text["text"].as_str() {
        Some(text) => out.push_str(text),
        None => out.push_str("(원천이 본문을 제공하지 않았다)"),
    }
    out.push('\n');
    if let Some(next) = full_text["next_offset"].as_u64() {
        out.push_str(&format!("(본문이 잘렸다. 이어 읽기: --offset {next})\n"));
    }
    out
}

/// 판결·결정마다 한 줄: 사건번호, 사건명, 법원(헌재는 없음), 날짜, 일련번호.
fn case_search(document: &Value) -> String {
    let mut out = String::new();
    for item in document["items"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{}  {}  {}  {}  id {}\n",
            field(item, "/case_number"),
            field(item, "/case_name"),
            field(item, "/court_name"),
            date(item, "/decided_date"),
            field(item, "/id")
        ));
    }
    out.push_str(&page_info(document));
    out
}

/// 사건 머리, 원천이 준 본문 항목, 전문. 비어 있는 항목은 쓰지 않는다.
fn case_detail(document: &Value) -> String {
    let case = &document["case"];
    let constitutional = raw(case, "/type") == "constitutional";
    let mut out = format!(
        "사건번호: {}\n사건명: {}\n",
        field(case, "/case_number"),
        field(case, "/case_name")
    );
    for (label, pointer) in [
        ("법원", "/court_name"),
        ("유형", "/decision_type"),
        ("사건종류", "/case_type_name"),
    ] {
        let value = field(case, pointer);
        if !value.is_empty() {
            out.push_str(&format!("{label}: {value}\n"));
        }
    }
    let date_label = if constitutional {
        "종국일자"
    } else {
        "선고일자"
    };
    out.push_str(&format!(
        "{date_label}: {}\nID: {}\n",
        date(case, "/decided_date"),
        field(case, "/id")
    ));
    let summary = if constitutional {
        "결정요지"
    } else {
        "판결요지"
    };
    for (title, key) in [
        ("판시사항", "holdings"),
        (summary, "summary"),
        ("참조조문", "referenced_provisions"),
        ("참조판례", "referenced_cases"),
        ("심판대상조문", "target_provisions"),
    ] {
        if let Some(text) = document[key]["text"].as_str() {
            out.push_str(&format!("\n[{title}]\n{text}\n"));
        }
    }
    let full_text = &document["full_text"];
    out.push_str("\n[본문]\n");
    match full_text["text"].as_str() {
        Some(text) => out.push_str(text),
        None => out.push_str("(원천이 본문을 제공하지 않았다)"),
    }
    out.push('\n');
    if let Some(next) = full_text["next_offset"].as_u64() {
        out.push_str(&format!("(본문이 잘렸다. 이어 읽기: --offset {next})\n"));
    }
    out
}

/// 의안마다 한 줄: 의안번호, 의안명, 제안자, 본회의 결과, 의안ID.
fn bill_search(document: &Value) -> String {
    let mut out = String::new();
    for item in document["items"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{}  {}  {}  {}  id {}\n",
            field(item, "/bill_no"),
            field(item, "/name"),
            field(item, "/proposer/name"),
            field(item, "/plenary_result"),
            field(item, "/id")
        ));
    }
    out.push_str(&page_info(document));
    out
}

/// 의안 머리, 처리 경과, 보고서 주소, `--include`로 요청한 항목. 값이 없는 줄과 요청하지 않은 항목은 쓰지 않는다.
fn bill_detail(document: &Value) -> String {
    let bill = &document["bill"];
    let mut out = format!(
        "의안명: {}\n의안번호: {} (제{}대)\n의안ID: {}\n",
        field(bill, "/name"),
        field(bill, "/bill_no"),
        bill["assembly"],
        field(bill, "/id")
    );
    // 값이 없는 줄은 쓰지 않는다. 여러 값을 잇는 줄은 있는 값만 공백으로 잇는다.
    let line = |label: &str, values: &[String]| {
        let present: Vec<&str> = values
            .iter()
            .map(String::as_str)
            .filter(|v| !v.is_empty())
            .collect();
        if present.is_empty() {
            String::new()
        } else {
            format!("{label}: {}\n", present.join(" "))
        }
    };
    let plenary = &document["process"]["plenary"];
    let promulgation = &bill["promulgation"];
    for (label, values) in [
        ("제안자", vec![field(bill, "/proposer/name")]),
        ("제안일", vec![date(bill, "/proposed_date")]),
        ("소관위원회", vec![field(bill, "/committee")]),
        ("본회의", vec![field(plenary, "/meeting_name")]),
        (
            "본회의 결과",
            vec![field(plenary, "/result"), date(plenary, "/decided_date")],
        ),
        (
            "공포",
            vec![
                field(promulgation, "/law_name"),
                field(promulgation, "/number"),
                date(promulgation, "/date"),
            ],
        ),
        ("상세 화면", vec![field(bill, "/detail_url")]),
    ] {
        out.push_str(&line(label, &values));
    }
    let links = &document["report_links"];
    for (label, pointer) in [
        ("검토·심사보고서", "/review_reports"),
        ("체계자구검토보고서", "/legal_review_reports"),
    ] {
        for format in ["hwp", "pdf"] {
            for url in links
                .pointer(&format!("{pointer}/{format}"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                out.push_str(&format!("{label}({format}): {}\n", escape_inline(url)));
            }
        }
    }
    if let Some(reason) = document["proposal_reason"].as_object() {
        out.push_str("\n[제안이유]\n");
        match reason.get("text").and_then(Value::as_str) {
            Some(text) => out.push_str(text),
            None => out.push_str("(원천이 주지 않았다)"),
        }
        out.push('\n');
    }
    if document["meetings"].is_object() {
        let meetings = &document["meetings"];
        out.push_str(&format!("\n[심사 회의] {}건\n", meetings["total"]));
        for meeting in meetings["items"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "{}  {}  {}\n",
                date(meeting, "/date"),
                field(meeting, "/meeting_name"),
                field(meeting, "/result")
            ));
        }
    }
    if document["merged_bills"].is_object() {
        let merged = &document["merged_bills"];
        out.push_str(&format!("\n[반영된 의안] {}건\n", merged["total"]));
        for item in merged["items"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "{}  {}  {}  {}  id {}\n",
                field(item, "/bill_no"),
                field(item, "/name"),
                field(item, "/proposer_name"),
                field(item, "/plenary_result"),
                field(item, "/id")
            ));
        }
    }
    out
}
