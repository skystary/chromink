//! Perspective correction and page dewarping.

fn correction_sample(image: &image::RgbaImage, x: f64, y: f64) -> [u8; 4] {
    if x < 0.0 || y < 0.0 || x >= image.width() as f64 || y >= image.height() as f64 {
        return [255, 255, 255, 255];
    }
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(image.width().saturating_sub(1));
    let y1 = (y0 + 1).min(image.height().saturating_sub(1));
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let p00 = image.get_pixel(x0, y0);
    let p10 = image.get_pixel(x1, y0);
    let p01 = image.get_pixel(x0, y1);
    let p11 = image.get_pixel(x1, y1);
    std::array::from_fn(|channel| {
        let top = p00[channel] as f64 * (1.0 - fx) + p10[channel] as f64 * fx;
        let bottom = p01[channel] as f64 * (1.0 - fx) + p11[channel] as f64 * fx;
        (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8
    })
}

fn solve_homography(source: &[[f64; 2]; 4], target: &[[f64; 2]; 4]) -> Option<[f64; 9]> {
    let mut matrix = [[0f64; 9]; 8];
    for index in 0..4 {
        let [x, y] = source[index];
        let [u, v] = target[index];
        matrix[index * 2] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        matrix[index * 2 + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    let mut result = [1.0; 9];
    result[..8].copy_from_slice(&solve_augmented(matrix, 1e-12)?);
    Some(result)
}

/// Gauss-Jordan elimination with partial pivoting. Only the homography
/// fit skips near-zero factors. The last column is the right hand side.
fn solve_augmented<const N: usize, const M: usize>(
    mut matrix: [[f64; M]; N],
    skip_below: f64,
) -> Option<[f64; N]> {
    debug_assert_eq!(M, N + 1);
    for column in 0..N {
        let pivot = (column..N).max_by(|a, b| {
            matrix[*a][column]
                .abs()
                .partial_cmp(&matrix[*b][column].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if matrix[pivot][column].abs() < 1e-9 {
            return None;
        }
        matrix.swap(column, pivot);
        let divisor = matrix[column][column];
        for item in &mut matrix[column] {
            *item /= divisor;
        }
        let normalized = matrix[column];
        for (i, row) in matrix.iter_mut().enumerate() {
            let factor = row[column];
            if i == column || factor.abs() < skip_below {
                continue;
            }
            for (value, coefficient) in row[column..].iter_mut().zip(&normalized[column..]) {
                *value -= factor * coefficient;
            }
        }
    }
    Some(matrix.map(|row| row[N]))
}

pub fn warp_perspective(
    source: &image::RgbaImage,
    corners: &[[f64; 2]; 4],
) -> Result<image::RgbaImage, String> {
    let width = source.width() as f64;
    let height = source.height() as f64;
    let source_quad = corners.map(|[x, y]| [x * width, y * height]);
    let top = ((source_quad[1][0] - source_quad[0][0]).powi(2)
        + (source_quad[1][1] - source_quad[0][1]).powi(2))
    .sqrt()
    .max(
        ((source_quad[2][0] - source_quad[3][0]).powi(2)
            + (source_quad[2][1] - source_quad[3][1]).powi(2))
        .sqrt(),
    );
    let side = ((source_quad[3][0] - source_quad[0][0]).powi(2)
        + (source_quad[3][1] - source_quad[0][1]).powi(2))
    .sqrt()
    .max(
        ((source_quad[2][0] - source_quad[1][0]).powi(2)
            + (source_quad[2][1] - source_quad[1][1]).powi(2))
        .sqrt(),
    );
    let target_w = top.round().clamp(2.0, 12000.0) as u32;
    let target_h = side.round().clamp(2.0, 12000.0) as u32;
    let output_w = target_w;
    let output_h = target_h;
    let destination = [
        [0.0, 0.0],
        [target_w as f64, 0.0],
        [target_w as f64, target_h as f64],
        [0.0, target_h as f64],
    ];
    let transform = solve_homography(&destination, &source_quad).ok_or("透视变换无效")?;
    let mut output =
        image::RgbaImage::from_pixel(output_w, output_h, image::Rgba([255, 255, 255, 255]));
    for y in 0..output_h {
        for x in 0..output_w {
            let denominator = transform[6] * x as f64 + transform[7] * y as f64 + transform[8];
            if denominator.abs() < 1e-12 {
                continue;
            }
            let source_x =
                (transform[0] * x as f64 + transform[1] * y as f64 + transform[2]) / denominator;
            let source_y =
                (transform[3] * x as f64 + transform[4] * y as f64 + transform[5]) / denominator;
            output.put_pixel(
                x,
                y,
                image::Rgba(correction_sample(source, source_x, source_y)),
            );
        }
    }
    Ok(output)
}

pub fn detect_page_corners(source: &image::RgbaImage) -> Option<([[f64; 2]; 4], f64)> {
    let width = source.width() as usize;
    let height = source.height() as usize;
    if width < 32 || height < 32 {
        return None;
    }
    let mut border = [[0u32; 256]; 3];
    let mut border_count = 0u32;
    let margin = 3usize.min(width / 8).min(height / 8).max(1);
    for y in 0..height {
        for x in 0..width {
            if x >= margin && x + margin < width && y >= margin && y + margin < height {
                continue;
            }
            let pixel = source.get_pixel(x as u32, y as u32).0;
            for channel in 0..3 {
                border[channel][pixel[channel] as usize] += 1;
            }
            border_count += 1;
        }
    }
    if border_count == 0 {
        return None;
    }
    let median = |histogram: &[u32; 256]| -> u8 {
        let mut seen = 0;
        for (value, count) in histogram.iter().enumerate() {
            seen += count;
            if seen * 2 >= border_count {
                return value as u8;
            }
        }
        0
    };
    // Use a luminance histogram for a stable background estimate.
    let mut luminance_histogram = [0u32; 256];
    for y in 0..height {
        for x in 0..width {
            if x >= margin && x + margin < width && y >= margin && y + margin < height {
                continue;
            }
            let pixel = source.get_pixel(x as u32, y as u32).0;
            let luma = (0.2126 * pixel[0] as f32
                + 0.7152 * pixel[1] as f32
                + 0.0722 * pixel[2] as f32) as usize;
            luminance_histogram[luma.min(255)] += 1;
        }
    }
    let background_luma = {
        let mut seen = 0;
        let mut value = 0u8;
        for (luma, count) in luminance_histogram.iter().enumerate() {
            seen += count;
            if seen * 2 >= border_count {
                value = luma as u8;
                break;
            }
        }
        value
    };
    let background = [median(&border[0]), median(&border[1]), median(&border[2])];
    let mut mask = vec![false; width * height];
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            let luma =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
            let color_distance = (0..3)
                .map(|channel| (pixel[channel] as i16 - background[channel] as i16).abs())
                .max()
                .unwrap_or(0);
            mask[y * width + x] =
                color_distance > 28 || (luma - background_luma as f32).abs() > 26.0;
        }
    }
    let mut visited = vec![false; width * height];
    let mut best = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    for start in 0..width * height {
        if !mask[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        let mut component = Vec::new();
        while let Some(index) = queue.pop_front() {
            component.push(index);
            let x = index % width;
            let y = index / width;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx >= width || ny >= height {
                    continue;
                }
                let next = ny * width + nx;
                if mask[next] && !visited[next] {
                    visited[next] = true;
                    queue.push_back(next);
                }
            }
        }
        if component.len() > best.len() {
            best = component;
        }
    }
    let area_ratio = best.len() as f64 / (width * height) as f64;
    if area_ratio < 0.08 || area_ratio > 0.97 {
        return None;
    }
    let mut tl = [f64::INFINITY; 3];
    let mut tr = [f64::NEG_INFINITY; 3];
    let mut br = [f64::NEG_INFINITY; 3];
    let mut bl = [f64::INFINITY; 3];
    for index in best {
        let x = (index % width) as f64;
        let y = (index / width) as f64;
        let sum = x + y;
        let difference = x - y;
        if sum < tl[0] {
            tl = [sum, x, y];
        }
        if difference > tr[0] {
            tr = [difference, x, y];
        }
        if sum > br[0] {
            br = [sum, x, y];
        }
        if difference < bl[0] {
            bl = [difference, x, y];
        }
    }
    let corners = [
        [tl[1] / width as f64, tl[2] / height as f64],
        [tr[1] / width as f64, tr[2] / height as f64],
        [br[1] / width as f64, br[2] / height as f64],
        [bl[1] / width as f64, bl[2] / height as f64],
    ];
    let area = 0.5
        * ((corners[0][0] * corners[1][1] - corners[1][0] * corners[0][1])
            + (corners[1][0] * corners[2][1] - corners[2][0] * corners[1][1])
            + (corners[2][0] * corners[3][1] - corners[3][0] * corners[2][1])
            + (corners[3][0] * corners[0][1] - corners[0][0] * corners[3][1]))
            .abs();
    if area < 0.08 {
        return None;
    }
    Some((corners, area_ratio.clamp(0.0, 1.0)))
}

fn solve_quadratic(points: &[(f64, f64)]) -> Option<[f64; 3]> {
    if points.len() < 8 {
        return None;
    }
    let mut matrix = [[0f64; 4]; 3];
    for (t, value) in points {
        let powers = [1.0, *t, t * t];
        for row in 0..3 {
            for column in 0..3 {
                matrix[row][column] += powers[row] * powers[column];
            }
            matrix[row][3] += powers[row] * value;
        }
    }
    solve_augmented(matrix, 0.0)
}

fn robust_quadratic(points: &[(f64, f64)], limit: f64) -> Option<[f64; 3]> {
    let mut filtered = points.to_vec();
    for _ in 0..2 {
        let curve = solve_quadratic(&filtered)?;
        let before = filtered.len();
        filtered.retain(|(t, value)| {
            let predicted = curve[0] + curve[1] * t + curve[2] * t * t;
            (predicted - value).abs() <= limit
        });
        if filtered.len() < 8 || filtered.len() == before {
            break;
        }
    }
    solve_quadratic(&filtered)
}

#[allow(dead_code)]
fn dewarp_page_boundary(source: &image::RgbaImage) -> image::RgbaImage {
    let width = source.width() as usize;
    let height = source.height() as usize;
    if width < 64 || height < 64 {
        return source.clone();
    }
    let mut luma = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            luma[y * width + x] =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
        }
    }
    let mut gradient = vec![0f32; width * height];
    let mut samples = Vec::new();
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let value = (luma[y * width + x + 1] - luma[y * width + x - 1]).abs()
                + (luma[(y + 1) * width + x] - luma[(y - 1) * width + x]).abs();
            gradient[y * width + x] = value;
            if (x + y) % 7 == 0 {
                samples.push(value);
            }
        }
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let threshold = samples
        .get(samples.len() * 3 / 5)
        .copied()
        .unwrap_or(20.0)
        .clamp(10.0, 70.0);
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let x_start = (width as f64 * 0.005) as usize;
    let x_end = (width as f64 * 0.18) as usize;
    let y_start = (height as f64 * 0.015) as usize;
    let y_end = (height as f64 * 0.985) as usize;
    for y in y_start..y_end {
        let mut best = (0.0, x_start);
        for x in x_start..x_end.max(x_start + 1) {
            let value = gradient[y * width + x];
            if value > best.0 {
                best = (value, x);
            }
        }
        if best.0 > threshold {
            left.push((y as f64 / height as f64, best.1 as f64));
        }
        let mut best = (0.0, width - x_start - 1);
        for x in (width.saturating_sub(x_end)..width.saturating_sub(x_start)).rev() {
            let value = gradient[y * width + x];
            if value > best.0 {
                best = (value, x);
            }
        }
        if best.0 > threshold {
            right.push((y as f64 / height as f64, best.1 as f64));
        }
    }
    for x in x_start..width.saturating_sub(x_start) {
        let mut best = (0.0, y_start);
        for y in y_start..(height as f64 * 0.18) as usize {
            let value = gradient[y * width + x];
            if value > best.0 {
                best = (value, y);
            }
        }
        if best.0 > threshold {
            top.push((x as f64 / width as f64, best.1 as f64));
        }
        let mut best = (0.0, height - y_start - 1);
        for y in (height.saturating_sub((height as f64 * 0.18) as usize)
            ..height.saturating_sub(y_start))
            .rev()
        {
            let value = gradient[y * width + x];
            if value > best.0 {
                best = (value, y);
            }
        }
        if best.0 > threshold {
            bottom.push((x as f64 / width as f64, best.1 as f64));
        }
    }
    if left.len() < 10 || right.len() < 10 || top.len() < 10 || bottom.len() < 10 {
        return source.clone();
    }
    let limit = (height.min(width) as f64 * 0.02).max(2.0);
    let left_curve = match robust_quadratic(&left, limit) {
        Some(curve) => curve,
        None => return source.clone(),
    };
    let right_curve = match robust_quadratic(&right, limit) {
        Some(curve) => curve,
        None => return source.clone(),
    };
    let top_curve = match robust_quadratic(&top, limit) {
        Some(curve) => curve,
        None => return source.clone(),
    };
    let bottom_curve = match robust_quadratic(&bottom, limit) {
        Some(curve) => curve,
        None => return source.clone(),
    };
    let curve_mid = |curve: [f64; 3]| {
        let curve_value = curve[0] * 0.25 + curve[1] * 0.5 + curve[2];
        let line_value = (curve[2] + curve[0] + curve[1] + curve[2]) * 0.5;
        (curve_value - line_value).abs()
    };
    let deviation = curve_mid(left_curve)
        .max(curve_mid(right_curve))
        .max(curve_mid(top_curve))
        .max(curve_mid(bottom_curve));
    if deviation < 0.5 || deviation > height.min(width) as f64 * 0.08 {
        return source.clone();
    }
    let evaluate = |curve: [f64; 3], t: f64| curve[0] + curve[1] * t + curve[2] * t * t;
    let left_at = |t: f64| evaluate(left_curve, t).clamp(0.0, width as f64 - 1.0);
    let right_at = |t: f64| evaluate(right_curve, t).clamp(0.0, width as f64 - 1.0);
    let top_at = |t: f64| evaluate(top_curve, t).clamp(0.0, height as f64 - 1.0);
    let bottom_at = |t: f64| evaluate(bottom_curve, t).clamp(0.0, height as f64 - 1.0);
    let p00 = [left_at(0.0), top_at(left_at(0.0) / width as f64)];
    let p10 = [right_at(0.0), top_at(right_at(0.0) / width as f64)];
    let p01 = [left_at(1.0), bottom_at(left_at(1.0) / width as f64)];
    let p11 = [right_at(1.0), bottom_at(right_at(1.0) / width as f64)];
    let mut output = image::RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        let v = y as f64 / (height - 1) as f64;
        for x in 0..width {
            let u = x as f64 / (width - 1) as f64;
            let top_point = [
                p00[0] + u * (p10[0] - p00[0]),
                top_at(p00[0] / width as f64 + u * (p10[0] - p00[0]) / width as f64),
            ];
            let bottom_point = [
                p01[0] + u * (p11[0] - p01[0]),
                bottom_at(p01[0] / width as f64 + u * (p11[0] - p01[0]) / width as f64),
            ];
            let left_point = [left_at(v), p00[1] + v * (p01[1] - p00[1])];
            let right_point = [right_at(v), p10[1] + v * (p11[1] - p10[1])];
            let corner = [
                p00[0] * (1.0 - u) * (1.0 - v)
                    + p10[0] * u * (1.0 - v)
                    + p01[0] * (1.0 - u) * v
                    + p11[0] * u * v,
                p00[1] * (1.0 - u) * (1.0 - v)
                    + p10[1] * u * (1.0 - v)
                    + p01[1] * (1.0 - u) * v
                    + p11[1] * u * v,
            ];
            let source_x = top_point[0] * (1.0 - v)
                + bottom_point[0] * v
                + left_point[0] * (1.0 - u)
                + right_point[0] * u
                - corner[0];
            let source_y = top_point[1] * (1.0 - v)
                + bottom_point[1] * v
                + left_point[1] * (1.0 - u)
                + right_point[1] * u
                - corner[1];
            output.put_pixel(
                x as u32,
                y as u32,
                image::Rgba(correction_sample(source, source_x, source_y)),
            );
        }
    }
    output
}

