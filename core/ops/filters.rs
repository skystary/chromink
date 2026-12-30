use image::{Rgba, RgbaImage};

fn luma(pixel: &[u8; 3]) -> f32 {
    0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32
}

fn box_blur(image: &RgbaImage, radius: u32) -> RgbaImage {
    let width = image.width() as i32;
    let height = image.height() as i32;
    let radius = radius as i32;
    if radius <= 0 {
        return image.clone();
    }
    let mut horizontal = image.clone();
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0u32; 4];
            let mut count = 0u32;
            for sx in (x - radius).max(0)..=(x + radius).min(width - 1) {
                let pixel = image.get_pixel(sx as u32, y as u32).0;
                for channel in 0..4 {
                    sums[channel] += pixel[channel] as u32;
                }
                count += 1;
            }
            horizontal.put_pixel(
                x as u32,
                y as u32,
                Rgba([
                    (sums[0] / count) as u8,
                    (sums[1] / count) as u8,
                    (sums[2] / count) as u8,
                    (sums[3] / count) as u8,
                ]),
            );
        }
    }
    let mut output = horizontal.clone();
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0u32; 4];
            let mut count = 0u32;
            for sy in (y - radius).max(0)..=(y + radius).min(height - 1) {
                let pixel = horizontal.get_pixel(x as u32, sy as u32).0;
                for channel in 0..4 {
                    sums[channel] += pixel[channel] as u32;
                }
                count += 1;
            }
            output.put_pixel(
                x as u32,
                y as u32,
                Rgba([
                    (sums[0] / count) as u8,
                    (sums[1] / count) as u8,
                    (sums[2] / count) as u8,
                    (sums[3] / count) as u8,
                ]),
            );
        }
    }
    output
}

fn oil(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let detail = parameter.clamp(1.0, 100.0);
    let radius = ((1.0 + (100.0 - detail) / 26.0).round() as u32).clamp(1, 5);
    let levels = (3.0 + detail / 22.0).clamp(3.0, 8.0) as f32;
    let blurred = box_blur(image, radius);
    let mut output = image.clone();
    let width = image.width() as i32;
    let height = image.height() as i32;
    for (x, y, pixel) in output.enumerate_pixels_mut() {
        let jitter = hash(x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663));
        let ox = (jitter & 3) as i32 - 1;
        let oy = ((jitter >> 2) & 3) as i32 - 1;
        let base = blurred
            .get_pixel(
                (x as i32 + ox).clamp(0, width - 1) as u32,
                (y as i32 + oy).clamp(0, height - 1) as u32,
            )
            .0;
        let original = image.get_pixel(x, y).0;
        let mut color = [0u8; 3];
        for channel in 0..3 {
            let mixed = base[channel] as f32 * 0.7 + original[channel] as f32 * 0.3;
            color[channel] =
                ((mixed / 255.0 * levels).round() / levels * 255.0).clamp(0.0, 255.0) as u8;
        }
        let gray = luma(&color);
        let grain = ((jitter >> 8) & 7) as i32 - 3;
        for value in &mut color {
            let saturated = ((*value as f32 - gray) * 1.2 + gray).clamp(0.0, 255.0) as u8;
            *value = (saturated as i32 + grain).clamp(0, 255) as u8;
        }
        pixel.0 = [color[0], color[1], color[2], original[3]];
    }
    output
}

fn overprint(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let width = image.width() as i32;
    let height = image.height() as i32;
    let levels = (parameter.round() as u32).clamp(2, 12);
    let steps = (levels - 1) as f32;
    let shift = (width.min(height) / 700).max(1);
    let sample = |x: i32, y: i32| {
        image
            .get_pixel(x.clamp(0, width - 1) as u32, y.clamp(0, height - 1) as u32)
            .0
    };
    let mut output = image.clone();
    for (x, y, pixel) in output.enumerate_pixels_mut() {
        let original = pixel.0;
        let cyan_source = sample(x as i32 - shift, y as i32 + shift);
        let magenta_source = sample(x as i32 + shift, y as i32 - shift);
        let yellow_source = sample(x as i32 + shift, y as i32 + shift);
        let cyan = 1.0 - cyan_source[0] as f32 / 255.0;
        let magenta = 1.0 - magenta_source[1] as f32 / 255.0;
        let yellow = 1.0 - yellow_source[2] as f32 / 255.0;
        let black = 1.0 - original.iter().copied().max().unwrap_or(0) as f32 / 255.0;
        let c = (cyan * steps).round() / steps;
        let m = (magenta * steps).round() / steps;
        let yv = (yellow * steps).round() / steps;
        let k = if black > 0.62 { 1.0 } else { 0.0 };
        let hash = (x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663)) as i32;
        let grain = ((hash >> 4) & 7) - 3;
        let color = [c, m, yv].map(|ink| {
            let value = (255.0 * (1.0 - ink) * (1.0 - k)) as u8;
            (value as i32 + grain).clamp(0, 255) as u8
        });
        pixel.0 = [color[0], color[1], color[2], original[3]];
    }
    output
}

