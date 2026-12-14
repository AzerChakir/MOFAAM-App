//! SafeSearch (R6): while the adult category is blocked, search engines are
//! sent to their "safe" servers through a DNS CNAME. The search engine then
//! filters explicit results itself, and its settings page can't turn the
//! filter off.

use super::categories::ADULT;
use super::matcher::{domain_matches, normalize_host};
use crate::domain::{Policy, Target};

pub const GOOGLE_SAFE: &str = "forcesafesearch.google.com";
pub const BING_SAFE: &str = "strict.bing.com";
pub const YOUTUBE_SAFE: &str = "restrict.youtube.com";
pub const DUCKDUCKGO_SAFE: &str = "safe.duckduckgo.com";

/// Google's search domains: `google.<suffix>` and `www.google.<suffix>`.
const GOOGLE_SUFFIXES: &[&str] = &[
    "com", "ad", "ae", "com.af", "com.ag", "al", "am", "co.ao", "com.ar", "as", "at", "com.au",
    "az", "ba", "com.bd", "be", "bf", "bg", "com.bh", "bi", "bj", "com.bn", "com.bo", "com.br",
    "bs", "bt", "co.bw", "by", "com.bz", "ca", "cat", "cd", "cf", "cg", "ch", "ci", "co.ck", "cl",
    "cm", "cn", "com.co", "co.cr", "com.cu", "cv", "com.cy", "cz", "de", "dj", "dk", "dm",
    "com.do", "dz", "com.ec", "ee", "com.eg", "es", "com.et", "fi", "com.fj", "fm", "fr", "ga",
    "ge", "gg", "com.gh", "com.gi", "gl", "gm", "gr", "com.gt", "gy", "com.hk", "hn", "hr", "ht",
    "hu", "co.id", "ie", "co.il", "im", "co.in", "iq", "is", "it", "je", "com.jm", "jo", "co.jp",
    "co.ke", "com.kh", "ki", "kg", "co.kr", "com.kw", "kz", "la", "com.lb", "li", "lk", "co.ls",
    "lt", "lu", "lv", "com.ly", "co.ma", "md", "me", "mg", "mk", "ml", "com.mm", "mn", "com.mt",
    "mu", "mv", "mw", "com.mx", "com.my", "co.mz", "com.na", "com.ng", "com.ni", "ne", "nl", "no",
    "com.np", "nr", "nu", "co.nz", "com.om", "com.pa", "com.pe", "com.pg", "com.ph", "com.pk",
    "pl", "pn", "com.pr", "ps", "pt", "com.py", "com.qa", "ro", "rs", "ru", "rw", "com.sa",
    "com.sb", "sc", "se", "com.sg", "sh", "si", "sk", "com.sl", "sn", "so", "sm", "sr", "st",
    "com.sv", "td", "tg", "co.th", "com.tj", "tl", "tm", "tn", "to", "com.tr", "tt", "com.tw",
    "co.tz", "com.ua", "co.ug", "co.uk", "com.uy", "co.uz", "com.vc", "co.ve", "co.vi", "com.vn",
    "vu", "ws", "co.za", "co.zm", "co.zw",
];

/// Exact names that are rewritten, and where they go.
const FIXED: &[(&str, &str)] = &[
    ("bing.com", BING_SAFE),
    ("www.bing.com", BING_SAFE),
    ("www.youtube.com", YOUTUBE_SAFE),
    ("m.youtube.com", YOUTUBE_SAFE),
    ("youtubei.googleapis.com", YOUTUBE_SAFE),
    ("youtube.googleapis.com", YOUTUBE_SAFE),
    ("www.youtube-nocookie.com", YOUTUBE_SAFE),
    ("duckduckgo.com", DUCKDUCKGO_SAFE),
    ("www.duckduckgo.com", DUCKDUCKGO_SAFE),
];

