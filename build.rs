//! Gives the Windows programs their icon and name, which Explorer, the Start menu, the taskbar and
//! the Task Manager read from the file itself.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/windows/perdeon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("packaging/windows/perdeon.ico")
        .set("ProductName", "Perdeon")
        .set("FileDescription", "Perdeon");
    // A check from another system may lack the resource compiler. `check-pe.py` stops a package
    // whose programs have no icon.
    if let Err(err) = resource.compile() {
        println!("cargo:warning=the Windows programs get no icon: {err}");
    }
}
