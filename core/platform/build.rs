fn main() {
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple") {
        println!("cargo:rerun-if-changed=macos/imageio.m");
        println!("cargo:rerun-if-changed=macos/system.m");
        cc::Build::new()
            .files(["macos/imageio.m", "macos/system.m"])
            .flag("-fobjc-arc")
            .flag("-mmacosx-version-min=11.0")
            .compile("ink_imageio");
        for framework in ["Foundation", "ImageIO", "CoreGraphics"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
