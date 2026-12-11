//! MobileSAM on the CPU (candle): a frame and prompt points in, a [`Matte`] out.
//!
//! The frame is scaled so its longer side is 1024 pixels (the model's input), encoded once, and
//! the prompt decoder's 256 × 256 mask logits (covering the padded 1024 × 1024 input) are sampled
//! bilinearly back over the scaled frame, so the matte's edge falls between pixels rather than on
//! the decoder's 4-pixel grid.

use std::path::Path;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_transformers::models::segment_anything::sam::{IMAGE_SIZE, Sam};

use crate::{Matte, Point, SegmentError};

/// The prompt decoder's mask size.
const LOW_RES: usize = 256;

fn model_err(e: impl std::fmt::Display) -> SegmentError {
    SegmentError::Model(e.to_string())
}

pub struct Segmenter {
    sam: Sam,
    device: Device,
}

impl Segmenter {
    /// Load the MobileSAM weights ([`crate::MODEL_FILE`]).
    pub fn load(weights: &Path) -> Result<Self, SegmentError> {
        let device = Device::Cpu;
        let data = std::fs::read(weights).map_err(|e| SegmentError::Model(format!("{}: {e}", weights.display())))?;
        let vb = candle_nn::VarBuilder::from_buffered_safetensors(data, DType::F32, &device).map_err(model_err)?;
        let sam = Sam::new_tiny(vb).map_err(model_err)?;
        Ok(Self { sam, device })
    }

    /// Segment the subject the `points` mark in an RGBA8 frame of `w` × `h` pixels. With one point
    /// the decoder proposes three masks and the largest it rates nearly as well as its best is kept
    /// (the whole subject rather than a part of it); with several points it answers one. The matte's [`Matte::scale`] maps it back to the frame's pixels.
    pub fn segment(&self, rgba: &[u8], w: usize, h: usize, points: &[Point]) -> Result<Matte, SegmentError> {
        self.segment_like(rgba, w, h, points, None)
    }

    /// [`Self::segment`] for a subject followed from the previous frame: of the decoder's three
    /// proposals, the one that overlaps `guide` (the previous outline, in this frame's pixels) the
    /// most, so the subject keeps its extent instead of shrinking to one of its parts.
    pub fn segment_like(&self, rgba: &[u8], w: usize, h: usize, points: &[Point], guide: Option<&[[f32; 2]]>) -> Result<Matte, SegmentError> {
        if w == 0 || h == 0 || rgba.len() < w * h * 4 {
            return Err(SegmentError::Input("bad frame size".into()));
        }
        if points.is_empty() {
            return Err(SegmentError::Input("no prompt point".into()));
        }
        let k = IMAGE_SIZE as f32 / w.max(h) as f32;
        let (w1, h1) = (((w as f32 * k).round() as usize).clamp(1, IMAGE_SIZE), ((h as f32 * k).round() as usize).clamp(1, IMAGE_SIZE));
        let rgb: Vec<u8> = rgba.chunks_exact(4).take(w * h).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).ok_or_else(|| SegmentError::Input("bad frame".into()))?;
        let img = image::imageops::resize(&img, w1 as u32, h1 as u32, image::imageops::FilterType::Triangle);
        let t = Tensor::from_vec(img.into_raw(), (h1, w1, 3), &self.device).map_err(model_err)?.permute((2, 0, 1)).map_err(model_err)?;
        let emb = self.sam.embeddings(&t).map_err(model_err)?;
        let pts: Vec<(f64, f64, bool)> = points.iter().map(|p| (p.x as f64, p.y as f64, p.positive)).collect();
        let (masks, iou) = self.sam.forward_for_embeddings(&emb, h1, w1, &pts, pts.len() == 1 || guide.is_some()).map_err(model_err)?;
        let iou: Vec<f32> = iou.flatten_all().and_then(|t| t.to_vec1()).map_err(model_err)?;
        let mut candidates = Vec::with_capacity(iou.len());
        for k in 0..iou.len() {
            let low: Vec<f32> = masks.i((0, k)).and_then(|t| t.flatten_all()).and_then(|t| t.to_vec1()).map_err(model_err)?;
            if low.len() != LOW_RES * LOW_RES {
                return Err(SegmentError::Model(format!("unexpected mask size {}", low.len())));
            }
            candidates.push(low);
        }
        let region = (w1.div_ceil(IMAGE_SIZE / LOW_RES), h1.div_ceil(IMAGE_SIZE / LOW_RES));
        let low = match guide {
            // a grid cell is 4 model pixels; a frame pixel is `k` model pixels
            Some(g) if g.len() >= 3 => closest(&candidates, g, region, (IMAGE_SIZE / LOW_RES) as f32 / k),
            _ => pick(&candidates, &iou, region),
        }
        .ok_or_else(|| SegmentError::Model("no mask".into()))?;
        Ok(Matte { w: w1, h: h1, data: upsample(low, w1, h1), scale: w as f32 / w1 as f32 })
    }
}

/// How far below the best predicted quality a larger proposal may be and still win.
const QUALITY_SLACK: f32 = 0.12;

/// A proposal covering more of the picture than this is the whole frame, not a subject.
const MAX_COVER: f32 = 0.85;

