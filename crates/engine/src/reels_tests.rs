//! Reels (`reels.new`): a one-click short-form sequence whose placed media fills the frame.

use filmcraft_project::TrackItem;
use serde_json::json;

use crate::Session;
use crate::media_test_util::tmp_dir;

/// A 16:9 still, the shape of a landscape phone or camera shot.
fn landscape_png(name: &str) -> String {
    let path = tmp_dir(name).join("wide.png");
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 120, 200, 255])).save(&path).unwrap();
    path.to_string_lossy().into_owned()
}

fn first_video_clip(s: &Session) -> TrackItem {
    s.active_sequence().unwrap().video_tracks.iter().flat_map(|t| t.items.iter()).next().unwrap().clone()
}

fn scale(it: &TrackItem) -> f64 {
    it.effect("motion").unwrap().param("scale").unwrap().value.as_f64().unwrap() / 100.0
}

/// A landscape picture in a vertical reel covers the whole frame (cropping its sides), where the fit the
/// preference's Set to Frame Size gives leaves bars above and below.
#[test]
fn a_landscape_clip_fills_a_vertical_reel() {
    let mut s = Session::default();
    let png = landscape_png("reels_fill");
    let r = s.execute("reels.new", json!({"format": "tiktok", "paths": [png]})).unwrap();
    assert!(r["clips"].as_array().is_some_and(|c| !c.is_empty()), "{r}");
    let q = s.active_sequence().unwrap();
    let (w, h) = (f64::from(q.settings.width), f64::from(q.settings.height));
    assert!(h > w, "a vertical frame: {w}x{h}");
    let filled = scale(&first_video_clip(&s));
    assert!(64.0 * filled >= w && 36.0 * filled >= h, "covers the frame: {filled}");
    assert!(64.0 * filled > w, "the sides overflow and are cropped: {filled}");

    // the same picture in an ordinary sequence follows the preference instead
    s.prefs.media.default_media_scaling = "setToFrameSize".into();
    s.execute("file.newSequence", json!({"width": w, "height": h})).unwrap();
    let item = r["items"][0].as_u64().unwrap();
    s.execute("timeline.place", json!({"item": item, "time": 0})).unwrap();
    let fitted = scale(&first_video_clip(&s));
    assert!(fitted < filled && 36.0 * fitted < h, "fit leaves bars: {fitted} vs {filled}");
}

/// The whole reel, media and all, is one undo step.
#[test]
fn one_undo_takes_a_reel_back() {
    let mut s = Session::default();
    let png = landscape_png("reels_undo");
    let before = s.project.sequences().count();
    s.execute("reels.new", json!({"format": "square", "paths": [png]})).unwrap();
    assert!(s.project.sequences().count() > before);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.project.sequences().count(), before);
}

#[test]
fn an_unknown_format_is_refused() {
    let mut s = Session::default();
    let e = s.execute("reels.new", json!({"format": "billboard"})).unwrap_err().to_string();
    assert!(e.contains("tiktok"), "names the formats: {e}");
}
