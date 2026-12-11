//! What the DNS filter does with one looked-up name (R1, R15).

use super::evaluator::{evaluate, CategoryIndex, Decision, Request};
use super::matcher::domain_matches;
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
}

/// The canary is answered at all times, even without a session, so Firefox
/// never switches to DoH behind the filter's back. A domain that needs a
/// full-URL check (R5) is forwarded: the browser extension decides.
pub fn dns_verdict(policy: &Policy, name: &str, cats: &dyn CategoryIndex) -> DnsVerdict {
    if domain_matches(DOH_CANARY, name) {
        return DnsVerdict::Canary;
    }
    match evaluate(policy, Request::Domain(name), cats) {
        Decision::Block(_) => DnsVerdict::Block,
        Decision::Allow | Decision::NeedsUrl => DnsVerdict::Forward,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Blocklist, BlocklistKind, Rule, Target};
    use crate::engine::NoCategories;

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
