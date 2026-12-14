//! What the DNS filter does with one looked-up name (R1, R15).

use super::doh::is_doh_domain;
use super::evaluator::{evaluate, CategoryIndex, Decision, Request};
use super::matcher::domain_matches;
use super::safesearch::{is_unsafe_search, safe_search_target, wants_safe_search};
use crate::domain::Policy;

/// Firefox checks this domain before it turns on DNS over HTTPS by itself.
/// An NXDOMAIN answer tells Firefox to keep using the system DNS.
pub const DOH_CANARY: &str = "use-application-dns.net";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsVerdict {
    /// Send the query to the real upstream server.
    Forward,
    /// Answer with an unroutable address (0.0.0.0 / ::).
    Block,
    /// Answer NXDOMAIN, so Firefox keeps its DoH off.
    Canary,
    /// Answer with a CNAME to this SafeSearch server (R6).
    SafeSearch(&'static str),
}

/// The canary is answered at all times, even without a session, so Firefox
/// never switches to DoH behind the filter's back. While any blocklist
/// applies, DoH servers are blocked too, so a browser can't look past the
/// filter. A blocked site stays blocked even if it is a search engine;
/// otherwise search engines go to their SafeSearch server while the adult
/// category is on, and those that can't be forced are blocked. A domain that needs a full-URL check (R5) is forwarded:
/// the browser extension decides.
pub fn dns_verdict(policy: &Policy, name: &str, cats: &dyn CategoryIndex) -> DnsVerdict {
    if domain_matches(DOH_CANARY, name) {
        return DnsVerdict::Canary;
    }
    if policy.blocklists.is_empty() {
        return DnsVerdict::Forward;
    }
    if is_doh_domain(name) {
        return DnsVerdict::Block;
    }
    match evaluate(policy, Request::Domain(name), cats) {
        Decision::Block(_) => DnsVerdict::Block,
        Decision::Allow | Decision::NeedsUrl => {
            if !wants_safe_search(policy) {
                return DnsVerdict::Forward;
            }
            if is_unsafe_search(name) {
                return DnsVerdict::Block;
            }
            match safe_search_target(name) {
                Some(target) => DnsVerdict::SafeSearch(target),
                None => DnsVerdict::Forward,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Blocklist, BlocklistKind, Rule, Target};
    use crate::engine::{MapCategoryIndex, NoCategories};

    fn policy(rules: Vec<Rule>) -> Policy {
        Policy::build(
            vec![],
            Some(Blocklist {
                id: 1,
                name: "focus".into(),
                kind: BlocklistKind::Session,
                rules,
            }),
        )
    }

    fn domain(d: &str) -> Rule {
        Rule::block(Target::Domain(d.into()))
    }

    #[test]
    fn blocks_domain_and_subdomains() {
        let p = policy(vec![domain("example.org")]);
        for name in ["example.org", "www.example.org", "A.B.Example.ORG."] {
            assert_eq!(
                dns_verdict(&p, name, &NoCategories),
                DnsVerdict::Block,
                "{name}"
            );
        }
    }

    #[test]
    fn forwards_other_names() {
        let p = policy(vec![domain("example.org")]);
        for name in ["example.com", "notexample.org", "example.org.evil.net"] {
            assert_eq!(
                dns_verdict(&p, name, &NoCategories),
                DnsVerdict::Forward,
                "{name}"
            );
        }
    }

    #[test]
    fn canary_always_answered() {
        let empty = Policy::default();
        assert_eq!(
            dns_verdict(&empty, "use-application-dns.net", &NoCategories),
            DnsVerdict::Canary
        );
        assert_eq!(
            dns_verdict(&empty, "USE-APPLICATION-DNS.NET.", &NoCategories),
            DnsVerdict::Canary
        );
        assert_eq!(
            dns_verdict(&empty, "example.org", &NoCategories),
            DnsVerdict::Forward
        );
    }

    #[test]
    fn doh_blocked_only_while_a_list_applies() {
        let p = policy(vec![domain("example.org")]);
        assert_eq!(
            dns_verdict(&p, "mozilla.cloudflare-dns.com", &NoCategories),
            DnsVerdict::Block
        );
        assert_eq!(
            dns_verdict(&Policy::default(), "dns.google", &NoCategories),
            DnsVerdict::Forward
        );
    }

    #[test]
    fn safe_search_with_adult_category() {
        let mut idx = MapCategoryIndex::default();
        idx.insert("porn.example", "adult");
        let p = policy(vec![Rule::block(Target::Category("adult".into()))]);
        assert_eq!(
            dns_verdict(&p, "www.google.de", &idx),
            DnsVerdict::SafeSearch("forcesafesearch.google.com")
        );
        assert_eq!(
            dns_verdict(&p, "www.youtube.com", &idx),
            DnsVerdict::SafeSearch("restrict.youtube.com")
        );
        assert_eq!(dns_verdict(&p, "www.porn.example", &idx), DnsVerdict::Block);
        assert_eq!(dns_verdict(&p, "yandex.ru", &idx), DnsVerdict::Block);
        assert_eq!(dns_verdict(&p, "search.brave.com", &idx), DnsVerdict::Block);
        // Without the adult category, search engines are left alone.
        let p = policy(vec![domain("example.org")]);
        assert_eq!(dns_verdict(&p, "www.google.de", &idx), DnsVerdict::Forward);
        assert_eq!(dns_verdict(&p, "yandex.ru", &idx), DnsVerdict::Forward);
        // A blocked search engine stays blocked.
        let p = policy(vec![
            Rule::block(Target::Category("adult".into())),
            domain("youtube.com"),
        ]);
        assert_eq!(dns_verdict(&p, "www.youtube.com", &idx), DnsVerdict::Block);
    }

    #[test]
    fn url_exception_forwards() {
        let p = policy(vec![
            domain("youtube.com"),
            Rule::exception(Target::UrlPattern("youtube.com/watch*".into())),
        ]);
        assert_eq!(
            dns_verdict(&p, "youtube.com", &NoCategories),
            DnsVerdict::Forward
        );
    }
}