#[derive(Clone, Copy)]
struct WarpTrack {
    target: f64,
    curve: [f64; 3],
}

fn trace_tracks(luma: &[f32], width: usize, height: usize, vertical: bool) -> Vec<WarpTrack> {
    let mut samples = Vec::new();
    let limit = if vertical { width } else { height };
    for index in 0..luma.len() {
        let x = index % width;
        let y = index / width;
        let value = if vertical {
            if x == 0 || x + 1 >= width {
                continue;
            }
            (luma[y * width + x + 1] - luma[y * width + x - 1]).abs()
        } else {
            if y == 0 || y + 1 >= height {
                continue;
            }
            (luma[(y + 1) * width + x] - luma[(y - 1) * width + x]).abs()
        };
        if (x + y).is_multiple_of(13) {
            samples.push(value);
        }
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let threshold = samples
        .get(samples.len() * 3 / 5)
        .copied()
        .unwrap_or(18.0)
        .clamp(10.0, 60.0);
    let center = if vertical { height / 2 } else { width / 2 };
    let mut seeds = Vec::new();
    let scan = if vertical { width } else { height };
    for index in 1..scan - 1 {
        let value = if vertical {
            (luma[center * width + index + 1] - luma[center * width + index - 1]).abs()
        } else {
            (luma[(index + 1) * width + center] - luma[(index - 1) * width + center]).abs()
        };
        if value > threshold {
            seeds.push((value, index));
        }
    }
    seeds.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let window = (limit as f64 * 0.04).round().max(3.0) as usize;
    let mut tracks = Vec::new();
    for (_, seed) in seeds {
        if tracks.len() >= 10 {
            break;
        }
        if tracks
            .iter()
            .any(|track: &WarpTrack| (track.target - seed as f64).abs() < limit as f64 * 0.02)
        {
            continue;
        }
        let mut points = Vec::new();
        for direction in [false, true] {
            let mut position = seed;
            let range: Box<dyn Iterator<Item = usize>> = if vertical {
                if direction {
                    Box::new(center..height)
                } else {
                    Box::new((0..=center).rev())
                }
            } else if direction {
                Box::new(center..width)
            } else {
                Box::new((0..=center).rev())
            };
            for step in range {
                let start = position.saturating_sub(window);
                let end = (position + window + 1).min(limit);
                let mut best = (0.0, position);
                for candidate in start..end {
                    let value = if vertical {
                        if candidate == 0 || candidate + 1 >= width {
                            continue;
                        }
                        (luma[step * width + candidate + 1] - luma[step * width + candidate - 1])
                            .abs()
                    } else {
                        if candidate == 0 || candidate + 1 >= height {
                            continue;
                        }
                        (luma[(candidate + 1) * width + step]
                            - luma[(candidate - 1) * width + step])
                            .abs()
                    };
                    if value > best.0 {
                        best = (value, candidate);
                    }
                }
                if best.0 < threshold * 0.35 {
                    break;
                }
                position = best.1;
                if vertical {
                    points.push((step as f64 / height as f64, position as f64));
                } else {
                    points.push((step as f64 / width as f64, position as f64));
                }
            }
        }
        if points.len() < limit / 2 {
            continue;
        }
        let Some(curve) = robust_quadratic(
            &points,
            (limit.min(if vertical { height } else { width }) as f64 * 0.04).max(2.0),
        ) else {
            continue;
        };
        let curve_at = |t: f64| curve[0] + curve[1] * t + curve[2] * t * t;
        let start = curve_at(0.0);
        let middle = curve_at(0.5);
        let end = curve_at(1.0);
        let variation = (start - middle).abs().max((end - middle).abs());
        if variation < 1.2 || variation > limit as f64 * 0.12 {
            continue;
        }
        let target = middle.clamp(0.0, limit as f64 - 1.0);
        if tracks
            .iter()
            .any(|track: &WarpTrack| (track.target - target).abs() < limit as f64 * 0.02)
        {
            continue;
        }
        tracks.push(WarpTrack { target, curve });
    }
    tracks.sort_by(|a, b| {
        a.target
            .partial_cmp(&b.target)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    tracks
}

fn track_offset(tracks: &[WarpTrack], position: f64, t: f64) -> f64 {
    if tracks.is_empty() {
        return 0.0;
    }
    let evaluate = |track: &WarpTrack| {
        track.curve[0] + track.curve[1] * t + track.curve[2] * t * t - track.target
    };
    if position <= tracks[0].target {
        return evaluate(&tracks[0]);
    }
    if position >= tracks[tracks.len() - 1].target {
        return evaluate(&tracks[tracks.len() - 1]);
    }
    let mut right = 1;
    while right < tracks.len() && tracks[right].target < position {
        right += 1;
    }
    let left = right - 1;
    let span = tracks[right].target - tracks[left].target;
    if span.abs() < 1e-6 {
        return evaluate(&tracks[left]);
    }
    let weight = (position - tracks[left].target) / span;
    evaluate(&tracks[left]) * (1.0 - weight) + evaluate(&tracks[right]) * weight
}

#[allow(dead_code)]
fn dewarp_page_tracks(source: &image::RgbaImage) -> image::RgbaImage {
    let width = source.width() as usize;
    let height = source.height() as usize;
    if width < 64 || height < 64 {
        return source.clone();
    }
    let mut luma = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            luma[y * width + x] =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
        }
    }
    let vertical = trace_tracks(&luma, width, height, true);
    let horizontal = Vec::new();
    if vertical.is_empty() && horizontal.is_empty() {
        return source.clone();
    }
    let mut output = image::RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        for x in 0..width {
            let dx = track_offset(&vertical, x as f64, y as f64 / height as f64);
            let dy = track_offset(&horizontal, y as f64, x as f64 / width as f64);
            let source_x = x as f64 + dx;
            let source_y = y as f64 + dy;
            output.put_pixel(
                x as u32,
                y as u32,
                image::Rgba(correction_sample(source, source_x, source_y)),
            );
        }
    }
    output
}

