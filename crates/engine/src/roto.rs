//! AI subject masks: `roto.subjectMask` and `roto.removeBackground`.
//!
//! A click (or the frame's centre) marks the subject on the clip's frame at the playhead. A
//! background job segments that frame with MobileSAM (`filmcraft-segment`), then every frame
//! forward to the clip's end and backward to its start, each prompted with points taken from the
//! previous frame's outline, and writes each outline as a Mask Path keyframe of a new Opacity mask
//! (the tracker's delivery, [`crate::masks::poll`]: one undo step for the whole job). The result is
//! an ordinary mask: its vertices, feather, expansion and keyframes stay editable, and inverting
//! it keeps the background instead of the subject. Removing the background is the same mask,
//! prompted at the frame's centre unless a point is given. Without a point, a selected mask of the
//! clip (drawn roughly around the subject) marks it by its centre.
//!
//! The model (41 MB) is not bundled: the first run downloads it after the caller says so
//! (`download: true`; the UI asks first). Feature `subject-mask` builds the model in; without it
//! the commands say so.

use serde_json::{Value, json};

use crate::commands::{CommandSpec, bad, has_seq};
use crate::{Result, Session};

fn spec(id: &'static str, label: &'static str, params: &'static str, run: fn(&mut Session, &Value) -> Result<Value>, journal: bool) -> CommandSpec {
    CommandSpec { id, label, menu: &[], shortcut: None, params, enabled: has_seq, run, journal, named: crate::commands::NamedKeys::NONE }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        spec(
            "roto.subjectMask",
            "AI Subject Mask",
            r#"{"clip":id?,"point":[x,y]?,"background":[[x,y]]?,"direction":"both"|"forward"|"backward"?,"step":frames?,"feather":px?,"inverted":bool?,"download":bool?,"wait":bool?}"#,
            subject_mask,
            true,
        ),
        spec(
            "roto.removeBackground",
            "Remove Background",
            r#"{"clip":id?,"point":[x,y]?,"direction":"both"|"forward"|"backward"?,"step":frames?,"feather":px?,"download":bool?,"wait":bool?}"#,
            remove_background,
            true,
        ),
        spec("roto.status", "AI Subject Mask Status", "{}", status, false),
    ]
}

fn model_dir() -> Option<std::path::PathBuf> {
    crate::transcript::models_dir().map(|d| d.join(filmcraft_segment::MODEL_DIR))
}

fn installed() -> bool {
    model_dir().is_some_and(|d| std::fs::metadata(d.join(filmcraft_segment::MODEL_FILE)).is_ok_and(|m| m.len() == filmcraft_segment::MODEL_SIZE))
}

fn status(_s: &mut Session, _p: &Value) -> Result<Value> {
    Ok(json!({
        "available": cfg!(feature = "subject-mask"),
        "installed": installed(),
        "model": "MobileSAM (Apache-2.0)",
        "downloadBytes": filmcraft_segment::MODEL_SIZE,
    }))
}

fn remove_background(s: &mut Session, p: &Value) -> Result<Value> {
    let mut p = p.clone();
    if let Some(o) = p.as_object_mut() {
        o.insert("inverted".into(), json!(false));
        o.entry("feather").or_insert(json!(1.5));
    }
    run(s, &p, "roto.removeBackground", "AI Background Removal")
}

fn subject_mask(s: &mut Session, p: &Value) -> Result<Value> {
    run(s, p, "roto.subjectMask", "AI Subject")
}

fn run(s: &mut Session, p: &Value, cmd: &'static str, name: &str) -> Result<Value> {
    #[cfg(feature = "subject-mask")]
    {
        job::run(s, p, cmd, name)
    }
    #[cfg(not(feature = "subject-mask"))]
    {
        let _ = (s, p, name);
        Err(bad(cmd, "AI subject masks are not part of this build"))
    }
}

/// The segmentation job (feature `subject-mask`).
#[cfg(feature = "subject-mask")]
mod job {
    use super::{Result, Session, Value, bad, installed, json, model_dir};
    use crate::EngineError;
    use crate::commands::bool_p;
    use crate::commands::{f64_p, str_p, u64_p};
    use crate::masks::MaskSel;
    use filmcraft_project::MaskPath;
    use filmcraft_project::{Mask, MaskVertex, ParamValue};
    use filmcraft_time::Tick;
    use std::sync::{Arc, Mutex};

    fn xy(v: &Value) -> Option<[f64; 2]> {
        let a = v.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
    }