/// Of the decoder's proposals for one point (a part, the object, the whole subject), the largest
/// whose predicted quality is close to the best and that is not the whole picture: a click on a
/// shirt means the person wearing it, not the scene. `region` is the picture's part of the
/// 256 × 256 grid (the rest is padding).
fn pick<'a>(candidates: &'a [Vec<f32>], iou: &[f32], region: (usize, usize)) -> Option<&'a Vec<f32>> {
    let best = iou.iter().copied().fold(f32::MIN, f32::max);
    let (gw, gh) = (region.0.clamp(1, LOW_RES), region.1.clamp(1, LOW_RES));
    let area = |c: &Vec<f32>| (0..gh).map(|y| c[y * LOW_RES..y * LOW_RES + gw].iter().filter(|v| **v > 0.0).count()).sum::<usize>();
    let whole = (gw * gh) as f32 * MAX_COVER;
    let ranked = || candidates.iter().zip(iou).map(|(c, q)| (c, *q, area(c)));
    ranked()
        .filter(|(_, q, a)| *q >= best - QUALITY_SLACK && (*a as f32) <= whole)
        .max_by_key(|(_, _, a)| *a)
        .or_else(|| ranked().max_by(|a, b| a.1.total_cmp(&b.1)))
        .map(|(c, _, _)| c)
}

/// The proposal overlapping the polygon `guide` (frame pixels) the most (intersection over union
/// on the grid cells of the picture's `region`); `cell` is the size of a grid cell in frame pixels.
fn closest<'a>(candidates: &'a [Vec<f32>], guide: &[[f32; 2]], region: (usize, usize), cell: f32) -> Option<&'a Vec<f32>> {
    let (gw, gh) = (region.0.clamp(1, LOW_RES), region.1.clamp(1, LOW_RES));
    let inside: Vec<bool> = (0..gw * gh).map(|i| crate::contains(guide, [((i % gw) as f32 + 0.5) * cell, ((i / gw) as f32 + 0.5) * cell])).collect();
    let overlap = |c: &Vec<f32>| {
        let (mut both, mut either) = (0usize, 0usize);
        for (i, g) in inside.iter().enumerate() {
            let m = c[(i / gw) * LOW_RES + i % gw] > 0.0;
            both += usize::from(m && *g);
            either += usize::from(m || *g);
        }
        both as f32 / either.max(1) as f32
    };
    candidates.iter().max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
}

/// Bilinear samples of the 256 × 256 logits (covering 1024 × 1024 input pixels) at the centres of
/// the scaled frame's `w` × `h` pixels.
fn upsample(low: &[f32], w: usize, h: usize) -> Vec<f32> {
    let f = LOW_RES as f32 / IMAGE_SIZE as f32;
    let at = |x: usize, y: usize| low[y.min(LOW_RES - 1) * LOW_RES + x.min(LOW_RES - 1)];
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let sy = ((y as f32 + 0.5) * f - 0.5).max(0.0);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        for x in 0..w {
            let sx = ((x as f32 + 0.5) * f - 0.5).max(0.0);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
            let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
            out.push(top * (1.0 - fy) + bottom * fy);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_followed_subject_keeps_the_proposal_shaped_like_its_last_outline() {
        let n = LOW_RES * LOW_RES;
        // proposals: the top rows (a part), the top half (the subject), everything
        let rows = |r: usize| (0..n).map(|i| if i / LOW_RES < r { 1.0 } else { -1.0 }).collect::<Vec<f32>>();
        let c = [rows(20), rows(128), rows(256)];
        // last outline: the top half, in a frame where a grid cell is 2 pixels
        let guide = [[0.0, 0.0], [512.0, 0.0], [512.0, 256.0], [0.0, 256.0]];
        assert_eq!(closest(&c, &guide, (LOW_RES, LOW_RES), 2.0), Some(&c[1]));
    }

    #[test]
    fn the_whole_subject_wins_over_a_part_and_over_the_frame() {
        let n = LOW_RES * LOW_RES;
        let fill = |k: usize| (0..n).map(|i| if i < k { 1.0 } else { -1.0 }).collect::<Vec<f32>>();
        let (part, whole, frame) = (fill(n / 10), fill(n / 2), fill(n));
        let c = [part, whole.clone(), frame];
        // the whole frame is too big to be a subject, even rated as well
        assert_eq!(pick(&c, &[0.95, 0.9, 0.95], (LOW_RES, LOW_RES)), Some(&whole));
        // a part rated far better than anything larger stays the answer
        assert_eq!(pick(&c, &[0.95, 0.5, 0.5], (LOW_RES, LOW_RES)), Some(&c[0]));
    }

    /// Runs only where the weights are present (`FILMCRAFT_SAM_WEIGHTS`): a bright square on a dark
    /// background, prompted at its centre, comes back as a subject around that square.
    #[test]
    fn a_square_prompted_at_its_centre_is_segmented() {
        let Ok(path) = std::env::var("FILMCRAFT_SAM_WEIGHTS") else { return };
        let seg = Segmenter::load(Path::new(&path)).unwrap();
        let (w, h) = (320usize, 240usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let inside = (100..220).contains(&x) && (60..180).contains(&y);
                let v = if inside { [230, 80, 40, 255] } else { [20, 30, 40, 255] };
                rgba[(y * w + x) * 4..][..4].copy_from_slice(&v);
            }
        }
        let m = seg.segment(&rgba, w, h, &[Point { x: 0.5, y: 0.5, positive: true }]).unwrap();
        let poly = crate::contour(&m, 64).unwrap();
        assert!(crate::contains(&poly, [160.0, 120.0]));
        assert!(!crate::contains(&poly, [20.0, 20.0]) && !crate::contains(&poly, [300.0, 220.0]));
        for p in &poly {
            assert!(p[0] > 80.0 && p[0] < 240.0 && p[1] > 40.0 && p[1] < 200.0, "{p:?} strays from the square");
        }
    }
}
