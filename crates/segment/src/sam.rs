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
    /// the decoder proposes three masks and the one it rates best is kept; with several points it
    /// answers one. The matte's [`Matte::scale`] maps it back to the frame's pixels.
    pub fn segment(&self, rgba: &[u8], w: usize, h: usize, points: &[Point]) -> Result<Matte, SegmentError> {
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
        let (masks, iou) = self.sam.forward_for_embeddings(&emb, h1, w1, &pts, pts.len() == 1).map_err(model_err)?;
        let iou: Vec<f32> = iou.flatten_all().and_then(|t| t.to_vec1()).map_err(model_err)?;
        let best = iou.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
        let low: Vec<f32> = masks.i((0, best)).and_then(|t| t.flatten_all()).and_then(|t| t.to_vec1()).map_err(model_err)?;
        if low.len() != LOW_RES * LOW_RES {
            return Err(SegmentError::Model(format!("unexpected mask size {}", low.len())));
        }
        Ok(Matte { w: w1, h: h1, data: upsample(&low, w1, h1), scale: w as f32 / w1 as f32 })
    }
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
