//! Category blocklists (R4): parse the maintained lists and look hosts up.
//!
//! The lists are big (the adult list has about 77,000 domains), so each
//! domain is stored once with a bit per category instead of a list of names.

use std::collections::HashMap;

use super::evaluator::CategoryIndex;
use super::matcher::{normalize_host, valid_domain};

/// Categories that ship in v1. A rule naming any other category is refused.
pub const KNOWN_CATEGORIES: &[&str] = &["adult", "gambling", "social"];

/// The category whose rule also turns on SafeSearch (R6).
pub const ADULT: &str = "adult";

/// Returns the known category with this name, lowercased.
pub fn known_category(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase();
    KNOWN_CATEGORIES.iter().copied().find(|c| *c == n)
}

/// Reads a list in hosts format (`0.0.0.0 example.com`) or with one domain
/// per line. Comments (`#`), blank lines, local names such as `localhost`
/// and anything that isn't a valid domain are skipped.
pub fn parse_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        let name = if first.parse::<std::net::IpAddr>().is_ok() {
            match words.next() {
                Some(n) => n,
                None => continue,
            }
        } else {
            first
        };
        if name.parse::<std::net::IpAddr>().is_ok() {
            continue;
        }
        let Some(d) = valid_domain(name) else {
            continue;
        };
        // A list entry must have a dot: `localhost`, `local` or a bare
        // word would block far too much.
        if !d.contains('.') || d.ends_with(".localdomain") || d.ends_with(".local") {
            continue;
        }
        out.push(d);
    }
    out
}

/// All loaded category lists. A host inherits the categories of its
/// parent domains, so `www.casino.example` is in `casino.example`'s
/// category.
#[derive(Default)]
pub struct CategoryLists {
    names: Vec<String>,
    map: HashMap<Box<str>, u32>,
}

impl CategoryLists {
    /// Adds the domains of one category. At most 32 categories.
    pub fn add(&mut self, category: &str, domains: impl IntoIterator<Item = String>) {
        let category = category.to_ascii_lowercase();
        let bit = match self.names.iter().position(|n| *n == category) {
            Some(i) => i,
            None => {
                if self.names.len() >= 32 {
                    return;
                }
                self.names.push(category);
                self.names.len() - 1
            }
        };
        for d in domains {
            *self.map.entry(d.into_boxed_str()).or_insert(0) |= 1 << bit;
        }
    }

    /// Number of domains per category, for the log.
    pub fn counts(&self) -> Vec<(String, usize)> {
        self.names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let c = self.map.values().filter(|m| *m & (1 << i) != 0).count();
                (n.clone(), c)
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl CategoryIndex for CategoryLists {
    fn categories_of(&self, host: &str) -> Vec<String> {
        let host = normalize_host(host);
        let mut mask = 0u32;
        let mut rest = host.as_str();
        loop {
            if let Some(m) = self.map.get(rest) {
                mask |= m;
            }
            match rest.split_once('.') {
                Some((_, parent)) => rest = parent,
                None => break,
            }
        }
        self.names
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, n)| n.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_plain_lists() {
        let text = "# Title: test\n\
                    127.0.0.1 localhost\n\
                    0.0.0.0 0.0.0.0\n\
                    0.0.0.0 Casino.Example # comment\n\
                    ::1 ip6-localhost\n\
                    bet.example\n\
                    \n\
                    0.0.0.0 bad domain!\n\
                    0.0.0.0 host.localdomain\n";
        assert_eq!(parse_list(text), vec!["casino.example", "bet.example"]);
    }

    #[test]
    fn lookups_include_parents_and_several_categories() {
        let mut c = CategoryLists::default();
        c.add("gambling", vec!["casino.example".into()]);
        c.add("adult", vec!["casino.example".into(), "x.example".into()]);
        let mut got = c.categories_of("WWW.casino.example.");
        got.sort();
        assert_eq!(got, vec!["adult", "gambling"]);
        assert_eq!(c.categories_of("x.example"), vec!["adult"]);
        assert!(c.categories_of("example").is_empty());
        assert!(c.categories_of("notcasino.example").is_empty());
        assert_eq!(
            c.counts(),
            vec![("gambling".into(), 1), ("adult".into(), 2)]
        );
    }

    #[test]
    fn known_categories() {
        assert_eq!(known_category(" Adult "), Some("adult"));
        assert_eq!(known_category("gaming"), None);
    }
}