fn dewarp_page(source: &image::RgbaImage) -> image::RgbaImage {
    let width = source.width() as usize;
    let height = source.height() as usize;
    if width < 64 || height < 64 {
        return source.clone();
    }
    let mut luma = vec![0f32; width * height];
    let mut histogram = [0u32; 256];
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            let value =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
            luma[y * width + x] = value;
            histogram[value.round().clamp(0.0, 255.0) as usize] += 1;
        }
    }
    let percentile = |fraction: f64| {
        let target = (width * height) as f64 * fraction;
        let mut seen = 0u64;
        for (value, count) in histogram.iter().enumerate() {
            seen += *count as u64;
            if seen as f64 >= target {
                return value as f32;
            }
        }
        0.0
    };
    let low = percentile(0.02);
    let high = percentile(0.98);
    if high - low < 20.0 {
        return source.clone();
    }
    let threshold = (low + high) * 0.5;
    let mut left = Vec::new();
    let mut right = Vec::new();
    for y in 1..height - 1 {
        let row = &luma[y * width..(y + 1) * width];
        let first = row.iter().position(|value| *value > threshold);
        let last = row.iter().rposition(|value| *value > threshold);
        if let (Some(first), Some(last)) = (first, last) {
            if first < width / 3 && last > width * 2 / 3 && last - first > width / 2 {
                left.push((y as f64 / height as f64, first as f64));
                right.push((y as f64 / height as f64, last as f64));
            }
        }
    }
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for x in 1..width - 1 {
        let first = (1..height - 1).find(|y| luma[y * width + x] > threshold);
        let last = (1..height - 1)
            .rev()
            .find(|y| luma[y * width + x] > threshold);
        if let (Some(first), Some(last)) = (first, last) {
            if first < height / 3 && last > height * 2 / 3 && last - first > height / 2 {
                top.push((x as f64 / width as f64, first as f64));
                bottom.push((x as f64 / width as f64, last as f64));
            }
        }
    }
    let limit = (width.min(height) as f64 * 0.04).max(2.0);
    let left_curve = if left.len() >= 20 {
        robust_quadratic(&left, limit)
    } else {
        None
    };
    let right_curve = if right.len() >= 20 {
        robust_quadratic(&right, limit)
    } else {
        None
    };
    let top_curve = if top.len() >= 20 {
        robust_quadratic(&top, limit)
    } else {
        None
    };
    let bottom_curve = if bottom.len() >= 20 {
        robust_quadratic(&bottom, limit)
    } else {
        None
    };
    if left_curve.is_none()
        && right_curve.is_none()
        && top_curve.is_none()
        && bottom_curve.is_none()
    {
        return source.clone();
    }
    let evaluate = |curve: Option<[f64; 3]>, t: f64| {
        curve
            .map(|curve| curve[0] + curve[1] * t + curve[2] * t * t)
            .unwrap_or(0.0)
    };
    let left_at = |t: f64| {
        left_curve
            .map(|curve| evaluate(Some(curve), t))
            .unwrap_or(0.0)
            .clamp(0.0, width as f64 - 1.0)
    };
    let right_at = |t: f64| {
        right_curve
            .map(|curve| evaluate(Some(curve), t))
            .unwrap_or(width as f64 - 1.0)
            .clamp(0.0, width as f64 - 1.0)
    };
    let top_at = |t: f64| {
        top_curve
            .map(|curve| evaluate(Some(curve), t))
            .unwrap_or(0.0)
            .clamp(0.0, height as f64 - 1.0)
    };
    let bottom_at = |t: f64| {
        bottom_curve
            .map(|curve| evaluate(Some(curve), t))
            .unwrap_or(height as f64 - 1.0)
            .clamp(0.0, height as f64 - 1.0)
    };
    let mut output = image::RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        let v = y as f64 / (height - 1) as f64;
        for x in 0..width {
            let u = x as f64 / (width - 1) as f64;
            let left_x = left_at(v);
            let right_x = right_at(v);
            let source_x = left_x + u * (right_x - left_x);
            let top_y = top_at((source_x / width as f64).clamp(0.0, 1.0));
            let bottom_y = bottom_at((source_x / width as f64).clamp(0.0, 1.0));
            let source_y = top_y + v * (bottom_y - top_y);
            output.put_pixel(
                x as u32,
                y as u32,
                image::Rgba(correction_sample(source, source_x, source_y)),
            );
        }
    }
    output
}

