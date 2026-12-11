//! Decides whether a request is blocked by the current policy.

pub mod dns;
pub mod evaluator;
pub mod matcher;

pub use dns::{dns_verdict, DnsVerdict, DOH_CANARY};
pub use evaluator::{
    evaluate, BlockReason, CategoryIndex, Decision, MapCategoryIndex, NoCategories, Request,
};
