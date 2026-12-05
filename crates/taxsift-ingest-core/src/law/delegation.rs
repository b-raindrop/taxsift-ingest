//! 위임조문 3단비교(#100, `lawService.do?target=thdCmp&knd=2`). 명세: cli-spec.md 8절 `law delegation`,
//! output-contract.md 7절 `law_delegation`. 원천은 현행 법률의 비교만 준다(law-interface.md 15절).

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use super::{
    ArticleRef, LawClient, article_label, invalid, is_compact_date, jo, optional_text,
    parse_article, text_field, validate_law_id,
};
use crate::http::Transport;
use crate::model::{DateValue, Source};
use crate::{Error, FormatReason, NotFoundTarget};

/// 하위 법령 이름으로 찾는 현행법령 검색의 쪽 크기(가이드 최대 100).
const NAME_SEARCH_LIMIT: u32 = 100;

/// 법률 하나의 위임조문 3단비교. 출력 계약 7절 `law_delegation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LawDelegation {
    pub law: DelegationLaw,
    /// `삼단비교존재여부`가 `Y`인지.
    pub available: bool,
    /// 원천 순서. `available`이 `false`이면 비어 있다.
    pub articles: Vec<DelegatingArticle>,
}

/// 3단비교 응답의 `기본정보`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DelegationLaw {
    pub law_id: String,
    pub law_serial_no: String,
    pub name: String,
    pub promulgation_date: DateValue,
    /// 앞의 0을 지킨다.
    pub promulgation_no: String,
    /// 3단비교가 기준으로 삼은 시행일. 같은 공포본의 현행 시행본 시행일과 다를 수 있다.
    pub effective_date: DateValue,
    pub revision_type: Option<String>,
}

/// 법률 조문 하나와 그 조문이 위임한 하위 조문.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DelegatingArticle {
    pub article: ArticleRef,
    pub decrees: Vec<DelegatedDecree>,
    /// 시행령 조문 없이 온 시행규칙 조문.
    pub direct_rules: Vec<DelegatedArticle>,
    /// 인용조문 3단비교(`knd=1`)의 위임 행정규칙(#106). `--include admin-rules`가 없으면 `None`이다.
    pub admin_rules: Option<Vec<DelegatedAdminRule>>,
}

/// 법률 조문이 위임한 행정규칙의 이름과 조문. 원천이 규칙 ID와 조문이 속한 법령을 주지 않는다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DelegatedAdminRule {
    pub name: String,
    pub number: u16,
    pub branch: Option<u8>,
    pub label: String,
}

/// 시행령 조문과 그 조문이 위임한 시행규칙 조문.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DelegatedDecree {
    pub article: DelegatedArticle,
    pub rules: Vec<DelegatedArticle>,
}

/// 하위 조문. 원천은 법령명만 주므로 `law_id`는 이름이 정확히 같은 현행 법령이 1건일 때만 있다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DelegatedArticle {
    pub law_id: Option<String>,
    pub law_name: String,
    pub number: u16,
    pub branch: Option<u8>,
    pub label: String,
    pub jo: String,
}

