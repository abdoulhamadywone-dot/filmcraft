use serde_json::json;

use crate::Session;
use crate::animations::{Category, REST, all, find, preview};
use filmcraft_geom::Vec2;
use filmcraft_project::{ClipId, ParamValue, TrackItem};
use filmcraft_time::Tick;

fn demo() -> (Session, Vec<ClipId>) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let q = s.active_sequence().unwrap();
    let clips: Vec<ClipId> = q.video_tracks[0].items.iter().map(|i| i.id).collect();
    (s, clips)
}

fn item(s: &Session, c: ClipId) -> TrackItem {
    s.active_sequence().unwrap().find_item(c).unwrap().1.clone()
}

fn frame(s: &Session) -> (f64, f64) {
    let q = s.active_sequence().unwrap();
    (f64::from(q.settings.width), f64::from(q.settings.height))
}

fn position(it: &TrackItem, t: Tick) -> Vec2 {
    match it.effect("motion").unwrap().param("position").unwrap().value_at(t) {
        ParamValue::Vec2(v) => v,
        other => panic!("position is {other:?}"),
    }
}

fn float(it: &TrackItem, effect: &str, param: &str, t: Tick) -> f64 {
    match it.effect(effect).unwrap().param(param).unwrap().value_at(t) {
        ParamValue::Float(v) => v,
        other => panic!("{effect}.{param} is {other:?}"),
    }
}

fn end(it: &TrackItem) -> Tick {
    it.source_in + Tick((it.duration.0 as f64 * it.speed.abs()).round() as i64)
}

/// A slide starts a frame width away from where the user placed the clip and settles exactly there, so a clip moved
/// off-centre keeps its place.
#[test]
fn a_slide_moves_the_clip_from_off_frame_to_where_it_already_was() {
    let (mut s, clips) = demo();
    let c = clips[0];
    let (w, _) = frame(&s);
    let placed = Vec2::new(w * 0.3, 200.0);
    s.edit_sequence("place", |q, _, _| {
        let (_, it) = q.find_item_mut(c).unwrap();
        it.effect_mut("motion").unwrap().params.get_mut("position").unwrap().value = ParamValue::Vec2(placed);
        Ok(())
    })
    .unwrap();
    let out = s.execute("animations.apply", json!({"animation": "in.slideLeft", "clips": [c.0], "duration": 0.5})).unwrap();
    assert_eq!(out["clips"], json!([c.0]));
    let it = item(&s, c);
    let start = position(&it, it.source_in);
    assert!(start.x < placed.x - w * 0.9 && (start.y - placed.y).abs() < 1e-6, "starts off the left edge: {start:?}");
    let late = position(&it, end(&it));
    assert!((late.x - placed.x).abs() < 1e-6 && (late.y - placed.y).abs() < 1e-6, "rests where it was placed: {late:?}");
}

/// An In and an Out on one clip both play, applying the In again replaces only its own keys, and undo takes one
/// application back whole.
#[test]
fn in_and_out_stack_and_each_application_is_one_undo() {
    let (mut s, clips) = demo();
    let c = clips[0];
    s.execute("animations.apply", json!({"animation": "in.fade", "clips": [c.0]})).unwrap();
    s.execute("animations.apply", json!({"animation": "out.fade", "clips": [c.0]})).unwrap();
    let it = item(&s, c);
    let mid = Tick((it.source_in.0 + end(&it).0) / 2);
    assert!(float(&it, "opacity", "opacity", it.source_in) < 1.0, "invisible at the start");
    assert!(float(&it, "opacity", "opacity", end(&it)) < 1.0, "invisible at the end");
    assert!(float(&it, "opacity", "opacity", mid) > 99.0, "fully there in between");
    let keys = it.effect("opacity").unwrap().param("opacity").unwrap().keyframes.len();
    s.execute("animations.apply", json!({"animation": "in.fade", "clips": [c.0]})).unwrap();
    assert_eq!(item(&s, c).effect("opacity").unwrap().param("opacity").unwrap().keyframes.len(), keys, "re-applying replaces");
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    let it = item(&s, c);
    assert!(float(&it, "opacity", "opacity", end(&it)) > 99.0, "the Out is undone");
    assert!(float(&it, "opacity", "opacity", it.source_in) < 1.0, "the In is still there");
}

/// A Blur animation adds the blur effect when the clip has none.
#[test]
fn a_blur_animation_adds_a_blur_that_clears_at_rest() {
    let (mut s, clips) = demo();
    let c = clips[0];
    assert!(item(&s, c).effect("gaussian_blur").is_none());
    s.execute("animations.apply", json!({"animation": "Blur In", "clips": [c.0]})).unwrap();
    let it = item(&s, c);
    assert!(float(&it, "gaussian_blur", "blurriness", it.source_in) > 0.0);
    assert!(float(&it, "gaussian_blur", "blurriness", end(&it)).abs() < 1e-6);
}

/// A transition sends the clip before the cut away and brings the selected one in.
#[test]
fn a_transition_animates_both_sides_of_the_cut() {
    let (mut s, clips) = demo();
    assert!(clips.len() >= 2, "the demo has a cut");
    let (a, b) = (clips[0], clips[1]);
    let (w, _) = frame(&s);
    let out = s.execute("animations.apply", json!({"animation": "transition.slideLeft", "clips": [b.0]})).unwrap();
    assert_eq!(out["clips"].as_array().unwrap().len(), 2);
    let (ia, ib) = (item(&s, a), item(&s, b));
    let rest_a = position(&ia, ia.source_in).x;
    assert!(position(&ia, end(&ia)).x < rest_a - w * 0.9, "the first clip leaves to the left");
    assert!(position(&ib, ib.source_in).x > position(&ib, end(&ib)).x + w * 0.9, "the next comes from the right");
}

/// The panel's previews follow the same curves: every In starts away from rest and ends on it, and its Out ends
/// where the In started.
#[test]
fn previews_of_ins_settle_and_outs_mirror_them() {
    for a in all().iter().filter(|a| a.category == Category::In) {
        let (first, _) = preview(a, 0.0);
        let (settled, _) = preview(a, 0.99);
        assert_ne!(first, REST, "{} moves", a.id);
        assert!((settled.opacity - 1.0).abs() < 1e-6 && (settled.scale - 1.0).abs() < 1e-6, "{} settles", a.id);
        let out = find(&a.id.replacen("in.", "out.", 1)).unwrap();
        let (gone, _) = preview(&out, 0.99);
        assert!((gone.opacity - first.opacity).abs() < 1e-6 && (gone.dx - first.dx).abs() < 1e-6, "{} mirrors", out.id);
    }
}

#[test]
fn unknown_animations_and_no_selection_are_refused() {
    let (mut s, clips) = demo();
    assert!(s.execute("animations.apply", json!({"animation": "nope", "clips": [clips[0].0]})).is_err());
    assert!(s.execute("animations.apply", json!({"animation": "in.fade", "clips": []})).is_err());
}
