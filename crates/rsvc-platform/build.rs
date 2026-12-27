//! The tests that make an invented registry inside a temporary key of the user run only on GitHub: decision 186.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(on_github)");
    println!("cargo::rerun-if-env-changed=GITHUB_ACTIONS");
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        println!("cargo::rustc-cfg=on_github");
    }
}
