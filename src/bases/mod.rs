//! Terminal-native Obsidian Bases documents, queries, and interactions.

pub(crate) mod authoring;

pub use clin_core::bases::edits;
pub(crate) mod embedding;
pub use clin_core::bases::eval;
pub(crate) use clin_core::bases::export;
pub use clin_core::bases::expr;
pub use clin_core::bases::format;
mod groups;
mod input;
use clin_core::bases::layout_options;
mod media;
pub(crate) mod palette;
pub use clin_core::bases::query;

mod render;
mod search;
pub mod state;
pub use clin_core::bases::value;
pub mod worker;
mod write;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod workflow_tests;
