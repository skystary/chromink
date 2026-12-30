use super::*;

fn decode_item(path: &Path, item: &Item) -> RgbaImage {
    decode(path, item, &()).unwrap()
}

#[test]
fn formats_match_detected_formats() {
    assert!(Format::from_extension("ppm").is_none());
    let mut seen = std::collections::HashSet::new();
    for format in FORMATS {
        assert!(seen.insert(*format), "duplicate format: {format}");
        assert!(Format::from_extension(format).is_some(), "{format}");
    }
    for format in Format::ALL {
        for extension in format.extensions() {
            assert!(FORMATS.contains(extension), "{extension}");
        }
    }
}

#[test]
fn detects_by_content_not_extension() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mislabelled.jpg");
    image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]))
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();
    assert_eq!(detect(&path), Some(Format::Png));
    let items = items(&path).unwrap();
    assert_eq!(items[0].format(), Format::Png);
    assert_eq!(decode_item(&path, &items[0]).dimensions(), (3, 2));

    let fake = directory.path().join("fake.png");
    std::fs::write(&fake, b"not an image").unwrap();
    assert!(!supports(&fake));
    assert!(super::items(&fake).is_err());
}

const COLORS: [[u8; 4]; 2] = [[255, 0, 0, 255], [0, 0, 255, 255]];

fn png_bytes(color: [u8; 4]) -> Vec<u8> {
    let image = RgbaImage::from_pixel(2, 2, image::Rgba(color));
    encode(&image, "png", 90, None).unwrap().into_bytes()
}

fn check_archive(name: &str, write: impl FnOnce(&Path, &[(&str, &[u8])])) {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join(name);
    let [red, blue] = COLORS.map(png_bytes);
    write(
        &archive,
        &[
            ("a/red.png", &red),
            ("notes.txt", b"text"),
            ("blue.dat", &blue),
            ("__MACOSX/._x.png", &red),
        ],
    );

    assert!(is_archive(&archive));
    let members = archive_members(&archive).unwrap();
    assert_eq!(
        members,
        [archive.join("a").join("red.png"), archive.join("blue.dat")]
    );
    for ((member, color), bytes) in members.iter().zip(COLORS).zip([red, blue]) {
        assert!(is_archive_member(member));
        assert_eq!(host_file(member), archive);
        assert_eq!(file_size(member), bytes.len() as u64);
        assert_eq!(detect(member), Some(Format::Png));
        assert_eq!(info(member).format, Some(Format::Png));
        let rgba = decode_item(member, &items(member).unwrap()[0]);
        assert_eq!(rgba.get_pixel(1, 1), &image::Rgba(color));
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn reads_zip_members_in_place() {
    use std::io::Write;
    check_archive("pack.cbz", |archive, files| {
        let mut writer = zip::ZipWriter::new(std::fs::File::create(archive).unwrap());
        for &(name, data) in files {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    });
}

#[test]
fn reads_rar_members_in_place() {
    check_archive("pack.cbr", |archive, files| {
        let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50).solid(true);
        for &(name, data) in files {
            builder
                .add_bytes(name.as_bytes().to_vec(), data.to_vec(), None, None)
                .unwrap();
        }
        builder.write_to_path(archive, None).unwrap();
    });
}

#[test]
fn reads_7z_members_in_place() {
    check_archive("pack.7z", |archive, files| {
        let mut writer = sevenz_rust2::ArchiveWriter::create(archive).unwrap();
        for &(name, data) in files {
            writer
                .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(data))
                .unwrap();
        }
        writer.finish().unwrap();
    });
}

#[test]
fn pairs_live_photo_movies_by_name_and_content() {
    let directory = tempfile::tempdir().unwrap();
    let photo = directory.path().join("IMG_0001.JPG");
    std::fs::write(&photo, [0xff, 0xd8, 0xff, 0xe0, 0, 0]).unwrap();
    assert_eq!(live_photo_video(&photo), None);
    let movie = directory.path().join("IMG_0001.MOV");
    std::fs::write(&movie, b"not a movie").unwrap();
    assert_eq!(live_photo_video(&photo), None);
    std::fs::write(&movie, b"\0\0\0\x14ftypqt  \0\0\0\0qt  ").unwrap();
    let found = live_photo_video(&photo).unwrap();
    assert!(found
        .to_string_lossy()
        .eq_ignore_ascii_case(&movie.to_string_lossy()));
    let png = directory.path().join("IMG_0001.png");
    std::fs::write(&png, png_bytes([1, 2, 3, 255])).unwrap();
    assert_eq!(live_photo_video(&png), None, "only HEIF and JPEG pair");
}

#[test]
fn reports_orientation_without_applying_it() {
    let directory = tempfile::tempdir().unwrap();
    // 2×1 image tagged "rotate 90° clockwise" (6).
    let source = image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba([x as u8 * 200, 0, 0, 255]));
    let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    let mut bytes = Vec::new();
    {
        use image::ImageEncoder;
        let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif).unwrap();
        encoder
            .write_image(source.as_raw(), 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
    }
    let path = directory.path().join("rotated.png");
    std::fs::write(&path, &bytes).unwrap();
    let item = &items(&path).unwrap()[0];
    assert_eq!((item.width(), item.height()), (2, 1));
    assert_eq!(item.orientation(), Orientation::Rotate90);
    assert_eq!(item.upright_size(), (1, 2));
    let stored = decode_item(&path, item);
    assert_eq!(stored, source);
    assert_eq!(
        orient(stored.clone(), item.orientation()).dimensions(),
        (1, 2)
    );

    // Viewer export keeps stored pixels and the original tag.
    let kept = encode(&stored, "png", 90, Some((&path, item.orientation()))).unwrap();
    let out = directory.path().join("kept.png");
    std::fs::write(&out, kept.bytes()).unwrap();
    let again = &super::items(&out).unwrap()[0];
    assert_eq!(again.orientation(), Orientation::Rotate90);
    assert_eq!((again.width(), again.height()), (2, 1));

    // Editor save declares the pixels upright as shown.
    let shown = encode(
        &stored,
        "jpeg",
        90,
        Some((&path, Orientation::NoTransforms)),
    )
    .unwrap();
    let out = directory.path().join("shown.jpg");
    std::fs::write(&out, shown.bytes()).unwrap();
    let again = &super::items(&out).unwrap()[0];
    assert_eq!(again.orientation(), Orientation::NoTransforms);
    assert_eq!((again.width(), again.height()), (2, 1));
}