impl<T: Transport> LawClient<T> {
    /// 법률의 위임조문 3단비교. `article`이 있으면 그 조문만 낸다. 원천에 조문 인자가 없어 전체를 받아 고른다.
    pub fn delegation(
        &self,
        law_id: &str,
        article: Option<&str>,
        include_admin_rules: bool,
    ) -> Result<LawDelegation, Error> {
        validate_law_id(law_id)?;
        let wanted = article.map(parse_article).transpose()?;
        let response = self.send(
            "lawService.do",
            &[("target", "thdCmp"), ("knd", "2"), ("ID", law_id)],
        )?;
        // 없는 법령ID는 HTTP 200에 빈 본문으로 왔다(law-interface.md 15절). 시행본 목록으로 법령이 있는지 가린다.
        if (200..300).contains(&response.status)
            && response.body.iter().all(u8::is_ascii_whitespace)
        {
            return Err(match self.law_exists(law_id) {
                Ok(false) => Error::NotFound {
                    target: NotFoundTarget::Law {
                        law_id: law_id.to_string(),
                    },
                },
                Ok(true) => Error::SourceFormat {
                    system: Source::Law,
                    http_status: Some(response.status),
                    content_type: response.content_type.clone().filter(|ct| !self.leaks(ct)),
                    reason: FormatReason::UnexpectedStructure,
                },
                Err(error) => error,
            });
        }
        let body = self.judge(&response)?;
        let service = body
            .value
            .get("LspttnThdCmpLawXService")
            .ok_or_else(|| body.unexpected())?;
        let info = service.get("기본정보").ok_or_else(|| body.unexpected())?;
        if text_field(info, "법령ID") != Some(law_id) {
            return Err(body.unexpected());
        }
        let name = text_field(info, "법령명").ok_or_else(|| body.unexpected())?;
        // 시행령의 법령ID를 넣으면 그 시행령에 위임한 법률 가운데 하나의 비교가 온다(소득세법 시행령은 법인세법).
        if text_field(info, "기준법령명").is_some_and(|basis| basis != name) {
            return Err(invalid(
                "--law-id",
                law_id,
                "법률의 법령ID여야 한다. 시행령·시행규칙의 법령ID를 넣으면 다른 법률의 3단비교가 온다",
            ));
        }
        let law = delegation_law(info, law_id, name).ok_or_else(|| body.unexpected())?;
        let available = match text_field(info, "삼단비교존재여부") {
            Some("Y") => true,
            Some("N") => false,
            _ => return Err(body.unexpected()),
        };
        let mut articles = Vec::new();
        if available {
            let rows: Vec<&Value> = match service
                .get("위임조문삼단비교")
                .and_then(|comparison| comparison.get("법률조문"))
            {
                Some(Value::Array(rows)) if !rows.is_empty() => rows.iter().collect(),
                Some(row @ Value::Object(_)) => vec![row],
                _ => return Err(body.unexpected()),
            };
            articles = group_rows(&rows).ok_or_else(|| body.unexpected())?;
            if let Some((number, branch)) = wanted {
                let found = articles
                    .into_iter()
                    .find(|a| a.article.number == number && a.article.branch == branch)
                    .ok_or_else(|| Error::NotFound {
                        target: NotFoundTarget::Article {
                            law_id: law_id.to_string(),
                            article: article_label(number, branch),
                        },
                    })?;
                articles = vec![found];
            }
            if include_admin_rules {
                self.attach_admin_rules(law_id, &mut articles, wanted.is_some())?;
            }
        }
        let mut result = LawDelegation {
            law,
            available,
            articles,
        };
        // 하위 법령 이름을 검색어로 보내기 전에 거절한다.
        self.reject_echoed_oc(&body, &result)?;
        self.resolve_law_ids(&mut result.articles)?;
        Ok(result)
    }

    /// 인용조문 3단비교(`knd=1`)를 받아 `articles`의 법률 조문마다 위임 행정규칙을 넣는다(cli-spec.md 8절).
    /// `articles`는 `--article`로 이미 고른 조문이다(`filtered`). 그 밖의 조문의 규칙은 출력에 쓰지 않으므로 보지 않는다.
    fn attach_admin_rules(
        &self,
        law_id: &str,
        articles: &mut [DelegatingArticle],
        filtered: bool,
    ) -> Result<(), Error> {
        let response = self.send(
            "lawService.do",
            &[("target", "thdCmp"), ("knd", "1"), ("ID", law_id)],
        )?;
        let body = self.judge(&response)?;
        let service = body
            .value
            .get("ThdCmpLawXService")
            .ok_or_else(|| body.unexpected())?;
        let info = service.get("기본정보").ok_or_else(|| body.unexpected())?;
        if text_field(info, "법령ID") != Some(law_id)
            || text_field(info, "삼단비교존재여부") != Some("Y")
        {
            return Err(body.unexpected());
        }
        let rows: Vec<&Value> = match service
            .get("인용조문삼단비교")
            .and_then(|comparison| comparison.get("법률조문"))
        {
            Some(Value::Array(rows)) if !rows.is_empty() => rows.iter().collect(),
            Some(row @ Value::Object(_)) => vec![row],
            _ => return Err(body.unexpected()),
        };
        let wanted: HashSet<ArticleKey> = articles
            .iter()
            .map(|a| (a.article.number, a.article.branch))
            .collect();
        let mut rules =
            admin_rules_by_article(&rows, &wanted, filtered).ok_or_else(|| body.unexpected())?;
        for article in articles {
            let key = (article.article.number, article.article.branch);
            article.admin_rules = Some(rules.remove(&key).unwrap_or_default());
        }
        // 위임 행정규칙이 있는데 위임조문 3단비교에 없는 조문이 남았다.
        if rules.values().any(|found| !found.is_empty()) {
            return Err(body.unexpected());
        }
        Ok(())
    }

