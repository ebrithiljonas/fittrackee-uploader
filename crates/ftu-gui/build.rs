//! Gives the Windows executable its icon and version information.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/icon.ico")
        .set("ProductName", "FitTrackee Uploader")
        .set("FileDescription", "FitTrackee Uploader");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=no icon and version information: {error}");
        std::process::exit(1);
    }
}
