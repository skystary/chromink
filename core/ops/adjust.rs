use image::RgbaImage;

pub fn grayscale(image: &RgbaImage) -> RgbaImage {
    let mut output = image.clone();
    for pixel in output.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        let luminance =
            (0.2126 * red as f32 + 0.7152 * green as f32 + 0.0722 * blue as f32).round() as u8;
        pixel.0 = [luminance, luminance, luminance, alpha];
    }
    output
}

pub fn auto_color(image: &RgbaImage) -> RgbaImage {
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width == 0 || height == 0 {
        return image.clone();
    }
    let lum = |pixel: &[u8; 4]| {
        0.2126 * pixel[0] as f64 + 0.7152 * pixel[1] as f64 + 0.0722 * pixel[2] as f64
    };
    let total = width * height;
    let step = (total / 120_000).max(1);
    let mut neutral = [0f64; 3];
    let mut neutral_count = 0u64;
    let mut all = [0f64; 3];
    let mut all_count = 0u64;
    for index in (0..total).step_by(step) {
        let pixel = image
            .get_pixel((index % width) as u32, (index / width) as u32)
            .0;
        let maximum = pixel[0].max(pixel[1]).max(pixel[2]) as f64;
        let minimum = pixel[0].min(pixel[1]).min(pixel[2]) as f64;
        let luminance = lum(&pixel);
        for channel in 0..3 {
            all[channel] += pixel[channel] as f64;
        }
        all_count += 1;
        if maximum > 1.0
            && (maximum - minimum) / maximum < 0.28
            && luminance > 18.0
            && luminance < 245.0
        {
            for channel in 0..3 {
                neutral[channel] += pixel[channel] as f64;
            }
            neutral_count += 1;
        }
    }
    let samples = if neutral_count >= 64 {
        neutral_count
    } else {
        neutral = all;
        all_count
    };
    if samples == 0 {
        return image.clone();
    }
    let means = [
        neutral[0] / samples as f64,
        neutral[1] / samples as f64,
        neutral[2] / samples as f64,
    ];
    let gray = (means[0] + means[1] + means[2]) / 3.0;
    let mut gains = [1f64; 3];
    for channel in 0..3 {
        if means[channel] > 1.0 {
            let gain = (gray / means[channel]).clamp(0.8, 1.25);
            gains[channel] = 1.0 + (gain - 1.0) * 0.85;
        }
    }
    let mut balanced = image.clone();
    for pixel in balanced.pixels_mut() {
        for (value, gain) in pixel.0.iter_mut().zip(gains) {
            *value = (*value as f64 * gain).round().clamp(0.0, 255.0) as u8;
        }
    }
    let mut histogram = Vec::with_capacity(total.min(120_000) + 1);
    for index in (0..total).step_by(step) {
        let pixel = balanced
            .get_pixel((index % width) as u32, (index / width) as u32)
            .0;
        histogram.push(lum(&pixel).round().clamp(0.0, 255.0) as u8);
    }
    histogram.sort_unstable();
    if histogram.len() < 8 {
        return balanced;
    }
    let percentile =
        |fraction: f64| histogram[((histogram.len() - 1) as f64 * fraction).round() as usize];
    let low = percentile(0.005) as f64;
    let high = percentile(0.995) as f64;
    if high - low < 16.0 {
        return balanced;
    }
    let median = percentile(0.5) as f64;
    let median_norm = ((median - low) / (high - low)).clamp(0.08, 0.92);
    let gamma = (0.5f64.ln() / median_norm.ln()).clamp(0.8, 1.3);
    for pixel in balanced.pixels_mut() {
        let luminance = lum(&pixel.0);
        if luminance <= low {
            pixel.0[0] = 0;
            pixel.0[1] = 0;
            pixel.0[2] = 0;
        } else if luminance < high {
            let normalized = ((luminance - low) / (high - low)).clamp(0.0, 1.0);
            let mapped = normalized.powf(gamma) * 255.0;
            let factor = mapped / luminance.max(1.0);
            for channel in 0..3 {
                pixel.0[channel] =
                    (pixel.0[channel] as f64 * factor).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    balanced
}
