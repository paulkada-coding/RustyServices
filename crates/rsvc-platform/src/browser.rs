//! Opens fixed Microsoft help addresses in the user's browser, only when pressed. Every value from an event is
//! percent-encoded and bounded so an event can never choose what is opened.

use crate::error::problem;
use rsvc_core::source::Problem;
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, GetLastError},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

const EVENT_HELP_BASE: &str = "https://go.microsoft.com/fwlink/events.asp?";
const LEARN_SEARCH_BASE: &str = "https://learn.microsoft.com/search/?terms=";

const COMPANY_NAME: &str = "Microsoft Corporation";
const PRODUCT_NAME: &str = "Microsoft Windows Operating System";
const DEFAULT_LCID: u32 = 1033;
/// Maximum encoded length of any single query value.
const MAX_VALUE: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    EventHelp { source: String, id: u32 },
    LearnSearch { source: String, id: u32 },
}

/// Builds the full HTTPS address for `page` using this PC's Windows version and locale.
pub fn url(page: &Page) -> String {
    make_url(page, &windows_version(), user_lcid())
}

/// Pure URL construction, tested apart from opening the browser.
pub fn make_url(page: &Page, windows_version: &str, lcid: u32) -> String {
    match page {
        Page::EventHelp { source, id } => {
            let co = encode(COMPANY_NAME);
            let prod = encode(PRODUCT_NAME);
            let ver = encode(windows_version);
            let src = encode(source);
            format!(
                "{EVENT_HELP_BASE}CoName={co}&ProdName={prod}&ProdVer={ver}\
                 &EvtID={id}&EvtSrc={src}&LCID={lcid}"
            )
        }
        Page::LearnSearch { source, id } => {
            let src = encode(source);
            let id_text = id.to_string();
            if src.is_empty() {
                format!("{LEARN_SEARCH_BASE}{id_text}")
            } else {
                format!("{LEARN_SEARCH_BASE}{src}%20{id_text}")
            }
        }
    }
}

/// Opens `page` in the user's default browser. May wait for the shell, so never call from the UI thread.
pub fn open(page: Page) -> Result<(), Problem> {
    let address = url(&page);
    let file = HSTRING::from(address);
    // SAFETY: `file` lives until the end of the call, and COM is released only if it was obtained.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        let error = GetLastError();
        if com.is_ok() {
            CoUninitialize();
        }
        // Up to 32 it is an error; above, it has no meaning.
        if result.0 as usize > 32 || error == ERROR_CANCELLED { Ok(()) } else { Err(problem(error.0)) }
    }
}

/// Percent-encodes everything except ASCII letters, digits and `-._~`, keeping at most 256 characters.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len().min(MAX_VALUE));
    let mut utf8 = [0u8; 4];
    for ch in value.chars() {
        let bytes = ch.encode_utf8(&mut utf8).as_bytes();
        let needed: usize = bytes.iter().map(|&b| if is_unreserved(b) { 1 } else { 3 }).sum();
        if out.len() + needed > MAX_VALUE {
            break;
        }
        for &b in bytes {
            if is_unreserved(b) {
                out.push(b as char);
            } else {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

fn windows_version() -> String {
    let Ok(key) = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
        return "10.0".into();
    };
    let build = key.get_string("CurrentBuildNumber").ok().unwrap_or_default();
    if let (Ok(major), Ok(minor)) =
        (key.get_u32("CurrentMajorVersionNumber"), key.get_u32("CurrentMinorVersionNumber"))
    {
        if build.is_empty() {
            return format!("{major}.{minor}");
        }
        return match key.get_u32("UBR") {
            Ok(ubr) => format!("{major}.{minor}.{build}.{ubr}"),
            Err(_) => format!("{major}.{minor}.{build}"),
        };
    }
    key.get_string("CurrentVersion").unwrap_or_else(|_| "10.0".into())
}

fn user_lcid() -> u32 {
    CURRENT_USER
        .open(r"Control Panel\International")
        .and_then(|key| key.get_string("Locale"))
        .ok()
        .and_then(|hex| u32::from_str_radix(hex.trim(), 16).ok())
        .unwrap_or(DEFAULT_LCID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_help_and_learn_addresses_have_fixed_beginnings_and_fields() {
        let help = make_url(
            &Page::EventHelp { source: "Service Control Manager".into(), id: 7034 },
            "10.0.26100.2605",
            1033,
        );
        assert_eq!(
            help,
            "https://go.microsoft.com/fwlink/events.asp?\
             CoName=Microsoft%20Corporation\
             &ProdName=Microsoft%20Windows%20Operating%20System\
             &ProdVer=10.0.26100.2605\
             &EvtID=7034\
             &EvtSrc=Service%20Control%20Manager\
             &LCID=1033"
        );

        let learn =
            make_url(&Page::LearnSearch { source: "Service Control Manager".into(), id: 7034 }, "", 0);
        assert_eq!(learn, "https://learn.microsoft.com/search/?terms=Service%20Control%20Manager%207034");
    }

    #[test]
    fn hostile_sources_are_percent_encoded_and_bounded() {
        let hostile = "&x=1 ../ \"quote\" space\r\nline#frag?q=2";
        let help = make_url(&Page::EventHelp { source: hostile.into(), id: 1 }, "10.0", 1033);
        assert!(help.starts_with(EVENT_HELP_BASE));
        let src_part = help.split("EvtSrc=").nth(1).unwrap().split("&LCID=").next().unwrap();
        assert_eq!(src_part, "%26x%3D1%20..%2F%20%22quote%22%20space%0D%0Aline%23frag%3Fq%3D2");
        assert!(!src_part.contains('&'));
        assert!(!src_part.contains('='));
        assert!(!src_part.contains('/'));
        assert!(!src_part.contains('"'));
        assert!(!src_part.contains(' '));
        assert!(!src_part.contains('\r'));
        assert!(!src_part.contains('\n'));

        let learn = make_url(&Page::LearnSearch { source: hostile.into(), id: 99 }, "10.0", 1033);
        assert!(learn.starts_with(LEARN_SEARCH_BASE));
        assert!(learn.ends_with("%2099"));
        assert!(!learn.contains('&') && !learn.contains('"') && !learn.contains('\n'));

        // Unreserved characters stay as they are.
        assert_eq!(encode("AZaz09-._~"), "AZaz09-._~");

        // Encoded value is capped at 256 characters and never splits a %XX sequence.
        let long = "&".repeat(200);
        let encoded = encode(&long);
        assert!(encoded.len() <= MAX_VALUE);
        assert_eq!(encoded.len() % 3, 0);
    }
}
