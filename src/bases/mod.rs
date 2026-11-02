//! Terminal-native Obsidian Bases documents, queries, and interactions.

pub(crate) mod authoring;
mod dates;
pub mod edits;
pub(crate) mod embedding;
pub mod eval;
pub(crate) mod export;
pub mod expr;
pub mod format;
mod groups;
mod input;
mod layout_options;
mod media;
pub(crate) mod palette;
pub mod query;
mod regexp;
mod render;
mod search;
pub mod state;
pub mod value;
pub mod worker;
mod write;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod workflow_tests;