#[test]
fn single_image_reports_single_position() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("pixel.png");
    let pixel = image::Rgba([12, 34, 56, 255]);
    image::RgbaImage::from_pixel(4, 3, pixel)
        .save(&path)
        .unwrap();

    let items = items(&path).unwrap();
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.position(), Position::Single);
    assert_eq!((item.width(), item.height()), (4, 3));
    assert_eq!(item.page(), None);
    assert_eq!(item.image(), None);
    assert_eq!(item.frame(), None);

    let rgba = decode_item(&path, item);
    assert_eq!((rgba.width(), rgba.height()), (4, 3));
    assert!(rgba.pixels().all(|value| *value == pixel));
}

#[test]
fn gif_exposes_frames_by_index() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("frames.gif");
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = image::codecs::gif::GifEncoder::new(file);
    for color in COLORS {
        let pixels = RgbaImage::from_pixel(2, 2, image::Rgba(color));
        encoder.encode_frame(image::Frame::new(pixels)).unwrap();
    }
    drop(encoder);

    let items = items(&path).unwrap();
    assert_eq!(items.len(), COLORS.len());
    for (index, (item, color)) in items.iter().zip(COLORS).enumerate() {
        assert_eq!(item.position(), Position::Frame(index as u32));
        assert_eq!(item.frame(), Some(index as u32));
        assert_eq!(item.page(), None);
        assert_eq!(
            decode_item(&path, item).get_pixel(0, 0),
            &image::Rgba(color)
        );
    }
}

#[test]
fn encodes_lossless_formats_that_decodes_again() {
    let directory = tempfile::tempdir().unwrap();
    let source = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
    for format in ["png", "webp"] {
        let encoded = encode(&source, format, 90, None).unwrap();
        assert_eq!(encoded.extension(), format);
        let path = directory.path().join(format!("out.{format}"));
        std::fs::write(&path, encoded.bytes()).unwrap();
        let items = items(&path).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(decode_item(&path, &items[0]), source);
    }
}

#[test]
fn jpeg_uses_canonical_extension_and_flattens_alpha() {
    let directory = tempfile::tempdir().unwrap();
    let transparent = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 0]));
    let encoded = encode(&transparent, "jpeg", 100, None).unwrap();
    assert_eq!(encoded.extension(), "jpg");
    assert!(encoded.bytes().starts_with(&[0xff, 0xd8]));
    let path = directory.path().join("alpha.jpg");
    std::fs::write(&path, encoded.bytes()).unwrap();
    let items = items(&path).unwrap();
    let decoded = decode_item(&path, &items[0]);
    let pixel = decoded.get_pixel(0, 0);
    assert!(pixel[0] > 250 && pixel[1] > 250 && pixel[2] > 250);
    assert_eq!(pixel[3], 255);
}

/// One page drawing a 2×1 Flate-compressed RGB image inside a Form.
fn image_pdf() -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&[255, 0, 0, 0, 0, 255]).unwrap();
    let pixels = encoder.finish().unwrap();
    let content = b"q 2 0 0 1 0 0 cm /Fm1 Do Q";
    let form = b"/Im1 Do";
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Contents 4 0 R \
          /Resources << /XObject << /Fm1 5 0 R /Im1 6 0 R >> >> >>"
            .to_vec(),
    ];
    let stream = |dict: &str, data: &[u8]| {
        let mut object = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        object.extend_from_slice(data);
        object.extend_from_slice(b"\nendstream");
        object
    };
    objects.push(stream("", content));
    objects.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
        form,
    ));
    objects.push(stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /FlateDecode",
        &pixels,
    ));
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn pdf_images_inside_forms_inherit_page_resources() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scan.pdf");
    std::fs::write(&path, image_pdf()).unwrap();
    let items = items(&path).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].position(), Position::Page { page: 0, image: 0 });
    assert_eq!((items[0].width(), items[0].height()), (2, 1));
    let rgba = decode_item(&path, &items[0]);
    assert_eq!(rgba.get_pixel(0, 0), &image::Rgba([255, 0, 0, 255]));
    assert_eq!(rgba.get_pixel(1, 0), &image::Rgba([0, 0, 255, 255]));
}

#[test]
fn rejects_unknown_export_format() {
    let source = image::RgbaImage::new(1, 1);
    assert!(encode(&source, "bmp", 100, None).is_err());
    assert!(encode(&source, "svg", 100, None).is_err());
}
