//! 국세 본문 HTML의 텍스트 변환(output-contract.md 5절).
//!
//! 트리를 만들지 않고 html5ever 토크나이저만 쓴다. 원천이 보낸 HTML이 깊게 중첩돼도
//! 재귀(스택 넘침)나 트리 구성 비용(중첩 깊이의 제곱)이 생기지 않고, 입력 길이에 비례해 끝난다.

use std::cell::{Cell, RefCell};

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

/// 변환할 HTML의 최대 바이트 수. html5ever 토크나이저는 한 태그의 속성 수에 대해 이차 시간이 든다
/// (속성 10만 개, 689KB에서 1.5초, release). 호출자는 이보다 긴 본문을 변환하지 않는다.
/// 실측한 본문 최대는 111KB였다(source-interface.md 6절).
pub const MAX_HTML_BYTES: usize = 1 << 20;
/// 줄을 바꾸는 블록 요소. `br`도 같은 규칙으로 처리한다.
const BLOCK_ELEMENTS: [&str; 16] = [
    "p", "div", "br", "li", "tr", "td", "th", "table", "h1", "h2", "h3", "h4", "h5", "h6", "ul",
    "ol",
];

/// HTML을 줄 단위 텍스트로 바꾼다.
///
/// `script`·`style`은 내용까지 지우고, 블록 요소의 시작·끝 태그에서 줄을 바꾼다. `title`·`textarea` 같은
/// RCDATA·RAWTEXT 요소 안의 태그 모양 글자는 그대로 둔다. 엔티티는 글자로 바꾸며 `&nbsp;`는 공백이 된다.
/// 줄마다 앞뒤 공백을 지우고 빈 줄은 버린다. 깨진 HTML도 panic하지 않는다. 입력 길이는
/// [`MAX_HTML_BYTES`] 이하여야 한다.
pub fn html_to_text(html: &str) -> String {
    let tokenizer = Tokenizer::new(TextSink::default(), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    // 싱크가 Script를 돌려주지 않으므로 feed는 입력을 끝까지 읽는다.
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let raw = tokenizer.sink.out.into_inner();
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct TextSink {
    out: RefCell<String>,
    /// `script`·`style` 안이면 글자를 버린다.
    skipping: Cell<bool>,
}

impl TokenSink for TextSink {
    type Handle = ();

    fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) => {
                let name: &str = &tag.name;
                if tag.kind == TagKind::StartTag
                    && let Some(state) = raw_state(name)
                {
                    // 트리 빌더가 하던 상태 전환(HTML 명세 13.2.6)을 직접 지정한다.
                    // 그래야 이 요소들 안의 태그 모양 글자가 태그로 해석되지 않는다.
                    self.skipping.set(matches!(name, "script" | "style"));
                    return state;
                }
                match (tag.kind, name) {
                    (TagKind::EndTag, "script" | "style") => self.skipping.set(false),
                    _ if BLOCK_ELEMENTS.contains(&name) => self.out.borrow_mut().push('\n'),
                    _ => {}
                }
            }
            Token::CharacterTokens(text) if !self.skipping.get() => {
                self.out.borrow_mut().push_str(&text.replace('\u{a0}', " "));
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// 시작 태그 뒤 토크나이저가 들어갈 상태. `title`·`textarea`는 RCDATA(엔티티만 해석),
/// `script`는 script data, `style` 등은 RAWTEXT, `plaintext`는 문서 끝까지 글자다.
/// `script`·`style`의 내용은 버리고 나머지는 글자로 남긴다.
fn raw_state(name: &str) -> Option<TokenSinkResult<()>> {
    Some(match name {
        "title" | "textarea" => TokenSinkResult::RawData(RawKind::Rcdata),
        "script" => TokenSinkResult::RawData(RawKind::ScriptData),
        "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => {
            TokenSinkResult::RawData(RawKind::Rawtext)
        }
        "plaintext" => TokenSinkResult::Plaintext,
        _ => return None,
    })
}
