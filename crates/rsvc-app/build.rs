//! The name and icon that Windows shows for this program, for example in Task Manager.

const ICON: &str = "../../assets/rustywinadmin.ico";

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={ICON}");
    let mut resource = winresource::WindowsResource::new();
    // With the id 1, where GPUI looks for the icon of the window.
    resource.set_icon(ICON);
    resource.set("ProductName", "RustyWinAdmin");
    resource.set("FileDescription", "RustyWinAdmin");
    resource.set("LegalCopyright", "GPL-3.0-or-later");
    resource.compile()
}
