#![forbid(unsafe_code)]
//! Platform-independent logic: presets, backup journal, apply/revert engine.

pub mod engine;
pub mod journal;
pub mod preset;
pub mod store;

#[cfg(test)]
mod fake_store;
#[cfg(test)]
mod tests;
