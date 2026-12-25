//! The name and icon that Windows shows for this program, for example in the properties of its file.

const ICON: &str = "../../assets/rustyservices.ico";

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={ICON}");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(ICON);
    resource.set("ProductName", "RustyServices");
    resource.set("FileDescription", "RustyServices: opens the consoles");
    resource.set("LegalCopyright", "GPL-3.0-or-later");
    resource.compile()
}