    /// 서로 다른 하위 법령 이름마다 현행법령을 한 번 검색해, 이름이 정확히 같은 행이 1건이면 그 법령ID를 넣는다.
    /// 원천 건수가 받은 행보다 많으면 다른 쪽에 같은 이름이 있을 수 있어 넣지 않는다.
    /// 고른 행의 법령ID가 6자리 숫자가 아니면 원천 응답이 틀린 것이라 구조 오류다.
    fn resolve_law_ids(&self, articles: &mut [DelegatingArticle]) -> Result<(), Error> {
        let mut ids: HashMap<String, Option<String>> = HashMap::new();
        for sub in articles.iter_mut().flat_map(sub_articles) {
            if !ids.contains_key(&sub.law_name) {
                let (found, body) = self.search_page(&sub.law_name, 1, NAME_SEARCH_LIMIT)?;
                let complete = found.pagination.total == Some(found.items.len() as u64);
                let mut exact = found.items.iter().filter(|item| item.name == sub.law_name);
                let id = match (exact.next(), exact.next()) {
                    (Some(only), None) if complete => {
                        validate_law_id(&only.law_id).map_err(|_| body.unexpected())?;
                        Some(only.law_id.clone())
                    }
                    _ => None,
                };
                ids.insert(sub.law_name.clone(), id);
            }
            sub.law_id = ids[&sub.law_name].clone();
        }
        Ok(())
    }
}

/// 법률 조문 하나의 하위 조문을 출력 순서(시행령 조문, 그 시행규칙 조문, 직접 위임한 시행규칙 조문)로.
fn sub_articles(article: &mut DelegatingArticle) -> impl Iterator<Item = &mut DelegatedArticle> {
    article
        .decrees
        .iter_mut()
        .flat_map(|decree| std::iter::once(&mut decree.article).chain(decree.rules.iter_mut()))
        .chain(article.direct_rules.iter_mut())
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `기본정보`의 식별 값. 하나라도 없거나 형식이 다르면 `None`이다.
fn delegation_law(info: &Value, law_id: &str, name: &str) -> Option<DelegationLaw> {
    Some(DelegationLaw {
        law_id: law_id.to_string(),
        law_serial_no: text_field(info, "법령일련번호")
            .filter(|s| digits(s))?
            .to_string(),
        name: name.to_string(),
        promulgation_date: DateValue::from_source(
            text_field(info, "공포일자").filter(|d| is_compact_date(d))?,
        ),
        promulgation_no: text_field(info, "공포번호")
            .filter(|s| digits(s))?
            .to_string(),
        effective_date: DateValue::from_source(
            text_field(info, "시행일자").filter(|d| is_compact_date(d))?,
        ),
        revision_type: info
            .get("제개정구분")
            .and_then(|kind| optional_text(kind, "content")),
    })
}

/// `조번호`(4자리, 0 아님)와 `조가지번호`(2자리, `00`은 가지 번호 없음).
fn article_numbers(value: &Value) -> Option<(u16, Option<u8>)> {
    let number: u16 = text_field(value, "조번호")
        .filter(|s| s.len() == 4 && digits(s))?
        .parse()
        .ok()
        .filter(|n| *n > 0)?;
    let branch: u8 = text_field(value, "조가지번호")
        .filter(|s| s.len() == 2 && digits(s))?
        .parse()
        .ok()?;
    Some((number, (branch > 0).then_some(branch)))
}

fn delegated(law_name: String, (number, branch): (u16, Option<u8>)) -> DelegatedArticle {
    DelegatedArticle {
        law_id: None,
        law_name,
        number,
        branch,
        label: article_label(number, branch),
        jo: jo(number, branch),
    }
}

/// 하위 조문 객체. 없거나 `null`이면 `Some(None)`, 객체가 아니면 `None`(구조 오류)이다.
fn sub_object<'a>(row: &'a Value, key: &str) -> Option<Option<&'a Value>> {
    match row.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(object @ Value::Object(_)) => Some(Some(object)),
        Some(_) => None,
    }
}

/// 법률 조문의 키: (조 번호, 가지 번호).
type ArticleKey = (u16, Option<u8>);

/// 하위 조문의 중복 판정 키: (법령명, 조 번호, 가지 번호).
type SubKey = (String, u16, Option<u8>);

fn sub_key(article: &DelegatedArticle) -> SubKey {
    (article.law_name.clone(), article.number, article.branch)
}

