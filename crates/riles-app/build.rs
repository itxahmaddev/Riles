//! Embeds the Riles icon into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/riles.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/riles.ico");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=could not embed the icon: {error}");
        }
    }
}
