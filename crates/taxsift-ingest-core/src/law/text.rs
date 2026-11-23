//! 조문 단위 해석과 본문 조립(output-contract.md 5절 "법령 본문의 텍스트 변환").

use serde_json::Value;

/// 배열이면 원소들, 객체 하나면 그 객체, 없거나 다른 형태면 빈 목록.
fn each(value: Option<&Value>) -> Vec<&Value> {
    match value {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(object @ Value::Object(_)) => vec![object],
        _ => Vec::new(),
    }
}

/// 문자열 또는 문자열 배열을 앞뒤 공백을 지우고 빈 값을 뺀 줄로 모은다.
fn push_lines(value: Option<&Value>, lines: &mut Vec<String>) {
    match value {
        Some(Value::String(s)) => {
            let s = s.trim();
            if !s.is_empty() {
                lines.push(s.to_string());
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                push_lines(Some(item), lines);
            }
        }
        _ => {}
    }
}

/// `조문.조문단위`. `조문`이 없으면 `None`이 아니라 호출자가 먼저 걸러야 한다.
pub(super) fn units(doc: &Value) -> Option<Vec<&Value>> {
    let units = doc.get("조문")?.get("조문단위")?;
    matches!(units, Value::Array(_) | Value::Object(_)).then(|| each(Some(units)))
}

/// 조문 단위 하나의 줄들. 조문내용, 항내용, 호내용, 목내용 순서다.
fn unit_lines(unit: &Value, lines: &mut Vec<String>) {
    push_lines(unit.get("조문내용"), lines);
    for clause in each(unit.get("항")) {
        push_lines(clause.get("항내용"), lines);
        for item in each(clause.get("호")) {
            push_lines(item.get("호내용"), lines);
            for sub in each(item.get("목")) {
                push_lines(sub.get("목내용"), lines);
            }
        }
        // 참고 코드는 목이 항의 형제로 온다고 적었다(law-interface.md 6절).
        for sub in each(clause.get("목")) {
            push_lines(sub.get("목내용"), lines);
        }
    }
}

pub(super) fn unit_text(unit: &Value) -> String {
    let mut lines = Vec::new();
    unit_lines(unit, &mut lines);
    lines.join("\n")
}

/// 전문 본문. 장·절 제목 행도 포함하고 부칙·개정문·제개정이유는 보지 않는다.
pub(super) fn law_text(units: &[&Value]) -> String {
    let mut lines = Vec::new();
    for unit in units {
        unit_lines(unit, &mut lines);
    }
    lines.join("\n")
}

/// 부칙내용·개정문내용·제개정이유내용처럼 줄을 담은 값(문자열, 또는 문자열을 몇 겹이든 담은 배열)을
/// 줄마다 앞뒤 공백을 지우고 빈 줄을 뺀 뒤 `\n`으로 잇는다(#52). 문자열 안의 줄바꿈도 줄 경계로 본다.
/// 문자열·배열이 아닌 값이 섞이면 `None`이다. 줄마다 할당하지 않고 결과 버퍼 하나에 바로 쓴다.
/// 결과는 원천 JSON 바이트 수를 넘지 않고(줄 하나에 구분자 하나), 원천 응답은 HTTP 전송의 본문 상한
/// (ureq `read_to_vec`의 `MAX_BODY_SIZE`) 안이다.
pub(super) fn joined_lines(value: &Value) -> Option<String> {
    fn collect(value: &Value, out: &mut String) -> Option<()> {
        match value {
            Value::String(s) => {
                for line in s.lines().map(str::trim).filter(|line| !line.is_empty()) {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(line);
                }
                Some(())
            }
            Value::Array(items) => items.iter().try_for_each(|item| collect(item, out)),
            _ => None,
        }
    }
    let mut out = String::new();
    collect(value, &mut out)?;
    Some(out)
}

fn number<T: std::str::FromStr>(unit: &Value, key: &str) -> Option<T> {
    unit.get(key)?.as_str()?.trim().parse().ok()
}

/// 조문 행(`조문여부`=`조문`)이고 조문번호·가지번호가 같은지.
pub(super) fn is_article(unit: &Value, article: u16, branch: Option<u8>) -> bool {
    if unit.get("조문여부").and_then(Value::as_str) != Some("조문") {
        return false;
    }
    if number::<u16>(unit, "조문번호") != Some(article) {
        return false;
    }
    let unit_branch = match unit.get("조문가지번호").and_then(Value::as_str) {
        None => None,
        Some(s) if s.trim().is_empty() => None,
        Some(_) => match number::<u8>(unit, "조문가지번호") {
            Some(b) => Some(b),
            None => return false,
        },
    };
    unit_branch == branch
}
