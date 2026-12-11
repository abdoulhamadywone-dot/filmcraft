use serde_json::json;

use crate::Session;
use filmcraft_project::ClipId;
use filmcraft_time::Tick;

/// A 320×240 24 fps clip of an orange disc of radius 50 gliding right over a dark blue background.
struct Ball {
    info: filmcraft_media::MediaInfo,
}

fn centre(k: f64) -> (f64, f64) {
    (100.0 + 5.0 * k, 120.0)
}

impl filmcraft_media::MediaSource for Ball {
    fn info(&self) -> &filmcraft_media::MediaInfo {
        &self.info
    }
    fn video_frame(&self, req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<std::sync::Arc<filmcraft_frame::VideoFrame>> {
        let k = filmcraft_time::FrameRate::FPS_24.frame_at(req.time) as f64;
        let (cx, cy) = centre(k);
        let (w, h) = (320usize, 240usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let inside = (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy) < 50.0;
                px[(y * w + x) * 4..][..4].copy_from_slice(&if inside { [235, 120, 30, 255] } else { [20, 30, 60, 255] });
            }
        }
        Ok(std::sync::Arc::new(filmcraft_frame::VideoFrame::rgba8(w as u32, h as u32, px)))
    }
    fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
        Ok(filmcraft_frame::AudioBuffer::silence(sample_rate, 2, frames))
    }
}

fn session(frames: i64) -> (Session, ClipId) {
    use filmcraft_media::MediaSource;
    let rate = filmcraft_time::FrameRate::FPS_24;
    let g = filmcraft_media::generators::GeneratorSource::new(
        filmcraft_media::Generator::ColorMatte { color: [0.5, 0.5, 0.5, 1.0] },
        320,
        240,
        rate,
        rate.tick_of(frames),
    );
    let info = g.info().clone();
    let mut p = filmcraft_project::Project::new("roto");
    let item = p.add_item(
        "ball",
        filmcraft_project::Label::Iris,
        filmcraft_project::ItemKind::Media(Box::new(filmcraft_project::MediaClip {
            media: filmcraft_project::MediaRef::Generator(g.generator.clone()),
            info: info.clone(),
            interpret: Default::default(),
            mark_in: None,
            mark_out: None,
            markers: vec![],
            offline: false,
            proxy: None,
            proxy_made_from: None,
            identity: None,
            last_read: None,
        })),
        None,
    );
    let seq = p.new_sequence("s", filmcraft_project::SequenceSettings { width: 320, height: 240, frame_rate: rate, ..Default::default() }, 1, 0, None);
    let ti = p
        .make_track_item(item, filmcraft_project::TrackKind::Video, Tick::ZERO, filmcraft_time::TimeRange::new(Tick::ZERO, rate.tick_of(frames)), rate)
        .unwrap();
    let clip = ti.id;
    p.sequence_mut(seq).unwrap().video_tracks[0].items.push(ti);
    let mut s = Session { project: std::sync::Arc::new(p), ..Default::default() };
    s.state.active_sequence = Some(seq);
    s.state.selection = vec![clip];
    s.media.insert(item, std::sync::Arc::new(Ball { info }));
    (s, clip)
}

#[test]
fn without_the_model_nothing_changes_until_the_download_is_allowed() {
    let (mut s, _) = session(4);
    if s.execute("roto.status", json!({})).unwrap()["installed"] == true {
        return;
    }
    let before = s.execute("masks.list", json!({})).unwrap();
    let e = s.execute("roto.subjectMask", json!({})).unwrap_err().to_string();
    assert!(e.contains("download") || e.contains("not part of this build"), "{e}");
    assert_eq!(s.execute("masks.list", json!({})).unwrap(), before, "no mask was added");
}

/// Runs where the model is installed (point `FILMCRAFT_DATA_DIR` at a data folder whose
/// `models/mobile-sam` holds it): the outline follows the disc both ways from the clicked frame.
#[cfg(feature = "subject-mask")]
#[test]
fn the_subject_mask_follows_a_moving_subject_both_ways() {
    let (mut s, _) = session(16);
    if s.execute("roto.status", json!({})).unwrap()["installed"] != true {
        return;
    }
    let rate = filmcraft_time::FrameRate::FPS_24;
    s.set_playhead(rate.tick_of(8));
    let (cx, cy) = centre(8.0);
    let r = s.execute("roto.subjectMask", json!({"point": [cx, cy], "wait": true})).unwrap();
    assert_eq!(r["frames"], 16, "{r}");
    let l = s.execute("masks.list", json!({})).unwrap();
    assert_eq!(l["masks"][0]["pathKeyframes"].as_array().unwrap().len(), 16, "{l}");
    for f in [0i64, 8, 15] {
        let m = s.execute("masks.list", json!({"time": rate.tick_of(f).0})).unwrap();
        let path = crate::masks::path_from_json(&m["masks"][0]["path"]).unwrap();
        let (cx, cy) = centre(f as f64);
        for v in &path.vertices {
            let d = (v.p.x - cx).hypot(v.p.y - cy);
            assert!((d - 50.0).abs() < 6.0, "frame {f}: a vertex {d:.1} px from the centre");
        }
    }
    let h = s.execute("history.list", json!({})).unwrap();
    let undo: Vec<&str> = h["undo"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
    assert!(undo.len() <= 3, "the mask and its keyframes are a couple of undo steps: {undo:?}");
}
