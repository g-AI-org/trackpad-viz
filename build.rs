fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        #[cfg(target_os = "macos")]
        {
            println!("cargo:rerun-if-changed=src/macos_host.m");
            cc::Build::new()
                .file("src/macos_host.m")
                .flag("-fobjc-arc")
                .flag("-Wno-deprecated-declarations")
                .compile("macos_host");
            println!("cargo:rustc-link-lib=framework=Cocoa");
            println!("cargo:rustc-link-lib=framework=OpenGL");
            println!("cargo:rustc-link-lib=framework=CoreFoundation");
        }
    }
}
