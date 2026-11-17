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

/// 줄을 바꾸는 블록 요소. `br`도 같은 규칙으로 처리한다.
const BLOCK_ELEMENTS: [&str; 16] = [
    "p", "div", "br", "li", "tr", "td", "th", "table", "h1", "h2", "h3", "h4", "h5", "h6", "ul",
    "ol",
];

/// HTML을 줄 단위 텍스트로 바꾼다.
///
/// `script`·`style`은 내용까지 지우고, 블록 요소의 시작·끝 태그에서 줄을 바꾼다. 엔티티는 글자로 바꾸며
/// `&nbsp;`는 공백이 된다. 줄마다 앞뒤 공백을 지우고 빈 줄은 버린다. 깨진 HTML도 panic하지 않는다.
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
                match (tag.kind, name) {
                    // 트리 빌더가 하던 상태 전환을 직접 지정해, 내용이 태그로 해석되지 않게 한다.
                    (TagKind::StartTag, "script") => {
                        self.skipping.set(true);
                        return TokenSinkResult::RawData(RawKind::ScriptData);
                    }
                    (TagKind::StartTag, "style") => {
                        self.skipping.set(true);
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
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
