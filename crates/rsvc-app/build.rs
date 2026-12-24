//! The name that Windows shows for this program, for example in Task Manager.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    let mut resource = winresource::WindowsResource::new();
    resource.set("ProductName", "RustyServices");
    resource.set("FileDescription", "RustyServices");
    resource.set("LegalCopyright", "GPL-3.0-or-later");
    resource.compile()
}