fn pixelate(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let detail = parameter.clamp(1.0, 40.0);
    let normalized = (detail - 1.0) / 39.0;
    let block =
        ((width.min(height) as f64 * (0.008 + (1.0 - normalized) * 0.025)).round() as usize).max(2);
    let mut output = image.clone();
    for by in (0..height).step_by(block) {
        for bx in (0..width).step_by(block) {
            let mut sums = [0u64; 4];
            let mut count = 0u64;
            for y in by..(by + block).min(height) {
                for x in bx..(bx + block).min(width) {
                    let pixel = image.get_pixel(x as u32, y as u32).0;
                    for channel in 0..4 {
                        sums[channel] += pixel[channel] as u64;
                    }
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let mut color = [0u8; 3];
            for channel in 0..3 {
                color[channel] = ((sums[channel] / count) as u8) & 0xf8;
            }
            for y in by..(by + block).min(height) {
                for x in bx..(bx + block).min(width) {
                    output.put_pixel(
                        x as u32,
                        y as u32,
                        Rgba([color[0], color[1], color[2], 255]),
                    );
                }
            }
        }
    }
    output
}

const GLYPHS: [([u8; 7], char); 10] = [
    ([0, 0, 0, 0, 0, 0, 0], ' '),
    ([0, 0, 0, 0, 0, 0b00100, 0], '.'),
    ([0, 0b00100, 0, 0, 0b00100, 0, 0], ':'),
    ([0, 0, 0, 0b11111, 0, 0, 0], '-'),
    ([0, 0, 0b11111, 0, 0b11111, 0, 0], '='),
    ([0, 0b00100, 0b01110, 0b00100, 0, 0, 0], '+'),
    ([0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0, 0], '*'),
    (
        [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0],
        '#',
    ),
    ([0b11001, 0b11010, 0b00100, 0b01011, 0b10011, 0, 0], '%'),
    (
        [0b01110, 0b10001, 0b10101, 0b10101, 0b10001, 0b01110, 0],
        '@',
    ),
];

fn ascii(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let detail = parameter.clamp(1.0, 500.0);
    let columns = (40.0 + detail * 0.8).round() as usize;
    let cell_w = (width / columns).max(3);
    let cell_h = (cell_w * 2).max(6);
    let mut histogram = [0u32; 256];
    for y in 0..height {
        for x in 0..width {
            let pixel = image.get_pixel(x as u32, y as u32).0;
            let value =
                (0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32)
                    .round()
                    .clamp(0.0, 255.0) as usize;
            histogram[value] += 1;
        }
    }
    let total = (width * height) as u64;
    let percentile = |fraction: f64| {
        let target = total as f64 * fraction;
        let mut seen = 0u64;
        for (value, count) in histogram.iter().enumerate() {
            seen += *count as u64;
            if seen as f64 >= target {
                return value as f64;
            }
        }
        255.0
    };
    let low = percentile(0.02);
    let high = percentile(0.98).max(low + 1.0);
    let mut output = RgbaImage::from_pixel(width as u32, height as u32, Rgba([247, 244, 235, 255]));
    for y0 in (0..height).step_by(cell_h) {
        for x0 in (0..width).step_by(cell_w) {
            let x1 = (x0 + cell_w).min(width);
            let y1 = (y0 + cell_h).min(height);
            let mut sum = 0f64;
            let mut count = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let pixel = image.get_pixel(x as u32, y as u32).0;
                    sum += 0.2126 * pixel[0] as f64
                        + 0.7152 * pixel[1] as f64
                        + 0.0722 * pixel[2] as f64;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let luma = sum / count as f64;
            let normalized = ((luma - low) / (high - low)).clamp(0.0, 1.0);
            let index = ((1.0 - normalized) * 9.0).round().clamp(0.0, 9.0) as usize;
            let glyph = GLYPHS[index].0;
            for (gy, row) in glyph.into_iter().enumerate() {
                for gx in 0..5 {
                    if row & (1 << (4 - gx)) == 0 {
                        continue;
                    }
                    let px = x0 + gx * cell_w / 5;
                    let py = y0 + gy * cell_h / 7;
                    let pw = ((gx + 1) * cell_w / 5).max(px + 1) - px;
                    let ph = ((gy + 1) * cell_h / 7).max(py + 1) - py;
                    for y in py..(py + ph).min(height) {
                        for x in px..(px + pw).min(width) {
                            output.put_pixel(x as u32, y as u32, Rgba([28, 34, 44, 255]));
                        }
                    }
                }
            }
        }
    }
    output
}

fn blueline(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let detail = parameter.clamp(1.0, 100.0);
    let threshold = ((92.0 - detail * 0.68).clamp(18.0, 92.0)) as f32;
    let mut luma_data = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let pixel = image.get_pixel(x as u32, y as u32).0;
            luma_data[y * width + x] =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
        }
    }
    let mut output = RgbaImage::from_pixel(width as u32, height as u32, Rgba([250, 249, 244, 255]));
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let gx = luma_data[y * width + x + 1] - luma_data[y * width + x - 1];
            let gy = luma_data[(y + 1) * width + x] - luma_data[(y - 1) * width + x];
            if gx.abs() + gy.abs() > threshold {
                let strength = ((gx.abs() + gy.abs()).min(90.0) / 90.0).clamp(0.0, 1.0);
                output.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([
                        (42.0 - strength * 12.0) as u8,
                        (76.0 - strength * 20.0) as u8,
                        (176.0 - strength * 24.0) as u8,
                        255,
                    ]),
                );
            }
        }
    }
    output
}

