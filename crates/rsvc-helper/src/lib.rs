//! The only part that changes something. It runs with administrator rights, so it trusts nobody: every request is
//! compared with what the same rules say about the PC as it is at that moment.
//!
//! The logic is here, without Windows, and is tested on an invented PC.

mod arguments;
mod execute;
mod serve;
#[cfg(test)]
mod tests;

pub use arguments::{Purpose, purpose};
pub use execute::Executor;
pub use serve::{Activity, serve};
