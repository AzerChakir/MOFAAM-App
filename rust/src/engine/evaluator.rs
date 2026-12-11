//! (policy, request) -> Allow | Block(reason) | NeedsUrl.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::matcher::{app_matches, domain_matches, normalize_host, split_url, url_pattern_matches};
use crate::domain::{AppIdentity, Blocklist, Policy, Target};

#[derive(Debug, Clone, Copy)]
pub enum Request<'a> {
    /// A DNS lookup: only the host is known.
    Domain(&'a str),
    /// A full URL, seen by the browser extension.
    Url(&'a str),
    /// A started program.
    App(&'a AppIdentity),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockReason {
    pub blocklist_id: i64,
    pub blocklist_name: String,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Block(BlockReason),
    /// The domain is blocked but has URL exceptions. DNS must let it through
    /// so the browser extension can decide on the full URL (R5).
    NeedsUrl,
}

/// Looks up the categories of a host, from the maintained blocklists (R4).
pub trait CategoryIndex {
    fn categories_of(&self, host: &str) -> Vec<String>;
}

pub struct NoCategories;

impl CategoryIndex for NoCategories {
    fn categories_of(&self, _host: &str) -> Vec<String> {
        Vec::new()
    }
}

/// A simple in-memory index. A host inherits the categories of its parent
/// domains.
#[derive(Default)]
pub struct MapCategoryIndex {
    map: HashMap<String, Vec<String>>,
}

impl MapCategoryIndex {
    pub fn insert(&mut self, domain: &str, category: &str) {
        self.map
            .entry(normalize_host(domain))
            .or_default()
            .push(category.to_string());
    }
}

impl CategoryIndex for MapCategoryIndex {
    fn categories_of(&self, host: &str) -> Vec<String> {
        let host = normalize_host(host);
        let mut out = Vec::new();
        let mut rest = host.as_str();
        loop {
            if let Some(c) = self.map.get(rest) {
                out.extend(c.iter().cloned());
            }
            match rest.split_once('.') {
                Some((_, parent)) => rest = parent,
                None => break,
            }
        }
        out
    }
}

/// Evaluates a request. Each blocklist is checked on its own: an exception
/// only lifts a block from its own blocklist, so an exception in "Social"
/// never weakens the always-on adult list.
pub fn evaluate(policy: &Policy, req: Request<'_>, cats: &dyn CategoryIndex) -> Decision {
    let host = match req {
        Request::Domain(h) => Some(normalize_host(h)),
        Request::Url(u) => Some(split_url(u).0),
        Request::App(_) => None,
    };
    let host_cats = host
        .as_deref()
        .map(|h| cats.categories_of(h))
        .unwrap_or_default();

    let mut needs_url = false;
    for list in &policy.blocklists {
        match evaluate_list(list, req, host.as_deref(), &host_cats) {
            ListResult::Block(target) => {
                return Decision::Block(BlockReason {
                    blocklist_id: list.id,
                    blocklist_name: list.name.clone(),
                    target,
                })
            }
            ListResult::NeedsUrl => needs_url = true,
            ListResult::Allow => {}
        }
    }
    if needs_url {
        Decision::NeedsUrl
    } else {
        Decision::Allow
    }
}

enum ListResult {
    Allow,
    Block(Target),
    NeedsUrl,
}

fn evaluate_list(
    list: &Blocklist,
    req: Request<'_>,
    host: Option<&str>,
    host_cats: &[String],
) -> ListResult {
    let matches = |t: &Target| target_matches(t, req, host, host_cats);
    let Some(block) = list
        .rules
        .iter()
        .find(|r| !r.exception && matches(&r.target))
    else {
        return ListResult::Allow;
    };
    if list.rules.iter().any(|r| r.exception && matches(&r.target)) {
        return ListResult::Allow;
    }
    // At DNS level a URL exception can't be checked, so leave it to the
    // browser extension instead of blocking the whole domain.
    if let (Request::Domain(_), Some(h)) = (req, host) {
        let has_url_exception = list.rules.iter().any(|r| {
            r.exception
                && matches!(&r.target, Target::UrlPattern(p) if domain_matches(&split_url(p).0, h))
        });
        if has_url_exception {
            return ListResult::NeedsUrl;
        }
    }
    ListResult::Block(block.target.clone())
}

fn target_matches(t: &Target, req: Request<'_>, host: Option<&str>, host_cats: &[String]) -> bool {
    match (t, req) {
        (Target::Domain(d), Request::Domain(_) | Request::Url(_)) => {
            host.is_some_and(|h| domain_matches(d, h))
        }
        (Target::UrlPattern(p), Request::Url(u)) => url_pattern_matches(p, u),
        (Target::App(rule), Request::App(app)) => app_matches(rule, app),
        (Target::Category(c), Request::Domain(_) | Request::Url(_)) => {
            host_cats.iter().any(|hc| hc.eq_ignore_ascii_case(c))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{BlocklistKind, Rule};

    fn list(id: i64, name: &str, rules: Vec<Rule>) -> Blocklist {
        Blocklist {
            id,
            name: name.into(),
            kind: BlocklistKind::Session,
            rules,
        }
    }

    fn dom(d: &str) -> Target {
        Target::Domain(d.into())
    }

    fn url(p: &str) -> Target {
        Target::UrlPattern(p.into())
    }

    fn is_block(d: &Decision) -> bool {
        matches!(d, Decision::Block(_))
    }

    #[test]
    fn empty_policy_allows() {
        let p = Policy::default();
        assert_eq!(
            evaluate(&p, Request::Domain("a.com"), &NoCategories),
            Decision::Allow
        );
    }

    #[test]
    fn blocks_domain_and_subdomains_with_reason() {
        let p = Policy::build(
            vec![],
            Some(list(3, "Social", vec![Rule::block(dom("reddit.com"))])),
        );
        let d = evaluate(&p, Request::Domain("old.reddit.com"), &NoCategories);
        assert_eq!(
            d,
            Decision::Block(BlockReason {
                blocklist_id: 3,
                blocklist_name: "Social".into(),
                target: dom("reddit.com"),
            })
        );
        assert!(is_block(&evaluate(
            &p,
            Request::Url("https://reddit.com/r/x"),
            &NoCategories
        )));
        assert_eq!(
            evaluate(&p, Request::Domain("example.com"), &NoCategories),
            Decision::Allow
        );
    }

    #[test]
    fn url_patterns_only_apply_to_urls() {
        let p = Policy::build(
            vec![],
            Some(list(1, "S", vec![Rule::block(url("youtube.com/shorts/*"))])),
        );
        assert!(is_block(&evaluate(
            &p,
            Request::Url("https://youtube.com/shorts/a"),
            &NoCategories
        )));
        assert_eq!(
            evaluate(
                &p,
                Request::Url("https://youtube.com/watch?v=1"),
                &NoCategories
            ),
            Decision::Allow
        );
        // DNS can't see paths, so the domain itself stays reachable.
        assert_eq!(
            evaluate(&p, Request::Domain("youtube.com"), &NoCategories),
            Decision::Allow
        );
    }

    #[test]
    fn domain_exception_inside_list() {
        let p = Policy::build(
            vec![],
            Some(list(
                1,
                "S",
                vec![
                    Rule::block(dom("reddit.com")),
                    Rule::exception(dom("old.reddit.com")),
                ],
            )),
        );
        assert_eq!(
            evaluate(&p, Request::Domain("old.reddit.com"), &NoCategories),
            Decision::Allow
        );
        assert!(is_block(&evaluate(
            &p,
            Request::Domain("www.reddit.com"),
            &NoCategories
        )));
    }

    #[test]
    fn url_exception_defers_dns_to_browser() {
        let p = Policy::build(
            vec![],
            Some(list(
                1,
                "S",
                vec![
                    Rule::block(dom("youtube.com")),
                    Rule::exception(url("youtube.com/watch?v=lecture*")),
                ],
            )),
        );
        assert_eq!(
            evaluate(&p, Request::Domain("www.youtube.com"), &NoCategories),
            Decision::NeedsUrl
        );
        assert_eq!(
            evaluate(
                &p,
                Request::Url("https://www.youtube.com/watch?v=lecture1"),
                &NoCategories
            ),
            Decision::Allow
        );
        assert!(is_block(&evaluate(
            &p,
            Request::Url("https://www.youtube.com/watch?v=cats"),
            &NoCategories
        )));
    }

    #[test]
    fn exception_in_one_list_does_not_weaken_another() {
        let mut always = list(1, "Adult", vec![Rule::block(dom("bad.example"))]);
        always.kind = BlocklistKind::AlwaysOn;
        let session = list(2, "Work", vec![Rule::exception(dom("bad.example"))]);
        let p = Policy::build(vec![always], Some(session));
        let d = evaluate(&p, Request::Domain("bad.example"), &NoCategories);
        assert!(matches!(d, Decision::Block(r) if r.blocklist_id == 1));
    }

    #[test]
    fn block_in_another_list_beats_needs_url() {
        let a = list(
            1,
            "A",
            vec![
                Rule::block(dom("youtube.com")),
                Rule::exception(url("youtube.com/watch*")),
            ],
        );
        let b = list(2, "B", vec![Rule::block(dom("youtube.com"))]);
        let p = Policy::build(vec![a], Some(b));
        assert!(is_block(&evaluate(
            &p,
            Request::Domain("youtube.com"),
            &NoCategories
        )));
    }

    #[test]
    fn categories_block_subdomains() {
        let mut idx = MapCategoryIndex::default();
        idx.insert("casino.example", "gambling");
        let p = Policy::build(
            vec![],
            Some(list(
                1,
                "S",
                vec![Rule::block(Target::Category("gambling".into()))],
            )),
        );
        assert!(is_block(&evaluate(
            &p,
            Request::Domain("www.casino.example"),
            &idx
        )));
        assert!(is_block(&evaluate(
            &p,
            Request::Url("https://casino.example/x"),
            &idx
        )));
        assert_eq!(
            evaluate(&p, Request::Domain("news.example"), &idx),
            Decision::Allow
        );
    }

    #[test]
    fn apps_blocked_by_identity() {
        let rule = AppIdentity {
            sha256: Some("aa".into()),
            ..Default::default()
        };
        let p = Policy::build(
            vec![],
            Some(list(1, "S", vec![Rule::block(Target::App(rule))])),
        );
        let running = AppIdentity {
            exe_path: Some("/tmp/renamed".into()),
            sha256: Some("aa".into()),
            ..Default::default()
        };
        assert!(is_block(&evaluate(
            &p,
            Request::App(&running),
            &NoCategories
        )));
        let other = AppIdentity {
            sha256: Some("bb".into()),
            ..Default::default()
        };
        assert_eq!(
            evaluate(&p, Request::App(&other), &NoCategories),
            Decision::Allow
        );
        // Domain rules never match apps, and app rules never match domains.
        assert_eq!(
            evaluate(&p, Request::Domain("aa"), &NoCategories),
            Decision::Allow
        );
    }
}
