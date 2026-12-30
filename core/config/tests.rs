use super::*;

#[test]
fn configuration_directory_follows_app_bundle() {
    assert_eq!(
        directory_for_executable(Path::new(
            "/Applications/Chromink.app/Contents/MacOS/Chromink"
        )),
        Path::new("/Applications")
    );
    assert_eq!(
        directory_for_executable(Path::new("/tmp/Chromink")),
        Path::new("/tmp")
    );
}

#[test]
fn only_missing_files_fall_back_to_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.ini");
    assert!(load(&path).is_ok());
    assert!(load(dir.path()).is_err());
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_CONFIG_BYTES + 1)
        .unwrap();
    assert!(load(&path).is_err());
}

#[test]
fn saves_and_loads_ini_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chromink.ini");
    let mut config = Config::default();
    config.export.quality = 87;
    config.selected = Some(Selection {
        path: directory.path().join("图片 1.png"),
        item: None,
    });
    save(&path, &config).unwrap();
    let loaded = load(&path).unwrap();
    assert_eq!(loaded.export.quality, 87);
    assert_eq!(
        loaded.selected.as_ref().unwrap().path,
        directory.path().join("图片 1.png")
    );
}

#[test]
fn ini_round_trips_configuration() {
    let mut config = Config::default();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("快速 分类");
    let path = dir.path().join("a=b;c.png");
    config.export.format = "png".into();
    config.quick_folders = vec![Some(folder.clone())];
    config.selected = Some(Selection {
        path: path.clone(),
        item: Some((2, 3)),
    });
    let mut options = TraceOptions {
        colors: 12,
        ..Default::default()
    };
    options.vecline_trace.vc_gradients = true;
    options.vecline_trace.vc_gradient_stops = 24;
    config.files.push(File {
        path: path.clone(),
        options,
        items: vec![Some((0, u32::MAX)), None],
    });
    let text = write_ini(&config);
    let parsed = parse_ini(&text).unwrap();
    assert_eq!(parsed.export.format, "png");
    assert_eq!(parsed.selected.as_ref().unwrap().item, Some((2, 3)));
    assert_eq!(parsed.files[0].path, path);
    assert_eq!(parsed.files[0].options.colors, 12);
    assert!(parsed.files[0].options.vecline_trace.vc_gradients);
    assert_eq!(parsed.files[0].options.vecline_trace.vc_gradient_stops, 24);
    assert_eq!(parsed.files[0].items, vec![Some((0, u32::MAX)), None]);
    assert_eq!(parsed.quick_folders[0].as_deref(), Some(folder.as_path()));
}

#[test]
fn oversized_save_preserves_the_previous_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chromink.ini");
    std::fs::write(&path, b"[meta]\nversion=2\n").unwrap();
    let mut config = Config::default();
    config.export.suffix = "x".repeat(MAX_CONFIG_BYTES as usize);
    assert!(save(&path, &config).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"[meta]\nversion=2\n");
}
