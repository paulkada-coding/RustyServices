//! The name that Windows shows when it asks for administrator permission.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    let mut resource = winresource::WindowsResource::new();
    resource.set("ProductName", "RustyServices");
    resource.set("FileDescription", "RustyServices: changes to services and tasks");
    resource.set("LegalCopyright", "GPL-3.0-or-later");
    resource.compile()
}
