//! Decides whether a request is blocked by the current policy.

pub mod evaluator;
pub mod matcher;

pub use evaluator::{
    evaluate, BlockReason, CategoryIndex, Decision, MapCategoryIndex, NoCategories, Request,
};
