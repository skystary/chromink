use super::{adjust, correction, crop, filters, EditDocument, EditOp};
use crate::{control::WorkControl, parallel::Parallelism};
use image::RgbaImage;

fn rotate(image: RgbaImage, degrees: u32) -> RgbaImage {
    match degrees % 360 {
        90 => image::imageops::rotate90(&image),
        180 => image::imageops::rotate180(&image),
        270 => image::imageops::rotate270(&image),
        _ => image,
    }
}

pub fn render(
    source: &RgbaImage,
    document: &EditDocument,
    workers: &Parallelism,
    control: &WorkControl,
) -> Result<RgbaImage, String> {
    control.check()?;
    let mut image = source.clone();
    for step in &document.steps {
        control.check()?;
        image = match step {
            EditOp::Correction {
                corners,
                perspective,
                dewarp,
                refine,
            } => {
                let quad = correction::validate_corners(corners)?;
                let corrected = correction::corrected_image(&image, &quad, *perspective, *dewarp)?;
                if refine.len() == 4 {
                    correction::warp_perspective(
                        &corrected,
                        &correction::validate_corners(refine)?,
                    )?
                } else {
                    corrected
                }
            }
            EditOp::Crop {
                x,
                y,
                width,
                height,
            } => crop::apply(&image, *x, *y, *width, *height)?,
            EditOp::Rotate { degrees } => rotate(image, *degrees),
        };
    }
    if document.auto_color {
        image = adjust::auto_color(&image);
    }
    for filter in &document.filters {
        image = filters::apply_filter(&image, &filter.name, filter.parameter)?;
    }
    if document.grayscale {
        image = adjust::grayscale(&image);
    }
    if document.blur > 0.01 {
        image = image::imageops::blur(&image, document.blur.clamp(0.0, 50.0));
    }
    control.check()?;
    let _ = workers;
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::WorkControl;
    use crate::ops::{EditDocument, EditOp};
    use image::{Rgba, RgbaImage};

    #[test]
    fn crop_rotation_and_grayscale_share_one_pipeline() {
        let source = RgbaImage::from_fn(2, 2, |x, y| {
            Rgba([(x * 80 + 20) as u8, (y * 80 + 30) as u8, 60, 255])
        });
        let document = EditDocument {
            steps: vec![
                EditOp::Crop {
                    x: 0.0,
                    y: 0.0,
                    width: 2.0,
                    height: 1.0,
                },
                EditOp::Rotate { degrees: 90 },
            ],
            grayscale: true,
            ..Default::default()
        };
        let output = render(
            &source,
            &document,
            &Parallelism::new(1),
            &WorkControl::unlimited(),
        )
        .unwrap();
        assert_eq!((output.width(), output.height()), (1, 2));
        for pixel in output.pixels() {
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(pixel[1], pixel[2]);
        }
    }
}
