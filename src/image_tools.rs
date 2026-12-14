use std::path::Path;

use anyhow::{Context, Result};
use image::{ImageReader, RgbImage};

pub(crate) fn load_rgb(path: &Path) -> Result<RgbImage> {
    let mut reader = ImageReader::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("identifying {}", path.display()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    Ok(reader
        .decode()
        .with_context(|| format!("decoding {}", path.display()))?
        .to_rgb8())
}

pub(crate) struct Component {
    pub count: usize,
    pub sum_x: f64,
    pub sum_y: f64,
    pub sum_xx: f64,
    pub sum_yy: f64,
    pub sum_xy: f64,
    pub width: usize,
    pub height: usize,
    pub clipped: bool,
}

impl Component {
    pub fn from_mask(
        mask: &mut [bool],
        queue: &mut Vec<usize>,
        width: usize,
        height: usize,
        seed: usize,
    ) -> Self {
        queue.clear();
        enqueue(seed, mask, queue);
        let mut min = [width, height];
        let mut max = [0; 2];
        let mut sum = [0.0; 5];
        let mut index = 0;
        while let Some(&position) = queue.get(index) {
            index += 1;
            let x = position % width;
            let y = position / width;
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x), max[1].max(y)];
            if x > 0 {
                enqueue(position - 1, mask, queue);
            }
            if x + 1 < width {
                enqueue(position + 1, mask, queue);
            }
            if y > 0 {
                enqueue(position - width, mask, queue);
            }
            if y + 1 < height {
                enqueue(position + width, mask, queue);
            }
            let (x, y) = (x as f64, y as f64);
            for (sum, value) in sum.iter_mut().zip([x, y, x * x, y * y, x * y]) {
                *sum += value;
            }
        }
        let [sum_x, sum_y, sum_xx, sum_yy, sum_xy] = sum;
        Self {
            count: queue.len(),
            sum_x,
            sum_y,
            sum_xx,
            sum_yy,
            sum_xy,
            width: max[0] - min[0] + 1,
            height: max[1] - min[1] + 1,
            clipped: min.contains(&0) || max[0] + 1 == width || max[1] + 1 == height,
        }
    }

    pub fn centroid(&self) -> [f64; 2] {
        let area = self.count as f64;
        [self.sum_x / area, self.sum_y / area]
    }
}

fn enqueue(position: usize, mask: &mut [bool], queue: &mut Vec<usize>) {
    if std::mem::take(&mut mask[position]) {
        queue.push(position);
    }
}