/// 인용조문 3단비교의 행에서 법률 조문마다 위임 행정규칙을 모은다. 같은 (이름, 조 번호, 가지 번호)는 처음 나온 자리에 한 번만 둔다.
/// 모든 행의 조번호·가지번호를 확인한다. `filtered`이면 `wanted`에 없는 조문의 규칙은 출력하지 않으므로 보지 않는다.
/// 형식이 다르면 `None`이다.
fn admin_rules_by_article(
    rows: &[&Value],
    wanted: &HashSet<ArticleKey>,
    filtered: bool,
) -> Option<HashMap<ArticleKey, Vec<DelegatedAdminRule>>> {
    let mut found: HashMap<ArticleKey, Vec<DelegatedAdminRule>> = HashMap::new();
    let mut seen: HashSet<(ArticleKey, SubKey)> = HashSet::new();
    for row in rows {
        let key = article_numbers(row)?;
        if filtered && !wanted.contains(&key) {
            continue;
        }
        let list = match row.get("위임행정규칙목록") {
            None | Some(Value::Null) => continue,
            Some(list @ Value::Object(_)) => list,
            Some(_) => return None,
        };
        let rules: Vec<&Value> = match list.get("위임행정규칙")? {
            Value::Array(rules) => rules.iter().collect(),
            rule @ Value::Object(_) => vec![rule],
            _ => return None,
        };
        let entry = found.entry(key).or_default();
        for rule in rules {
            let name = text_field(rule, "위임행정규칙명")?;
            let (number, branch) = admin_rule_numbers(rule)?;
            if seen.insert((key, (name.to_string(), number, branch))) {
                entry.push(DelegatedAdminRule {
                    name: name.to_string(),
                    number,
                    branch,
                    label: article_label(number, branch),
                });
            }
        }
    }
    Some(found)
}

/// `위임행정규칙조번호`(4자리, 0 아님)와 `위임행정규칙조가지번호`(2자리, `00`은 가지 번호 없음).
fn admin_rule_numbers(rule: &Value) -> Option<(u16, Option<u8>)> {
    let number: u16 = text_field(rule, "위임행정규칙조번호")
        .filter(|s| s.len() == 4 && digits(s))?
        .parse()
        .ok()
        .filter(|n| *n > 0)?;
    let branch: u8 = text_field(rule, "위임행정규칙조가지번호")
        .filter(|s| s.len() == 2 && digits(s))?
        .parse()
        .ok()?;
    Some((number, (branch > 0).then_some(branch)))
}

/// (법률 조문, 시행령 조문, 시행규칙 조문) 행을 법률 조문마다 모은다(cli-spec.md 8절).
/// 같은 법률 조문의 행은 이어서 와야 한다. 시행령 조문의 법령명이 빈 문자열이면 바로 앞 행과 같은 시행령 조문이어야 한다.
/// 같은 조문은 처음 나온 자리에 한 번만 둔다. 중복은 해시로 찾아 행 수에 비례하는 시간에 끝난다. 형식이 다르면 `None`이다.
fn group_rows(rows: &[&Value]) -> Option<Vec<DelegatingArticle>> {
    let mut articles: Vec<DelegatingArticle> = Vec::new();
    let mut seen = HashSet::new();
    // 지금 법률 조문 안에서: 시행령 조문 → `decrees`의 자리, (시행령 자리 또는 직접 위임이면 None, 시행규칙 조문).
    let mut decree_index: HashMap<SubKey, usize> = HashMap::new();
    let mut rule_seen: HashSet<(Option<usize>, SubKey)> = HashSet::new();
    let mut previous_decree: Option<DelegatedArticle> = None;
    for row in rows {
        let key = article_numbers(row)?;
        let same_article = articles
            .last()
            .is_some_and(|a| (a.article.number, a.article.branch) == key);
        if !same_article {
            if !seen.insert(key) {
                return None;
            }
            previous_decree = None;
            decree_index.clear();
            rule_seen.clear();
            articles.push(DelegatingArticle {
                article: ArticleRef {
                    number: key.0,
                    branch: key.1,
                    label: article_label(key.0, key.1),
                    jo: jo(key.0, key.1),
                },
                decrees: Vec::new(),
                direct_rules: Vec::new(),
                admin_rules: None,
            });
        }
        let entry = articles.last_mut()?;
        let decree = match sub_object(row, "시행령조문")? {
            None => None,
            Some(sub) => {
                let numbers = article_numbers(sub)?;
                let law_name = match sub.get("법령명")?.as_str()? {
                    "" => previous_decree
                        .as_ref()
                        .filter(|prev| (prev.number, prev.branch) == numbers)?
                        .law_name
                        .clone(),
                    name => name.to_string(),
                };
                Some(delegated(law_name, numbers))
            }
        };
        let rule = match sub_object(row, "시행규칙조문")? {
            None => None,
            Some(sub) => Some(delegated(
                text_field(sub, "법령명")?.to_string(),
                article_numbers(sub)?,
            )),
        };
        let slot = decree.as_ref().map(|decree| {
            *decree_index.entry(sub_key(decree)).or_insert_with(|| {
                entry.decrees.push(DelegatedDecree {
                    article: decree.clone(),
                    rules: Vec::new(),
                });
                entry.decrees.len() - 1
            })
        });
        if let Some(rule) = rule
            && rule_seen.insert((slot, sub_key(&rule)))
        {
            match slot {
                Some(index) => entry.decrees[index].rules.push(rule),
                None => entry.direct_rules.push(rule),
            }
        }
        previous_decree = decree;
    }
    Some(articles)
}
