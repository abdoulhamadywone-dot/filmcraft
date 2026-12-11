//! # filmcraft-segment
//!
//! Subject segmentation for AI rotoscoping and background removal.
//!
//! * [`Matte`]: a soft segmentation (one logit per pixel, positive inside the subject).
//! * [`contour`]: the outer edge of the matte's largest region as a closed polygon with a fixed
//!   number of vertices, starting at its topmost point and running clockwise on screen, so the
//!   polygons of successive frames interpolate vertex by vertex as mask path keyframes.
//! * [`prompts`]: the points that carry a subject from one frame to the next: positive points
//!   inside the previous frame's outline, negative points just outside its bounding box.
//! * [`sam`] (feature `sam`): MobileSAM (a TinyViT image encoder with Segment Anything's prompt
//!   decoder) on the CPU via candle, which turns a frame and prompt points into a [`Matte`].

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

#[cfg(feature = "sam")]
pub mod sam;

/// The model file, as downloaded into the models directory.
pub const MODEL_FILE: &str = "mobile_sam-tiny-vitt.safetensors";
/// Where it comes from (MobileSAM weights, Apache-2.0, in candle's safetensors layout), pinned to a revision.
pub const MODEL_URL: &str = "https://huggingface.co/lmz/candle-sam/resolve/8b4cb7c743f3b3cb8afd212a86ae15b1bbfdac97/mobile_sam-tiny-vitt.safetensors";
pub const MODEL_SHA256: &str = "5ad43a841b57cc798e2837e251c15aa9f602868a1780d195459383d117784cf7";
pub const MODEL_SIZE: u64 = 40_613_024;
/// Directory of the model under the models directory.
pub const MODEL_DIR: &str = "mobile-sam";

#[derive(Debug, thiserror::Error)]
pub enum SegmentError {
    #[error("segmentation model: {0}")]
    Model(String),
    #[error("{0}")]
    Input(String),
}

/// A prompt point in normalized image coordinates (0..1); `positive` marks the subject, otherwise the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub positive: bool,
}

/// A soft segmentation: `data[y * w + x]` is a logit, positive inside the subject. One matte pixel
/// covers `scale` × `scale` pixels of the segmented image.
#[derive(Clone, Debug, PartialEq)]
pub struct Matte {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
    pub scale: f32,
}

impl Matte {
    fn inside(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.data[y as usize * self.w + x as usize] > 0.0
    }

    /// Share of the matte inside the subject (0..1).
    pub fn coverage(&self) -> f32 {
        if self.data.is_empty() {
            return 0.0;
        }
        self.data.iter().filter(|v| **v > 0.0).count() as f32 / self.data.len() as f32
    }
}

/// The largest 8-connected region of `m` with its holes filled.
fn largest_region(m: &Matte) -> Vec<bool> {
    let (w, h) = (m.w, m.h);
    let mut label = vec![0u32; w * h];
    let mut best = (0u32, 0usize);
    let mut next = 0u32;
    let mut stack = Vec::new();
    for i in 0..w * h {
        if label[i] != 0 || m.data[i] <= 0.0 {
            continue;
        }
        next += 1;
        let mut size = 0usize;
        label[i] = next;
        stack.push(i);
        while let Some(j) = stack.pop() {
            size += 1;
            let (x, y) = ((j % w) as i64, (j / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if m.inside(nx, ny) {
                        let k = ny as usize * w + nx as usize;
                        if label[k] == 0 {
                            label[k] = next;
                            stack.push(k);
                        }
                    }
                }
            }
        }
        if size > best.1 {
            best = (next, size);
        }
    }
    let mut region: Vec<bool> = label.iter().map(|l| best.1 > 0 && *l == best.0).collect();
    // fill holes: whatever the border can't reach through the outside (4-connected) belongs to the region
    let mut outside = vec![false; w * h];
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        if (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && !region[i] && !outside[i] {
            outside[i] = true;
            stack.push(i);
        }
    }
    while let Some(j) = stack.pop() {
        let (x, y) = (j % w, j / w);
        let mut visit = |k: usize| {
            if !region[k] && !outside[k] {
                outside[k] = true;
                stack.push(k);
            }
        };
        if x > 0 {
            visit(j - 1);
        }
        if x + 1 < w {
            visit(j + 1);
        }
        if y > 0 {
            visit(j - w);
        }
        if y + 1 < h {
            visit(j + w);
        }
    }
    for i in 0..w * h {
        if !outside[i] {
            region[i] = true;
        }
    }
    region
}

/// Neighbours clockwise on screen (y down), starting west.
const DIRS: [(i64, i64); 8] = [(-1, 0), (-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1)];

