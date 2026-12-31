//! Small Windows services used by the other crates.

#![allow(unsafe_code)] // it exists to call Windows directly

pub mod account;
pub mod approval;
pub mod browser;
pub mod clock;
pub mod console;
pub mod download;
pub mod error;
pub mod event_export;
pub mod event_lines;
pub mod event_log;
pub mod event_settings;
pub mod event_watch;
pub mod helper;
pub mod instance;
pub mod log_access;
pub mod log_folder;
pub mod origin;
pub mod package;
pub mod pipe;
pub mod print;
pub mod privilege;
pub mod process;
pub mod registry;
pub mod registry_security;
pub mod replacement;
pub mod safety;
pub mod seal;
pub mod shell;
pub mod signature;
pub mod update;
