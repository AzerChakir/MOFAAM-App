//! Decides whether a request is blocked by the current policy.

pub mod categories;
pub mod dns;
pub mod doh;
pub mod evaluator;
pub mod iplearn;
pub mod matcher;
pub mod safesearch;

pub use categories::{known_category, parse_list, CategoryLists, KNOWN_CATEGORIES};
pub use dns::{dns_verdict, DnsVerdict, DOH_CANARY};
pub use evaluator::{
    evaluate, BlockReason, CategoryIndex, Decision, MapCategoryIndex, NoCategories, Request,
};
pub use iplearn::IpLearner;