/// The boundary pixels of `region` in order (Moore-neighbour tracing, clockwise on screen).
fn trace(region: &[bool], w: usize, h: usize) -> Vec<[f32; 2]> {
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && region[y as usize * w + x as usize];
    let Some(first) = region.iter().position(|r| *r) else { return Vec::new() };
    let s = ((first % w) as i64, (first / w) as i64);
    let mut out = vec![[s.0 as f32, s.1 as f32]];
    let (mut p, mut b) = (s, 0usize); // the west neighbour of the first pixel in raster order is outside
    let mut second: Option<(i64, i64)> = None;
    for _ in 0..4 * w * h + 8 {
        let mut moved = None;
        for k in 1..=8 {
            let d = (b + k) % 8;
            let q = (p.0 + DIRS[d].0, p.1 + DIRS[d].1);
            if at(q.0, q.1) {
                let prev = (p.0 + DIRS[(d + 7) % 8].0, p.1 + DIRS[(d + 7) % 8].1);
                let back = (prev.0 - q.0, prev.1 - q.1);
                let nb = DIRS.iter().position(|v| *v == back).unwrap_or(0);
                moved = Some((q, nb));
                break;
            }
        }
        let Some((q, nb)) = moved else { break }; // a single pixel
        if p == s && second == Some(q) {
            break;
        }
        if second.is_none() {
            second = Some(q);
        }
        // back at the start, the loop closes once the next step repeats the first one
        if q != s {
            out.push([q.0 as f32, q.1 as f32]);
        }
        p = q;
        b = nb;
    }
    out
}

/// Cyclic moving average over `2 * r + 1` points: takes the stair steps out of a pixel outline.
fn smooth(pts: &[[f32; 2]], r: usize) -> Vec<[f32; 2]> {
    let n = pts.len();
    if n < 3 || r == 0 {
        return pts.to_vec();
    }
    let k = (2 * r + 1) as f32;
    (0..n)
        .map(|i| {
            let mut a = [0f32; 2];
            for j in 0..=2 * r {
                let q = pts[(i + n + j - r) % n];
                a[0] += q[0];
                a[1] += q[1];
            }
            [a[0] / k, a[1] / k]
        })
        .collect()
}

/// `n` points equally spaced along the closed polygon `pts`, starting at its topmost (then leftmost) point.
fn resample(pts: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let m = pts.len();
    let start = (0..m).min_by(|a, b| pts[*a][1].total_cmp(&pts[*b][1]).then(pts[*a][0].total_cmp(&pts[*b][0]))).unwrap_or(0);
    let ring: Vec<[f32; 2]> = (0..=m).map(|i| pts[(start + i) % m]).collect();
    let mut cum = vec![0f32; ring.len()];
    for i in 1..ring.len() {
        cum[i] = cum[i - 1] + (ring[i][0] - ring[i - 1][0]).hypot(ring[i][1] - ring[i - 1][1]);
    }
    let total = cum[ring.len() - 1];
    if total <= 0.0 {
        return vec![ring[0]; n];
    }
    let mut out = Vec::with_capacity(n);
    let mut j = 1;
    for i in 0..n {
        let d = total * i as f32 / n as f32;
        while j < ring.len() - 1 && cum[j] < d {
            j += 1;
        }
        let seg = (cum[j] - cum[j - 1]).max(1e-6);
        let u = ((d - cum[j - 1]) / seg).clamp(0.0, 1.0);
        out.push([ring[j - 1][0] + (ring[j][0] - ring[j - 1][0]) * u, ring[j - 1][1] + (ring[j][1] - ring[j - 1][1]) * u]);
    }
    out
}

/// The outer edge of the matte's largest region (holes filled) as `n` points in segmented-image
/// pixels (matte pixels × [`Matte::scale`]), clockwise on screen from the topmost point. `None`
/// when the matte holds no subject.
pub fn contour(m: &Matte, n: usize) -> Option<Vec<[f32; 2]>> {
    if m.w == 0 || m.h == 0 || m.data.len() != m.w * m.h || n < 3 {
        return None;
    }
    let region = largest_region(m);
    let edge = trace(&region, m.w, m.h);
    if edge.len() < 3 {
        return None;
    }
    let r = (edge.len() / 200).clamp(1, 4);
    let poly = resample(&smooth(&edge, r), n);
    // pixel centres → image coordinates
    Some(poly.into_iter().map(|[x, y]| [(x + 0.5) * m.scale, (y + 0.5) * m.scale]).collect())
}

/// Whether `p` is inside the closed polygon (even-odd).
pub fn contains(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// Area-weighted centroid of a closed polygon (its vertex mean when degenerate).
fn centroid(poly: &[[f32; 2]]) -> [f32; 2] {
    let n = poly.len();
    let (mut a, mut cx, mut cy) = (0f32, 0f32, 0f32);
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let c = p[0] * q[1] - q[0] * p[1];
        a += c;
        cx += (p[0] + q[0]) * c;
        cy += (p[1] + q[1]) * c;
    }
    if a.abs() < 1e-6 {
        let k = n.max(1) as f32;
        return [poly.iter().map(|p| p[0]).sum::<f32>() / k, poly.iter().map(|p| p[1]).sum::<f32>() / k];
    }
    [cx / (3.0 * a), cy / (3.0 * a)]
}

