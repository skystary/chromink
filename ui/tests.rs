use super::*;

#[test]
fn startup_argument_accepts_existing_paths_only() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("图片 1.png");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(startup_path_from(std::iter::empty()), None);
    for (argument, expected) in [
        (file.clone(), Some(file)),
        (dir.path().to_owned(), Some(dir.path().to_owned())),
        (dir.path().join("missing.png"), None),
        (PathBuf::from("--trace"), None),
        (PathBuf::new(), None),
    ] {
        assert_eq!(
            startup_path_from(std::iter::once(argument.into_os_string())),
            expected
        );
    }
}

#[test]
fn macos_document_extensions_match_the_shared_registration_list() {
    let extensions = include_str!("macos/Info.plist")
        .split_once("<key>CFBundleTypeExtensions</key>")
        .unwrap()
        .1
        .split_once("</array>")
        .unwrap()
        .0;
    let mut declared: Vec<_> = extensions
        .split("<string>")
        .skip(1)
        .map(|s| s.split_once("</string>").unwrap().0)
        .collect();
    let mut supported = associations::FORMATS.to_vec();
    declared.sort_unstable();
    supported.sort_unstable();
    assert_eq!(declared, supported);
}
