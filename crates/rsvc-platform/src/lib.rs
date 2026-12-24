//! Small Windows services used by the other crates.

#![allow(unsafe_code)] // it exists to call Windows directly

pub mod clock;
pub mod console;
pub mod error;
