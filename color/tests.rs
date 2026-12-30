use crate::pixel;

#[test]
fn packs_rgba_with_source_dimensions() {
    let rgb = [10, 20, 30, 40, 50, 60, 70, 80, 90, 1, 2, 3];
    let image = pixel::to_rgba8(&rgb, 2, 2, pixel::Space::Rgb, false).unwrap();
    assert_eq!(image.dimensions(), (2, 2));
    assert_eq!(image.get_pixel(1, 1), &image::Rgba([1, 2, 3, 255]));

    let gray = [7, 128];
    let image = pixel::to_rgba8(&gray, 2, 1, pixel::Space::Gray, false).unwrap();
    assert_eq!(image.dimensions(), (2, 1));
    assert_eq!(image.get_pixel(1, 0), &image::Rgba([128, 128, 128, 255]));
}

#[test]
fn keeps_alpha_and_uses_icc_for_cmyk() {
    let gray_alpha = [10, 0, 200, 128];
    let image = pixel::to_rgba8(&gray_alpha, 2, 1, pixel::Space::Gray, true).unwrap();
    assert_eq!(image.get_pixel(0, 0), &image::Rgba([10, 10, 10, 0]));
    assert_eq!(image.get_pixel(1, 0), &image::Rgba([200, 200, 200, 128]));

    let white_ink = [0, 0, 0, 0];
    let white = pixel::cmyk_to_rgb(&white_ink, 1).unwrap();
    assert!(white.iter().all(|channel| *channel > 250));

    let black_ink = [255, 255, 255, 255];
    let black = pixel::cmyk_to_rgb(&black_ink, 1).unwrap();
    assert!(black.iter().all(|channel| *channel < 5));

    let profile = include_bytes!("assets/CGATS001Compat-v2-micro.icc");
    let sample = [12, 200, 80, 30];
    let direct = pixel::cmyk_to_rgb(&sample, 1).unwrap();
    let tagged = pixel::icc_to_rgba8(profile, &sample, 1, 1, 4, false).unwrap();
    assert_eq!(
        tagged.get_pixel(0, 0),
        &image::Rgba([direct[0], direct[1], direct[2], 255])
    );
}