/// Prompt points that carry the subject outlined by `poly` (image pixels of a `w` × `h` image) into
/// the next frame: up to five positive points inside it (its centroid and points between the
/// centroid and the outline) and negative points at the corners of its bounding box grown by a
/// fifth, where those fall outside it and inside the image.
pub fn prompts(poly: &[[f32; 2]], w: f32, h: f32) -> Vec<Point> {
    let mut out = Vec::new();
    if poly.len() < 3 || w <= 0.0 || h <= 0.0 {
        return out;
    }
    let norm = |p: [f32; 2], positive: bool| Point { x: (p[0] / w).clamp(0.0, 1.0), y: (p[1] / h).clamp(0.0, 1.0), positive };
    let c = centroid(poly);
    if contains(poly, c) {
        out.push(norm(c, true));
    }
    let n = poly.len();
    for k in 0..4 {
        let v = poly[k * n / 4];
        let q = [c[0] + (v[0] - c[0]) * 0.5, c[1] + (v[1] - c[1]) * 0.5];
        if contains(poly, q) {
            out.push(norm(q, true));
        }
    }
    if out.is_empty() {
        // a thin or hollow shape: the middle of its first edge, nudged inwards, still marks it
        let (a, b) = (poly[0], poly[1]);
        out.push(norm([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], true));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in poly {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let (gx, gy) = ((x1 - x0) * 0.2, (y1 - y0) * 0.2);
    for corner in [[x0 - gx, y0 - gy], [x1 + gx, y0 - gy], [x1 + gx, y1 + gy], [x0 - gx, y1 + gy]] {
        let inside_image = corner[0] >= 0.0 && corner[1] >= 0.0 && corner[0] < w && corner[1] < h;
        if inside_image && !contains(poly, corner) {
            out.push(norm(corner, false));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc(w: usize, h: usize, cx: f32, cy: f32, r: f32) -> Matte {
        let data = (0..w * h).map(|i| r - ((i % w) as f32 + 0.5 - cx).hypot((i / w) as f32 + 0.5 - cy)).collect();
        Matte { w, h, data, scale: 1.0 }
    }

    #[test]
    fn a_disc_outline_hugs_its_edge() {
        let m = disc(120, 90, 60.0, 45.0, 30.0);
        let poly = contour(&m, 64).unwrap();
        assert_eq!(poly.len(), 64);
        for p in &poly {
            let d = (p[0] - 60.0).hypot(p[1] - 45.0);
            assert!((d - 30.0).abs() < 2.0, "{p:?} is {d} from the centre");
        }
        // starts at the top, runs clockwise on screen (positive shoelace area with y down)
        assert!(poly.iter().all(|p| poly[0][1] <= p[1] + 1e-3));
        let area: f32 = (0..poly.len()).map(|i| poly[i][0] * poly[(i + 1) % 64][1] - poly[(i + 1) % 64][0] * poly[i][1]).sum();
        assert!(area > 0.0);
    }

    #[test]
    fn the_largest_subject_wins_and_holes_are_filled() {
        let mut m = disc(160, 100, 50.0, 50.0, 35.0);
        let small = disc(160, 100, 135.0, 50.0, 10.0);
        for (v, s) in m.data.iter_mut().zip(&small.data) {
            *v = v.max(*s);
        }
        // a hole in the big one
        let hole = disc(160, 100, 50.0, 50.0, 8.0);
        for (v, s) in m.data.iter_mut().zip(&hole.data) {
            if *s > 0.0 {
                *v = -1.0;
            }
        }
        let poly = contour(&m, 48).unwrap();
        assert!(poly.iter().all(|p| p[0] < 100.0), "the outline is the big disc's");
        assert!(contains(&poly, [50.0, 50.0]), "the hole is part of the subject");
    }

    #[test]
    fn scale_maps_the_outline_back_to_image_pixels() {
        let mut m = disc(100, 100, 50.0, 50.0, 20.0);
        let small = contour(&m, 32).unwrap();
        m.scale = 4.0;
        let big = contour(&m, 32).unwrap();
        for (a, b) in small.iter().zip(&big) {
            assert!((a[0] * 4.0 - b[0]).abs() < 1e-3 && (a[1] * 4.0 - b[1]).abs() < 1e-3);
        }
    }

    #[test]
    fn an_empty_matte_has_no_outline() {
        let m = Matte { w: 10, h: 10, data: vec![-1.0; 100], scale: 1.0 };
        assert!(contour(&m, 16).is_none());
    }

    #[test]
    fn prompts_mark_the_subject_inside_and_the_background_outside() {
        let poly = contour(&disc(200, 200, 100.0, 100.0, 40.0), 64).unwrap();
        let ps = prompts(&poly, 200.0, 200.0);
        assert!(ps.iter().any(|p| p.positive) && ps.iter().any(|p| !p.positive));
        for p in ps {
            assert_eq!(contains(&poly, [p.x * 200.0, p.y * 200.0]), p.positive, "{p:?}");
        }
    }
}