pub fn corrected_image(
    source: &image::RgbaImage,
    corners: &[[f64; 2]; 4],
    perspective: bool,
    dewarp: bool,
) -> Result<image::RgbaImage, String> {
    if !perspective {
        return Ok(source.clone());
    }
    let warped = warp_perspective(source, corners)?;
    Ok(if dewarp { dewarp_page(&warped) } else { warped })
}

pub fn validate_corners(corners: &[[f64; 2]]) -> Result<[[f64; 2]; 4], String> {
    if corners.len() != 4 {
        return Err("需要四个角点".into());
    }
    let mut result = [[0f64; 2]; 4];
    for (index, point) in corners.iter().enumerate() {
        if !point[0].is_finite() || !point[1].is_finite() {
            return Err("角点无效".into());
        }
        result[index] = [point[0].clamp(0.0, 1.0), point[1].clamp(0.0, 1.0)];
    }
    let area = 0.5
        * ((result[0][0] * result[1][1] - result[1][0] * result[0][1])
            + (result[1][0] * result[2][1] - result[2][0] * result[1][1])
            + (result[2][0] * result[3][1] - result[3][0] * result[2][1])
            + (result[3][0] * result[0][1] - result[0][0] * result[3][1]))
            .abs();
    if area < 0.01 {
        return Err("角点面积过小".into());
    }
    let center = [
        result.iter().map(|point| point[0]).sum::<f64>() / 4.0,
        result.iter().map(|point| point[1]).sum::<f64>() / 4.0,
    ];
    result.sort_by(|left, right| {
        let left_angle = (left[1] - center[1]).atan2(left[0] - center[0]);
        let right_angle = (right[1] - center[1]).atan2(right[0] - center[0]);
        left_angle
            .partial_cmp(&right_angle)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let start = result
        .iter()
        .enumerate()
        .min_by(|(_, left), (_, right)| {
            (left[0] + left[1])
                .partial_cmp(&(right[0] + right[1]))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
        .unwrap_or(0);
    result.rotate_left(start);
    Ok(result)
}
