//! 국세 본문 HTML의 텍스트 변환(output-contract.md 5절).

use scraper::{ElementRef, Html, Node};

/// 줄을 바꾸는 블록 요소. `br`도 같은 규칙으로 처리한다.
const BLOCK_ELEMENTS: [&str; 16] = [
    "p", "div", "br", "li", "tr", "td", "th", "table", "h1", "h2", "h3", "h4", "h5", "h6", "ul",
    "ol",
];

/// HTML을 줄 단위 텍스트로 바꾼다.
///
/// `script`·`style`은 내용까지 지우고, 블록 요소 경계에서 줄을 바꾼다. 엔티티는 글자로 바꾸며
/// `&nbsp;`는 공백이 된다. 줄마다 앞뒤 공백을 지우고 빈 줄은 버린다. 깨진 HTML도 panic하지 않는다.
pub fn html_to_text(html: &str) -> String {
    let fragment = Html::parse_fragment(html);
    let mut raw = String::new();
    collect(fragment.root_element(), &mut raw);
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect(element: ElementRef<'_>, out: &mut String) {
    let name = element.value().name();
    if name == "script" || name == "style" {
        return;
    }
    let block = BLOCK_ELEMENTS.contains(&name);
    if block {
        out.push('\n');
    }
    for child in element.children() {
        match child.value() {
            Node::Text(text) => out.push_str(&text.replace('\u{a0}', " ")),
            Node::Element(_) => {
                if let Some(child) = ElementRef::wrap(child) {
                    collect(child, out);
                }
            }
            _ => {}
        }
    }
    if block {
        out.push('\n');
    }
}
