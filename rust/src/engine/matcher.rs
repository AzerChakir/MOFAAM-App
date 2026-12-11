//! Matching of domains, URL patterns and app identities.

use crate::domain::AppIdentity;

/// Lowercases a host and removes a trailing dot.
pub fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Checks and normalizes a domain typed by the user, e.g. `Reddit.com.`
/// becomes `reddit.com`. Returns `None` for anything that isn't a hostname.
pub fn valid_domain(input: &str) -> Option<String> {
    let d = normalize_host(input);
    let ok = !d.is_empty()
        && d.len() <= 253
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
    ok.then_some(d)
}

/// `reddit.com` matches `reddit.com` and `old.reddit.com`, but not
/// `notreddit.com` (R1).
pub fn domain_matches(rule_domain: &str, host: &str) -> bool {
    let rule = normalize_host(rule_domain);
    let host = normalize_host(host);
    if rule.is_empty() {
        return false;
    }
    host == rule || host.ends_with(&format!(".{rule}"))
}

/// Splits a URL into (host, path-and-query). The scheme, user info and port
/// are removed. The path always starts with `/`.
pub fn split_url(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(stripped) = hostport.strip_prefix('[') {
        stripped.split(']').next().unwrap_or(stripped)
    } else {
        hostport.split(':').next().unwrap_or(hostport)
    };
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    (normalize_host(host), path)
}

/// `youtube.com/shorts/*` matches `https://www.youtube.com/shorts/abc` (R2).
/// The host part matches like a domain rule; the path part is a glob where
/// `*` matches any characters. A pattern without a path matches the whole site.
pub fn url_pattern_matches(pattern: &str, url: &str) -> bool {
    let pattern = pattern.split_once("://").map_or(pattern, |(_, r)| r);
    let (p_host, p_path) = match pattern.find('/') {
        Some(i) => (&pattern[..i], &pattern[i..]),
        None => (pattern, "/*"),
    };
    let (host, path) = split_url(url);
    domain_matches(p_host, &host) && glob(p_path, &path)
}

/// Glob match where `*` matches any run of characters (including none).
pub fn glob(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some((pi, ti));
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

/// Apps are matched by hash first, so a renamed or copied binary still
/// matches (R3). A path is only used when the rule has no hash.
pub fn app_matches(rule: &AppIdentity, app: &AppIdentity) -> bool {
    fn eq(a: &Option<String>, b: &Option<String>) -> bool {
        matches!((a, b), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
    }
    if eq(&rule.sha256, &app.sha256)
        || eq(&rule.flatpak_id, &app.flatpak_id)
        || eq(&rule.snap_name, &app.snap_name)
    {
        return true;
    }
    rule.sha256.is_none() && matches!((&rule.exe_path, &app.exe_path), (Some(a), Some(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_domains() {
        assert_eq!(
            valid_domain(" Example.ORG. ").as_deref(),
            Some("example.org")
        );
        assert_eq!(valid_domain("a-b.c_d.io").as_deref(), Some("a-b.c_d.io"));
        for bad in [
            "",
            ".",
            "a..b",
            "-a.com",
            "a b.com",
            "http://x.com",
            "x.com/path",
        ] {
            assert_eq!(valid_domain(bad), None, "{bad}");
        }
    }

    #[test]
    fn domain_includes_subdomains() {
        assert!(domain_matches("reddit.com", "reddit.com"));
        assert!(domain_matches("reddit.com", "old.reddit.com"));
        assert!(domain_matches("reddit.com", "a.b.reddit.com"));
        assert!(domain_matches("Reddit.COM", "OLD.reddit.com."));
        assert!(!domain_matches("reddit.com", "notreddit.com"));
        assert!(!domain_matches("reddit.com", "reddit.com.evil.org"));
        assert!(!domain_matches("old.reddit.com", "reddit.com"));
        assert!(!domain_matches("", "reddit.com"));
    }

    #[test]
    fn splits_urls() {
        assert_eq!(
            split_url("https://user@WWW.YouTube.com:443/shorts/x?a=1"),
            ("www.youtube.com".into(), "/shorts/x?a=1".into())
        );
        assert_eq!(split_url("youtube.com"), ("youtube.com".into(), "/".into()));
        assert_eq!(
            split_url("http://example.com?q=1"),
            ("example.com".into(), "/?q=1".into())
        );
        assert_eq!(split_url("http://[::1]:80/a"), ("::1".into(), "/a".into()));
    }

    #[test]
    fn url_patterns() {
        assert!(url_pattern_matches(
            "youtube.com/shorts/*",
            "https://www.youtube.com/shorts/abc"
        ));
        assert!(!url_pattern_matches(
            "youtube.com/shorts/*",
            "https://www.youtube.com/watch?v=1"
        ));
        assert!(url_pattern_matches(
            "youtube.com",
            "https://m.youtube.com/anything"
        ));
        assert!(url_pattern_matches(
            "https://youtube.com/watch?v=lecture*",
            "https://www.youtube.com/watch?v=lecture&t=10"
        ));
        assert!(!url_pattern_matches(
            "youtube.com/shorts/*",
            "https://notyoutube.com/shorts/abc"
        ));
    }

    #[test]
    fn glob_cases() {
        assert!(glob("*", ""));
        assert!(glob("/a/*", "/a/"));
        assert!(glob("/a/*/c", "/a/b/x/c"));
        assert!(!glob("/a/*/c", "/a/b/x/d"));
        assert!(glob("/a", "/a"));
        assert!(!glob("/a", "/ab"));
    }

    #[test]
    fn apps_match_by_hash_not_name() {
        let rule = AppIdentity {
            exe_path: Some("/usr/bin/steam".into()),
            sha256: Some("ABC".into()),
            ..Default::default()
        };
        let renamed = AppIdentity {
            exe_path: Some("/home/u/notsteam".into()),
            sha256: Some("abc".into()),
            ..Default::default()
        };
        assert!(app_matches(&rule, &renamed));
        // Same path, different binary: the hash decides.
        let replaced = AppIdentity {
            exe_path: Some("/usr/bin/steam".into()),
            sha256: Some("def".into()),
            ..Default::default()
        };
        assert!(!app_matches(&rule, &replaced));
    }

    #[test]
    fn apps_match_by_path_without_hash_and_by_flatpak_id() {
        let by_path = AppIdentity {
            exe_path: Some("/usr/bin/x".into()),
            ..Default::default()
        };
        let app = AppIdentity {
            exe_path: Some("/usr/bin/x".into()),
            sha256: Some("1".into()),
            ..Default::default()
        };
        assert!(app_matches(&by_path, &app));
        let flat = AppIdentity {
            flatpak_id: Some("com.discordapp.Discord".into()),
            ..Default::default()
        };
        let running = AppIdentity {
            flatpak_id: Some("com.discordapp.Discord".into()),
            exe_path: Some("/app/bin/discord".into()),
            ..Default::default()
        };
        assert!(app_matches(&flat, &running));
    }
}