/// Search engines whose SafeSearch can't be forced through DNS. While the
/// adult category is on they are blocked, with their subdomains, so an
/// unfiltered image search isn't one click away (decision 2026-12-14).
/// Blocking a whole domain also blocks its other services (Yandex Mail).
pub const UNSAFE_SEARCH: &[&str] = &[
    "yandex.com",
    "yandex.ru",
    "yandex.by",
    "yandex.kz",
    "yandex.ua",
    "yandex.com.tr",
    "ya.ru",
    "search.brave.com",
    "startpage.com",
    "ecosia.org",
    "search.yahoo.com",
    "search.aol.com",
    "qwant.com",
    "yep.com",
    "mojeek.com",
    "presearch.com",
    "ask.com",
    "baidu.com",
    "sogou.com",
    "so.com",
    "seznam.cz",
    "naver.com",
];

/// True for a search engine that must be blocked while SafeSearch is on.
pub fn is_unsafe_search(host: &str) -> bool {
    UNSAFE_SEARCH.iter().any(|d| domain_matches(d, host))
}

/// The safe server a search host must be sent to, if any.
pub fn safe_search_target(host: &str) -> Option<&'static str> {
    let host = normalize_host(host);
    if let Some((_, to)) = FIXED.iter().find(|(from, _)| *from == host) {
        return Some(to);
    }
    let bare = host.strip_prefix("www.").unwrap_or(&host);
    let suffix = bare.strip_prefix("google.")?;
    GOOGLE_SUFFIXES.contains(&suffix).then_some(GOOGLE_SAFE)
}

/// SafeSearch is on while some active blocklist blocks the adult category.
pub fn wants_safe_search(policy: &Policy) -> bool {
    policy.blocklists.iter().any(|l| {
        l.rules.iter().any(|r| {
            !r.exception
                && matches!(&r.target, Target::Category(c) if c.eq_ignore_ascii_case(ADULT))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Blocklist, BlocklistKind, Rule};

    #[test]
    fn rewrites_search_engines() {
        assert_eq!(safe_search_target("www.google.com"), Some(GOOGLE_SAFE));
        assert_eq!(safe_search_target("google.fr."), Some(GOOGLE_SAFE));
        assert_eq!(safe_search_target("WWW.GOOGLE.CO.UK"), Some(GOOGLE_SAFE));
        assert_eq!(safe_search_target("www.bing.com"), Some(BING_SAFE));
        assert_eq!(safe_search_target("m.youtube.com"), Some(YOUTUBE_SAFE));
        assert_eq!(safe_search_target("duckduckgo.com"), Some(DUCKDUCKGO_SAFE));
    }

    #[test]
    fn leaves_other_names_alone() {
        for h in [
            "mail.google.com",
            "google.com.evil.net",
            "google.evil",
            "forcesafesearch.google.com",
            "restrict.youtube.com",
            "notgoogle.com",
            "i.ytimg.com",
        ] {
            assert_eq!(safe_search_target(h), None, "{h}");
        }
    }

    #[test]
    fn unsafe_search_engines() {
        for h in [
            "yandex.ru",
            "images.yandex.com",
            "search.brave.com",
            "www.startpage.com",
            "images.search.yahoo.com",
        ] {
            assert!(is_unsafe_search(h), "{h}");
        }
        for h in [
            "brave.com",
            "yahoo.com",
            "mail.yahoo.com",
            "www.google.com",
            "notyandex.ru",
        ] {
            assert!(!is_unsafe_search(h), "{h}");
        }
    }

    #[test]
    fn only_with_adult_category() {
        let list = |rules| Blocklist {
            id: 1,
            name: "x".into(),
            kind: BlocklistKind::Session,
            rules,
        };
        let adult = Rule::block(Target::Category("Adult".into()));
        let social = Rule::block(Target::Category("social".into()));
        let exc = Rule::exception(Target::Category("adult".into()));
        assert!(wants_safe_search(&Policy::build(
            vec![],
            Some(list(vec![adult]))
        )));
        assert!(!wants_safe_search(&Policy::build(
            vec![],
            Some(list(vec![social]))
        )));
        assert!(!wants_safe_search(&Policy::build(
            vec![],
            Some(list(vec![exc]))
        )));
        assert!(!wants_safe_search(&Policy::default()));
    }
}
