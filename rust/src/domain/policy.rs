//! The merged set of blocklists that apply right now.

use super::rule::Blocklist;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub blocklists: Vec<Blocklist>,
}

impl Policy {
    /// Always-on blocklists apply at all times; the session's blocklist is
    /// added while a session runs. A blocklist is never added twice.
    pub fn build(always_on: Vec<Blocklist>, session: Option<Blocklist>) -> Self {
        let mut blocklists = always_on;
        if let Some(s) = session {
            if !blocklists.iter().any(|b| b.id == s.id) {
                blocklists.push(s);
            }
        }
        Self { blocklists }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rule::BlocklistKind;

    fn list(id: i64, kind: BlocklistKind) -> Blocklist {
        Blocklist {
            id,
            name: format!("list{id}"),
            kind,
            rules: vec![],
        }
    }

    #[test]
    fn merges_always_on_and_session() {
        let p = Policy::build(
            vec![list(1, BlocklistKind::AlwaysOn)],
            Some(list(2, BlocklistKind::Session)),
        );
        assert_eq!(p.blocklists.len(), 2);
    }

    #[test]
    fn no_session_keeps_always_on() {
        let p = Policy::build(vec![list(1, BlocklistKind::AlwaysOn)], None);
        assert_eq!(p.blocklists.len(), 1);
    }

    #[test]
    fn does_not_duplicate() {
        let p = Policy::build(
            vec![list(1, BlocklistKind::AlwaysOn)],
            Some(list(1, BlocklistKind::AlwaysOn)),
        );
        assert_eq!(p.blocklists.len(), 1);
    }
}
