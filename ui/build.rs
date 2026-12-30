use std::env;

fn main() {
    println!("cargo:rerun-if-changed=painting.h");
    let mut build = cc::Build::new();
    match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => {
            assert_eq!(
                env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
                "aarch64",
                "Chromink 只支持 Apple 芯片"
            );
            println!("cargo:rerun-if-changed=macos");
            build
                .files(["macos/Frontend.m", "macos/Painting.m", "macos/Menu.m"])
                .flag("-fobjc-arc")
                .flag("-mmacosx-version-min=11.0");
        }
        "windows" => {
            println!("cargo:rerun-if-changed=windows");
            build.files(["windows/frontend.c", "windows/painting.c"]);
            for lib in [
                "gdiplus", "gdi32", "user32", "comdlg32", "shell32", "ole32", "shlwapi", "advapi32",
            ] {
                println!("cargo:rustc-link-lib={lib}");
            }
        }
        _ => panic!("仅支持 macOS 和 Windows"),
    }
    build.compile("chromink_frontend");
}