fn hash(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846ca68b);
    value ^ (value >> 16)
}

fn glass(image: &RgbaImage, parameter: f64) -> RgbaImage {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let detail = parameter.clamp(1.0, 500.0);
    let factor = 0.35 + detail / 500.0 * 8.0;
    let cols = ((width as f64 / 100.0 * factor).round() as usize).clamp(4, 120);
    let rows = ((height as f64 / 100.0 * factor).round() as usize).clamp(4, 120);
    let cell_w = width as f64 / cols as f64;
    let cell_h = height as f64 / rows as f64;
    let mut centers = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let jitter = hash((row * 4099 + col * 131 + 17) as u32);
            let jx = ((jitter & 1023) as f64 / 1023.0 - 0.5) * cell_w * 0.45;
            let jy = (((jitter >> 10) & 1023) as f64 / 1023.0 - 0.5) * cell_h * 0.45;
            centers.push((
                (col as f64 + 0.5) * cell_w + jx,
                (row as f64 + 0.5) * cell_h + jy,
            ));
        }
    }
    let nearest = |x: f64, y: f64| -> usize {
        let col = (x / cell_w).floor() as i64;
        let row = (y / cell_h).floor() as i64;
        let mut best = 0usize;
        let mut distance = f64::INFINITY;
        for ry in (row - 1)..=(row + 1) {
            for rx in (col - 1)..=(col + 1) {
                if rx < 0 || ry < 0 || rx >= cols as i64 || ry >= rows as i64 {
                    continue;
                }
                let index = ry as usize * cols + rx as usize;
                let (cx, cy) = centers[index];
                let value = (cx - x).powi(2) + (cy - y).powi(2);
                if value < distance {
                    distance = value;
                    best = index;
                }
            }
        }
        best
    };
    let mut assignment = vec![0u32; width * height];
    let mut sums = vec![[0u64; 3]; cols * rows];
    let mut counts = vec![0u64; cols * rows];
    for y in 0..height {
        for x in 0..width {
            let cell = nearest(x as f64, y as f64);
            assignment[y * width + x] = cell as u32;
            let pixel = image.get_pixel(x as u32, y as u32).0;
            for channel in 0..3 {
                sums[cell][channel] += pixel[channel] as u64;
            }
            counts[cell] += 1;
        }
    }
    let mut colors = vec![[0u8; 3]; cols * rows];
    for index in 0..colors.len() {
        if counts[index] == 0 {
            colors[index] = [180, 180, 180];
            continue;
        }
        let color = sums[index].map(|sum| (sum / counts[index]) as u8);
        let gray = luma(&color);
        let variation =
            ((hash((index as u32).wrapping_mul(2654435761)) & 31) as i32 - 16) as f32 * 0.8;
        colors[index] = color.map(|value| {
            let saturated = ((value as f32 - gray) * 2.1 + gray).clamp(0.0, 255.0) as u8;
            (saturated as f32 + variation).clamp(0.0, 255.0) as u8
        });
    }
    let mut output = RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        for x in 0..width {
            let index = assignment[y * width + x] as usize;
            let left = if x > 0 {
                assignment[y * width + x - 1] as usize
            } else {
                index
            };
            let top = if y > 0 {
                assignment[(y - 1) * width + x] as usize
            } else {
                index
            };
            let color = if left != index || top != index {
                [18, 20, 26]
            } else {
                colors[index]
            };
            output.put_pixel(
                x as u32,
                y as u32,
                Rgba([color[0], color[1], color[2], 255]),
            );
        }
    }
    output
}

pub fn apply_filter(image: &RgbaImage, name: &str, parameter: f64) -> Result<RgbaImage, String> {
    match name {
        "oil" => Ok(oil(image, parameter)),
        "overprint" => Ok(overprint(image, parameter)),
        "pixel" => Ok(pixelate(image, parameter)),
        "ascii" => Ok(ascii(image, parameter)),
        "blueline" => Ok(blueline(image, parameter)),
        "glass" => Ok(glass(image, parameter)),
        _ => Err("未知滤镜".into()),
    }
}