    /// Outline vertices: enough for hands and hair strands at 1080p, few enough to edit by hand.
    const VERTICES: usize = 96;
    /// The model's input is 1024 pixels on the longer side; frames are decoded at that size.
    const SEGMENT_SIDE: f64 = 1024.0;
    /// A frame whose outline grows or shrinks past these factors from the previous one is treated as
    /// a lost subject: the previous outline is kept for it.
    const AREA_JUMP: (f64, f64) = (0.3, 3.5);
    /// Consecutive lost frames before the job stops.
    const MAX_LOST: usize = 12;

    pub(super) fn run(s: &mut Session, p: &Value, cmd: &'static str, name: &str) -> Result<Value> {
        let download = bool_p(p, "download").unwrap_or(false);
        if !installed() && !download {
            return Err(bad(
                cmd,
                format!(
                    "the AI model ({} MB, MobileSAM, Apache-2.0) is downloaded on first use: pass \"download\": true",
                    filmcraft_segment::MODEL_SIZE / 1_000_000
                ),
            ));
        }
        let clip = crate::masks::target_clip(s, p)?;
        let seq_id = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
        let seq = s.active_sequence().ok_or(EngineError::NoSequence)?;
        let (_, it) = seq.find_item(clip).ok_or_else(|| bad(cmd, "no such clip"))?;
        let it = it.clone();
        let size = filmcraft_render::source_size(&s.project, it.item).ok_or_else(|| bad(cmd, "the clip has no picture"))?;
        let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
        let point = match p.get("point") {
            Some(v) => xy(v).filter(|q| q.iter().all(|c| c.is_finite())).ok_or_else(|| bad(cmd, "`point` is [x, y] in clip pixels"))?,
            // a mask drawn roughly around the subject and selected marks it; else the frame's centre
            None => s
                .state
                .selected_mask
                .filter(|m| m.clip == clip)
                .and_then(|m| it.effects.get(m.effect)?.masks.get(m.mask))
                .map(|m| {
                    let t = it.source_time_at(s.playhead().clamp(it.start, it.end() - Tick(1)));
                    let (a, b) = m.path_at(t).bounds();
                    [(a.x + b.x) / 2.0, (a.y + b.y) / 2.0]
                })
                .unwrap_or([w / 2.0, h / 2.0]),
        };
        if point[0] < 0.0 || point[1] < 0.0 || point[0] > w || point[1] > h {
            return Err(bad(cmd, "`point` is outside the clip's picture"));
        }
        let background: Vec<[f64; 2]> = p.get("background").and_then(Value::as_array).map(|a| a.iter().filter_map(xy).collect()).unwrap_or_default();
        let (both, backward_only) = match str_p(p, "direction").unwrap_or("both") {
            "both" => (true, false),
            "forward" => (false, false),
            "backward" => (false, true),
            d => return Err(bad(cmd, format!("direction `{d}`: both, forward or backward"))),
        };
        let step = u64_p(p, "step").unwrap_or(1).clamp(1, 30) as i64;
        let feather = f64_p(p, "feather").unwrap_or(2.0);
        if !feather.is_finite() || feather < 0.0 {
            return Err(bad(cmd, "`feather` is pixels ≥ 0"));
        }
        let inverted = bool_p(p, "inverted").unwrap_or(false);
        let src = s.source(it.item).ok_or_else(|| EngineError::Other("the clip has no media to segment".into()))?;

        // the frames: media time of the playhead, then every `step`th frame each way to the clip's ends
        let fd = s.project.item_rate(it.item).frame_duration();
        let fd = Tick(fd.0.max(1));
        let ph = crate::commands::time_p(s, p, "").unwrap_or(s.playhead());
        let mt0 = it.source_time_at(ph.clamp(it.start, it.end() - Tick(1)));
        let (a, b) = (it.source_time_at(it.start), it.source_time_at(it.end() - Tick(1)));
        let (lo, hi) = (a.min(b), a.max(b));
        let mut forward = Vec::new();
        let mut backward = Vec::new();
        if !backward_only {
            let mut t = mt0;
            while t <= hi {
                forward.push(t);
                t += Tick(fd.0 * step);
            }
        }
        if both || backward_only {
            let mut t = mt0 - Tick(fd.0 * step);
            if backward_only {
                t = mt0;
            }
            while t >= lo {
                backward.push(t);
                t -= Tick(fd.0 * step);
            }
        }
        let total = forward.len() + backward.len();

        // the mask, a small ellipse at the click until the first frame's outline arrives
        let label = name.to_string();
        let placeholder = MaskPath::ellipse(filmcraft_geom::Vec2::new(point[0], point[1]), filmcraft_geom::Vec2::new(w.min(h) * 0.05, w.min(h) * 0.05));
        let (ei, mi) = s.edit(name, move |pr, st| {
            let q = pr.sequence_mut(seq_id).ok_or(EngineError::NoSequence)?;
            let (_, it) = q.find_item_mut(clip).ok_or(filmcraft_edit::EditError::NoItem(clip))?;
            let ei = it.effects.iter().position(|e| e.effect == "opacity").ok_or_else(|| bad(cmd, "the clip has no Opacity effect"))?;
            let mut m = Mask::new(label, placeholder);
            m.feather = filmcraft_project::Param::new(ParamValue::Float(feather));
            m.inverted = inverted;
            it.effects[ei].masks.push(m);
            let mi = it.effects[ei].masks.len() - 1;
            st.selected_mask = Some(MaskSel { clip, effect: ei, mask: mi });
            st.selected_effect = None;
            Ok((ei, mi))
        })?;

        let id = s.next_job_id();
        let job = crate::Job::new(id, format!("{name} ({total} frames)"), crate::JobKind::Other);
        job.progress.total.store(total as u64, std::sync::atomic::Ordering::Relaxed);
        let keys: Arc<Mutex<Vec<(Tick, MaskPath)>>> = Arc::default();
        let (prog, res, out) = (job.progress.clone(), job.result.clone(), keys.clone());
        let first_points = {
            let mut v = vec![filmcraft_segment::Point { x: (point[0] / w) as f32, y: (point[1] / h) as f32, positive: true }];
            v.extend(background.iter().map(|q| filmcraft_segment::Point { x: (q[0] / w) as f32, y: (q[1] / h) as f32, positive: false }));
            v
        };
        let plan = Plan { src, size: (w, h), scale: (SEGMENT_SIDE / w.max(h)).min(1.0) as f32, first: first_points, forward, backward };
        let work = move || {
            use std::sync::atomic::Ordering;
            let t0 = web_time::Instant::now();
            let r = segment_job(&plan, &prog, &out);
            let done = prog.done.load(Ordering::Relaxed);
            let secs = t0.elapsed().as_secs_f64();
            *lock(&prog.status) = match &r {
                Ok(()) => format!("Segmented {done} frame(s) in {secs:.0}s"),
                Err(e) => format!("{e} ({done} frame(s) segmented)"),
            };
            let report = match r {
                Err(e) if e != "stopped" => Err(e),
                _ => Ok(filmcraft_export::Report {
                    path: String::new(),
                    frames: done,
                    seconds: secs,
                    bytes: 0,
                    render_fps: done as f64 / secs.max(1e-6),
                    ..Default::default()
                }),
            };
            prog.finished.store(true, Ordering::Relaxed);
            *lock(&res) = Some(report);
        };
        let work = crate::export_tools::guard_job(job.progress.clone(), job.result.clone(), work);
        s.jobs.push(job);
        crate::masks::push_pending(s, id, MaskSel { clip, effect: ei, mask: mi }, seq_id, keys);
        if bool_p(p, "wait").unwrap_or(false) || cfg!(target_arch = "wasm32") {
            work();
            crate::masks::poll(s);
        } else {
            std::thread::Builder::new().name("filmcraft-subject-mask".into()).spawn(work).map_err(|e| EngineError::Other(e.to_string()))?;
        }
        let st = s.jobs.iter().find(|j| j.id == id).map(crate::Job::to_json).unwrap_or(Value::Null);
        Ok(json!({"job": id, "clip": clip.0, "effect": ei, "mask": mi, "frames": total, "status": st}))
    }

    /// What a segmentation job works through.
    struct Plan {
        src: filmcraft_media::SharedSource,
        /// The clip's picture size in pixels.
        size: (f64, f64),
        /// Decode scale: the longer side at the model's input size.
        scale: f32,
        /// The prompt of the clicked frame.
        first: Vec<filmcraft_segment::Point>,
        /// Media times from the clicked frame to the clip's end, then from just before it to its start.
        forward: Vec<Tick>,
        backward: Vec<Tick>,
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn polygon_area(poly: &[[f32; 2]]) -> f64 {
        let n = poly.len();
        (0..n).map(|i| poly[i][0] as f64 * poly[(i + 1) % n][1] as f64 - poly[(i + 1) % n][0] as f64 * poly[i][1] as f64).sum::<f64>().abs() / 2.0
    }

    fn to_path(poly: &[[f32; 2]], k: f64) -> MaskPath {
        MaskPath { vertices: poly.iter().map(|q| MaskVertex::corner(filmcraft_geom::Vec2::new(q[0] as f64 * k, q[1] as f64 * k))).collect(), closed: true }
    }

    fn segment_job(plan: &Plan, prog: &filmcraft_export::Progress, out: &Mutex<Vec<(Tick, MaskPath)>>) -> std::result::Result<(), String> {
        use std::sync::atomic::Ordering;
        let Plan { src, size, scale, first, forward, backward } = plan;
        let (size, scale) = (*size, *scale);
        let dir = model_dir().ok_or("no data directory for the AI model")?;
        if !installed() {
            *lock(&prog.status) = "Downloading the AI model…".into();
            let file = filmcraft_tts::catalog::ModelFile {
                name: filmcraft_segment::MODEL_FILE,
                url: filmcraft_segment::MODEL_URL,
                sha256: filmcraft_segment::MODEL_SHA256,
                size: filmcraft_segment::MODEL_SIZE,
            };
            let mut progress = |done: u64, total: u64, _: &str| {
                *lock(&prog.status) = format!("Downloading the AI model: {} of {} MB", done / 1_000_000, total.max(1) / 1_000_000);
                !prog.cancel.load(Ordering::Relaxed)
            };
            filmcraft_tts::download::download_files(&dir, &[file], &mut progress).map_err(|e| e.to_string())?;
        }
        *lock(&prog.status) = "Loading the AI model…".into();
        let seg = filmcraft_segment::sam::Segmenter::load(&dir.join(filmcraft_segment::MODEL_FILE)).map_err(|e| e.to_string())?;
        let mut done = 0u64;
        let total = forward.len() + backward.len();
        // each pass starts from the clicked frame's points and outline
        let mut first_outline: Option<(Vec<[f32; 2]>, f32, f32)> = None;
        for (pass, times) in [forward, backward].into_iter().enumerate() {
            let mut prev: Option<(Vec<[f32; 2]>, f32, f32)> = if pass == 0 { None } else { first_outline.clone() };
            let mut lost = 0usize;
            for &t in times {
                if prog.cancel.load(Ordering::Relaxed) {
                    return Err("stopped".into());
                }
                let f = src.video_frame(filmcraft_media::FrameRequest { time: t, scale }).map_err(|e| format!("can't decode the clip: {e}"))?;
                let (fw, fh) = (f.width as usize, f.height as usize);
                // the previous outline in this frame's pixels: it prompts the model and picks among its proposals
                let guide: Option<Vec<[f32; 2]>> = prev.as_ref().map(|(poly, pw, ph)| {
                    let k = (fw as f32 / pw, fh as f32 / ph);
                    poly.iter().map(|q| [q[0] * k.0, q[1] * k.1]).collect()
                });
                let points = match &guide {
                    Some(g) => filmcraft_segment::prompts(g, fw as f32, fh as f32),
                    None => first.to_vec(),
                };
                let matte = seg.segment_like(&f.to_rgba8(), fw, fh, &points, guide.as_deref()).map_err(|e| e.to_string())?;
                let outline = filmcraft_segment::contour(&matte, VERTICES);
                let keep = match (&outline, &prev) {
                    (Some(o), Some((po, pw, ph))) => {
                        let k = (fw as f64 / *pw as f64) * (fh as f64 / *ph as f64);
                        let ratio = polygon_area(o) / (polygon_area(po) * k).max(1e-6);
                        (AREA_JUMP.0..=AREA_JUMP.1).contains(&ratio)
                    }
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                let poly = match (keep, outline, &prev) {
                    (true, Some(o), _) => {
                        lost = 0;
                        o
                    }
                    (_, _, Some((po, pw, ph))) => {
                        lost += 1;
                        if lost > MAX_LOST {
                            return Err(format!("lost the subject after {done} frame(s)"));
                        }
                        let k = (fw as f32 / pw, fh as f32 / ph);
                        po.iter().map(|q| [q[0] * k.0, q[1] * k.1]).collect()
                    }
                    _ => return Err("no subject found where you clicked".into()),
                };
                // frame pixels → clip pixels
                lock(out).push((t, to_path(&poly, size.0 / fw.max(1) as f64)));
                if first_outline.is_none() {
                    first_outline = Some((poly.clone(), fw as f32, fh as f32));
                }
                prev = Some((poly, fw as f32, fh as f32));
                done += 1;
                prog.done.store(done, Ordering::Relaxed);
                *lock(&prog.status) = format!("Frame {done} of {total}");
            }
        }
        Ok(())
    }
}
