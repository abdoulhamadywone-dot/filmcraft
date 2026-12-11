//! Animations (Diagnostic Studio): one-click motion presets for clips, titles and stills, in four families.
//!
//! - **In** animates a clip's first moments into its resting state (Fade In, Slide In, Pop In…), **Out** its last
//!   moments away from it (each one the mirror of an In), **Emphasis** moves it while it rests (a pulse, a slow zoom),
//!   and a **Transition** pairs an Out on the clip before a cut with an In on the clip after it.
//! - Every animation is relative: it moves a clip from wherever its Motion and Opacity already put it, so a clip
//!   scaled to fill a reel, or a title placed in a corner, keeps its place and size at rest. Slides travel one frame
//!   width or height of the sequence; Blur adds a Gaussian Blur when the clip has none.
//! - The result is ordinary keyframes on Motion (Position, Scale, Rotation), Opacity and Gaussian Blur, which stay
//!   editable in Effect Controls; applying again replaces the keyframes the animation's own time span held, and the
//!   whole application is one undo step.
//!
//! Commands: `animations.list`, `animations.apply`.

use filmcraft_geom::Vec2;
use filmcraft_project::{ClipId, EffectInstance, Interpolation, Keyframe, Param, ParamValue, TrackItem, TrackKind};
use filmcraft_time::{TICKS_PER_SECOND, Tick};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, always, bad, clips_p, f64_p, has_seq, str_p};
use crate::{EngineError, Result, Session};

/// The family of an animation, which also says where on the clip it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    In,
    Out,
    Emphasis,
    Transition,
}

impl Category {
    pub const ALL: [Category; 4] = [Category::In, Category::Out, Category::Emphasis, Category::Transition];

    pub fn id(self) -> &'static str {
        match self {
            Category::In => "in",
            Category::Out => "out",
            Category::Emphasis => "emphasis",
            Category::Transition => "transition",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::In => "In",
            Category::Out => "Out",
            Category::Emphasis => "Emphasis",
            Category::Transition => "Transitions",
        }
    }
}

/// How far a clip is from its resting state: offsets in frame widths and heights, a scale and an opacity factor, a
/// rotation in degrees and a blur in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub blur: f64,
}

/// The clip as Motion and Opacity leave it.
pub const REST: Pose = Pose { dx: 0.0, dy: 0.0, scale: 1.0, rotation: 0.0, opacity: 1.0, blur: 0.0 };

/// The speed curve of the move that leaves a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ease {
    Linear,
    /// Slows down into the next key.
    Out,
    /// Starts slowly from this key.
    In,
    /// Both.
    InOut,
}

impl Ease {
    fn reversed(self) -> Ease {
        match self {
            Ease::Out => Ease::In,
            Ease::In => Ease::Out,
            other => other,
        }
    }
}

/// A pose at `u` (0 to 1) of the animation's span, and the ease of the move that leaves it.
#[derive(Clone, Copy, Debug)]
struct Key {
    u: f64,
    pose: Pose,
    ease: Ease,
}

fn key(u: f64, pose: Pose, ease: Ease) -> Key {
    Key { u, pose, ease }
}

/// Where an animation's keys land on a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Placement {
    /// From the clip's first frame.
    Head,
    /// Up to the clip's last frame.
    Tail,
    /// Over the whole clip.
    Stretch,
    /// Again and again, one cycle per animation length, over the whole clip.
    Repeat,
}

/// One animation of the panel.
#[derive(Clone, Debug)]
pub struct Animation {
    pub id: String,
    pub name: String,
    pub category: Category,
    pub description: String,
    /// The default length, in seconds: of the move, of one cycle of a repeating emphasis, of each side of a transition.
    pub seconds: f64,
    keys: Vec<Key>,
    /// A transition's Out on the clip before the cut (its `keys` are the In on the clip after it).
    out_keys: Vec<Key>,
    placement: Placement,
}

/// The keys of an In played backwards: the matching Out.
fn mirrored(keys: &[Key]) -> Vec<Key> {
    let n = keys.len();
    (0..n)
        .map(|i| {
            let k = keys[n - 1 - i];
            // the move leaving the i-th reversed key is the original move arriving at it, run backwards
            let ease = if i + 1 < n { keys[n - 2 - i].ease.reversed() } else { Ease::Linear };
            Key { u: 1.0 - k.u, pose: k.pose, ease }
        })
        .collect()
}

fn pose(f: impl FnOnce(&mut Pose)) -> Pose {
    let mut p = REST;
    f(&mut p);
    p
}

/// The In animations, each as (id, name, description, seconds, keys); the Outs mirror them.
fn entrances() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static str, f64, Vec<Key>)> {
    use Ease::*;
    let hidden = pose(|p| p.opacity = 0.0);
    vec![
        ("fade", "Fade In", "Fade Out", "Opacity rises from nothing", "Opacity sinks to nothing", 0.6, vec![key(0.0, hidden, Linear), key(1.0, REST, Linear)]),
        (
            "slideLeft",
            "Slide In from Left",
            "Slide Out to Left",
            "Travels in from beyond the left edge",
            "Travels out beyond the left edge",
            0.6,
            vec![key(0.0, pose(|p| p.dx = -1.0), Out), key(1.0, REST, Linear)],
        ),
        (
            "slideRight",
            "Slide In from Right",
            "Slide Out to Right",
            "Travels in from beyond the right edge",
            "Travels out beyond the right edge",
            0.6,
            vec![key(0.0, pose(|p| p.dx = 1.0), Out), key(1.0, REST, Linear)],
        ),
        (
            "slideTop",
            "Slide In from Top",
            "Slide Out to Top",
            "Travels down from above the frame",
            "Travels up out of the frame",
            0.6,
            vec![key(0.0, pose(|p| p.dy = -1.0), Out), key(1.0, REST, Linear)],
        ),
        (
            "slideBottom",
            "Slide In from Bottom",
            "Slide Out to Bottom",
            "Travels up from below the frame",
            "Travels down out of the frame",
            0.6,
            vec![key(0.0, pose(|p| p.dy = 1.0), Out), key(1.0, REST, Linear)],
        ),
        (
            "pop",
            "Pop In",
            "Pop Out",
            "Grows from a point past its size and settles",
            "Swells a little, then shrinks to a point",
            0.5,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.scale = 0.0;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(0.65, pose(|p| p.scale = 1.12), InOut),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "zoom",
            "Zoom In",
            "Zoom Out",
            "Comes down from a close-up while it fades in",
            "Rushes towards the viewer while it fades out",
            0.6,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.scale = 2.5;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "grow",
            "Grow In",
            "Shrink Out",
            "Grows from small while it fades in",
            "Shrinks while it fades out",
            0.6,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.scale = 0.6;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "spin",
            "Spin In",
            "Spin Out",
            "Turns half a turn while it grows from a point",
            "Turns half a turn while it shrinks to a point",
            0.7,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.rotation = -180.0;
                        p.scale = 0.0;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "blur",
            "Blur In",
            "Blur Out",
            "Comes into focus while it fades in",
            "Goes out of focus while it fades out",
            0.6,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.blur = 40.0;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "rise",
            "Rise In",
            "Sink Out",
            "Rises a little while it fades in",
            "Sinks a little while it fades out",
            0.6,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.dy = 0.12;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "drop",
            "Drop In",
            "Bounce Out",
            "Falls from above and bounces as it lands",
            "Hops, then leaves through the top",
            1.0,
            vec![
                key(0.0, pose(|p| p.dy = -1.0), In),
                key(0.55, REST, Out),
                key(0.75, pose(|p| p.dy = -0.06), In),
                key(0.9, REST, Out),
                key(0.95, pose(|p| p.dy = -0.015), In),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "swing",
            "Swing In",
            "Swing Out",
            "Swings in from a tilt, overshoots and settles",
            "Swings away to a tilt while it fades out",
            0.7,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.rotation = -20.0;
                        p.dx = -0.05;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(0.7, pose(|p| p.rotation = 4.0), InOut),
                key(1.0, REST, Linear),
            ],
        ),
    ]
}

/// The emphasis animations: (id, name, description, seconds, repeats, keys).
fn emphases() -> Vec<(&'static str, &'static str, &'static str, f64, bool, Vec<Key>)> {
    use Ease::*;
    let scaled = |s: f64| pose(|p| p.scale = s);
    vec![
        ("slowZoom", "Slow Zoom", "Pushes in slowly over the whole clip", 0.0, false, vec![key(0.0, REST, InOut), key(1.0, scaled(1.15), Linear)]),
        ("slowZoomOut", "Slow Zoom Out", "Pulls back slowly over the whole clip", 0.0, false, vec![key(0.0, scaled(1.15), InOut), key(1.0, REST, Linear)]),
        (
            "pulse",
            "Pulse",
            "Swells and relaxes, again and again",
            0.8,
            true,
            vec![key(0.0, REST, InOut), key(0.5, scaled(1.08), InOut), key(1.0, REST, Linear)],
        ),
        (
            "heartbeat",
            "Heartbeat",
            "Two quick beats, then a pause",
            1.2,
            true,
            vec![
                key(0.0, REST, Out),
                key(0.15, scaled(1.1), In),
                key(0.3, REST, Out),
                key(0.45, scaled(1.06), In),
                key(0.6, REST, Linear),
                key(1.0, REST, Linear),
            ],
        ),
        (
            "shake",
            "Shake",
            "Trembles from side to side",
            0.4,
            true,
            vec![
                key(0.0, REST, Linear),
                key(0.25, pose(|p| p.dx = 0.012), Linear),
                key(0.5, pose(|p| p.dx = -0.012), Linear),
                key(0.75, pose(|p| p.dx = 0.006), Linear),
                key(1.0, REST, Linear),
            ],
        ),
        ("float", "Float", "Bobs gently up and down", 2.0, true, vec![key(0.0, REST, InOut), key(0.5, pose(|p| p.dy = -0.02), InOut), key(1.0, REST, Linear)]),
        (
            "wobble",
            "Wobble",
            "Rocks a little from side to side",
            1.0,
            true,
            vec![key(0.0, REST, InOut), key(0.25, pose(|p| p.rotation = 4.0), InOut), key(0.75, pose(|p| p.rotation = -4.0), InOut), key(1.0, REST, Linear)],
        ),
        (
            "flicker",
            "Flicker",
            "Dims and comes back unevenly, like an old bulb",
            0.5,
            true,
            vec![
                key(0.0, REST, Linear),
                key(0.2, pose(|p| p.opacity = 0.4), Linear),
                key(0.4, REST, Linear),
                key(0.7, pose(|p| p.opacity = 0.7), Linear),
                key(1.0, REST, Linear),
            ],
        ),
    ]
}

/// The transitions: (id, name, description, seconds, the In on the clip after the cut, its Out on the clip before).
fn transitions() -> Vec<(&'static str, &'static str, &'static str, f64, Vec<Key>, Vec<Key>)> {
    use Ease::*;
    let slide = |dx: f64, dy: f64| {
        (
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.dx = dx;
                        p.dy = dy;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
            vec![
                key(0.0, REST, In),
                key(
                    1.0,
                    pose(|p| {
                        p.dx = -dx;
                        p.dy = -dy;
                    }),
                    Linear,
                ),
            ],
        )
    };
    let (left_in, left_out) = slide(1.0, 0.0);
    let (right_in, right_out) = slide(-1.0, 0.0);
    let (up_in, up_out) = slide(0.0, 1.0);
    let (down_in, down_out) = slide(0.0, -1.0);
    vec![
        ("slideLeft", "Slide Left", "The first clip leaves to the left, the next one comes in from the right", 0.4, left_in, left_out),
        ("slideRight", "Slide Right", "The first clip leaves to the right, the next one comes in from the left", 0.4, right_in, right_out),
        ("slideUp", "Slide Up", "The first clip leaves through the top, the next one rises from below", 0.4, up_in, up_out),
        ("slideDown", "Slide Down", "The first clip leaves through the bottom, the next one drops from above", 0.4, down_in, down_out),
        (
            "zoomThrough",
            "Zoom Through",
            "Rushes into the first clip, and the next one settles from a close-up",
            0.4,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.scale = 2.0;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
            vec![
                key(0.0, REST, In),
                key(
                    1.0,
                    pose(|p| {
                        p.scale = 3.0;
                        p.opacity = 0.0;
                    }),
                    Linear,
                ),
            ],
        ),
        (
            "spin",
            "Spin",
            "The first clip spins away, the next one spins in",
            0.5,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.rotation = -180.0;
                        p.scale = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
            vec![
                key(0.0, REST, In),
                key(
                    1.0,
                    pose(|p| {
                        p.rotation = 180.0;
                        p.scale = 0.0;
                    }),
                    Linear,
                ),
            ],
        ),
        (
            "blur",
            "Blur Dissolve",
            "The first clip blurs and fades, the next one comes into focus",
            0.5,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.blur = 40.0;
                        p.opacity = 0.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
            vec![
                key(0.0, REST, In),
                key(
                    1.0,
                    pose(|p| {
                        p.blur = 40.0;
                        p.opacity = 0.0;
                    }),
                    Linear,
                ),
            ],
        ),
        (
            "whip",
            "Whip Pan",
            "A fast blurred swing from one clip to the next",
            0.25,
            vec![
                key(
                    0.0,
                    pose(|p| {
                        p.dx = 1.0;
                        p.blur = 30.0;
                    }),
                    Out,
                ),
                key(1.0, REST, Linear),
            ],
            vec![
                key(0.0, REST, In),
                key(
                    1.0,
                    pose(|p| {
                        p.dx = -1.0;
                        p.blur = 30.0;
                    }),
                    Linear,
                ),
            ],
        ),
    ]
}

/// Every animation, in panel order: the Ins, the Outs, the emphases, the transitions.
pub fn all() -> Vec<Animation> {
    let mut out = Vec::new();
    let ins = entrances();
    for (id, name, _, description, _, seconds, keys) in &ins {
        out.push(Animation {
            id: format!("in.{id}"),
            name: (*name).to_string(),
            category: Category::In,
            description: (*description).to_string(),
            seconds: *seconds,
            keys: keys.clone(),
            out_keys: Vec::new(),
            placement: Placement::Head,
        });
    }
    for (id, _, name, _, description, seconds, keys) in &ins {
        out.push(Animation {
            id: format!("out.{id}"),
            name: (*name).to_string(),
            category: Category::Out,
            description: (*description).to_string(),
            seconds: *seconds,
            keys: mirrored(keys),
            out_keys: Vec::new(),
            placement: Placement::Tail,
        });
    }
    for (id, name, description, seconds, repeats, keys) in emphases() {
        out.push(Animation {
            id: format!("emphasis.{id}"),
            name: name.to_string(),
            category: Category::Emphasis,
            description: description.to_string(),
            seconds,
            keys,
            out_keys: Vec::new(),
            placement: if repeats { Placement::Repeat } else { Placement::Stretch },
        });
    }
    for (id, name, description, seconds, keys, out_keys) in transitions() {
        out.push(Animation {
            id: format!("transition.{id}"),
            name: name.to_string(),
            category: Category::Transition,
            description: description.to_string(),
            seconds,
            keys,
            out_keys,
            placement: Placement::Head,
        });
    }
    out
}

/// The animation with `id` (`in.fade`) or, failing that, with the name `id` (`Fade In`).
pub fn find(id: &str) -> Option<Animation> {
    let all = all();
    let at = all.iter().position(|a| a.id == id).or_else(|| all.iter().position(|a| a.name.eq_ignore_ascii_case(id)))?;
    all.into_iter().nth(at)
}

/// The keyframe interpolation of each key, from the eases of the moves that arrive at and leave it.
fn interps(eases: &[Ease]) -> Vec<Interpolation> {
    (0..eases.len())
        .map(|i| {
            let arrives_softly = i > 0 && matches!(eases[i - 1], Ease::Out | Ease::InOut);
            let leaves_softly = i + 1 < eases.len() && matches!(eases[i], Ease::In | Ease::InOut);
            match (arrives_softly, leaves_softly) {
                (true, true) => Interpolation::Bezier,
                (true, false) => Interpolation::EaseIn,
                (false, true) => Interpolation::EaseOut,
                (false, false) => Interpolation::Linear,
            }
        })
        .collect()
}

/// How strong the eases are: the handles reach this far towards the neighbouring key.
const EASE_INFLUENCE: f64 = 0.6;

fn keyframe(time: Tick, value: ParamValue, interp: Interpolation) -> Keyframe {
    let mut k = Keyframe::new(time, value);
    k.interp = interp;
    k.in_influence = EASE_INFLUENCE;
    k.out_influence = EASE_INFLUENCE;
    k
}

/// The pose of `keys` at `u`, eased as the keyframes the animation writes are.
fn pose_at(keys: &[Key], u: f64) -> Pose {
    const SPAN: i64 = 1_000_000;
    let eases: Vec<Ease> = keys.iter().map(|k| k.ease).collect();
    let interp = interps(&eases);
    let channel = |get: fn(&Pose) -> f64| {
        let keyframes =
            keys.iter().zip(&interp).map(|(k, i)| keyframe(Tick((k.u * SPAN as f64).round() as i64), ParamValue::Float(get(&k.pose)), *i)).collect();
        match (Param { value: ParamValue::Float(0.0), keyframes }).value_at(Tick((u.clamp(0.0, 1.0) * SPAN as f64).round() as i64)) {
            ParamValue::Float(v) => v,
            _ => 0.0,
        }
    };
    Pose {
        dx: channel(|p| p.dx),
        dy: channel(|p| p.dy),
        scale: channel(|p| p.scale),
        rotation: channel(|p| p.rotation),
        opacity: channel(|p| p.opacity),
        blur: channel(|p| p.blur),
    }
}

/// What the panel's preview draws at `phase` (0 to 1, looping): the pose, and whether it is the second clip of a
/// transition. An In plays and holds, an Out holds and plays, an emphasis cycles, a transition plays its Out on the
/// first clip and its In on the second.
pub fn preview(a: &Animation, phase: f64) -> (Pose, bool) {
    let phase = phase.rem_euclid(1.0);
    match a.category {
        Category::In => (pose_at(&a.keys, (phase / 0.7).min(1.0)), false),
        Category::Out => (pose_at(&a.keys, ((phase - 0.25) / 0.6).clamp(0.0, 1.0)), false),
        Category::Emphasis => {
            let u = if a.placement == Placement::Repeat { (phase * 2.0).rem_euclid(1.0) } else { phase };
            (pose_at(&a.keys, u), false)
        }
        Category::Transition if phase < 0.5 => (pose_at(&a.out_keys, (phase / 0.4).min(1.0)), false),
        Category::Transition => (pose_at(&a.keys, ((phase - 0.5) / 0.4).min(1.0)), true),
    }
}

/// The parameters of a clip an animation moves.
#[derive(Clone, Copy)]
struct Rest {
    position: Vec2,
    scale: f64,
    scale_width: f64,
    rotation: f64,
    opacity: f64,
    blur: f64,
}

/// The keys of one application, at media times: (time, pose, interpolation).
type Track = Vec<(Tick, Pose, Interpolation)>;

/// `keys` laid on `it` per `placement`, `seconds` long (a cycle's length for a repeat). `None` when the clip is too
/// short to hold any of it.
fn lay(keys: &[Key], placement: Placement, seconds: f64, it: &TrackItem) -> Option<Track> {
    let speed = it.speed.abs().max(1e-6);
    let len = Tick((it.duration.0 as f64 * speed).round() as i64);
    if len.0 <= 0 {
        return None;
    }
    let span = Tick((seconds * TICKS_PER_SECOND as f64 * speed).round() as i64).min(len);
    let (start, span, cycles) = match placement {
        Placement::Head => (it.source_in, span, 1),
        Placement::Tail => (it.source_in + len - span, span, 1),
        Placement::Stretch => (it.source_in, len, 1),
        Placement::Repeat => (it.source_in, span, (len.0 / span.0.max(1)).max(1)),
    };
    if span.0 <= 0 {
        return None;
    }
    let mut times = Vec::new();
    let mut poses = Vec::new();
    let mut eases = Vec::new();
    for c in 0..cycles {
        for (i, k) in keys.iter().enumerate() {
            if c > 0 && i == 0 {
                // the cycle starts where the last one ended: that key now leaves as this cycle's first one does
                if let Some(last) = eases.last_mut() {
                    *last = k.ease;
                }
                continue;
            }
            times.push(start + Tick(c * span.0) + Tick((k.u * span.0 as f64).round() as i64));
            poses.push(k.pose);
            eases.push(k.ease);
        }
    }
    let interp = interps(&eases);
    Some(times.into_iter().zip(poses).zip(interp).map(|((t, p), i)| (t, p, i)).collect())
}

fn float_at(p: Option<&Param>, t: Tick, fallback: f64) -> f64 {
    match p.map(|p| p.value_at(t)) {
        Some(ParamValue::Float(v)) if v.is_finite() => v,
        _ => fallback,
    }
}

/// The clip's resting state at `t`, an automatic position read as the frame's centre.
fn rest_at(it: &TrackItem, t: Tick, frame: (u32, u32)) -> Rest {
    let motion = it.effect("motion");
    let param = |id: &str| motion.and_then(|m| m.params.get(id));
    let position = match param("position").map(|p| p.value_at(t)) {
        Some(ParamValue::Vec2(v)) => v,
        _ => Vec2::new(f64::NAN, f64::NAN),
    };
    let position = Vec2::new(
        if position.x.is_finite() { position.x } else { f64::from(frame.0) / 2.0 },
        if position.y.is_finite() { position.y } else { f64::from(frame.1) / 2.0 },
    );
    let blur = it.effects.iter().find(|e| e.effect == BLUR).and_then(|e| e.params.get(BLUR_PARAM));
    Rest {
        position,
        scale: float_at(param("scale"), t, 100.0),
        scale_width: float_at(param("scale_width"), t, 100.0),
        rotation: float_at(param("rotation"), t, 0.0),
        opacity: float_at(it.effect("opacity").and_then(|e| e.params.get("opacity")), t, 100.0),
        blur: float_at(blur, t, 0.0),
    }
}

const BLUR: &str = "gaussian_blur";
const BLUR_PARAM: &str = "blurriness";

/// Replaces `param`'s keyframes in the track's span with one per key, its value from the key's pose.
fn put(param: &mut Param, track: &Track, value: impl Fn(&Pose) -> ParamValue) {
    let (Some(first), Some(last)) = (track.first(), track.last()) else { return };
    let (a, b) = (first.0, last.0);
    param.keyframes.retain(|k| k.time < a || k.time > b);
    param.keyframes.extend(track.iter().map(|(t, p, i)| keyframe(*t, value(p), *i)));
    param.keyframes.sort_by_key(|k| k.time);
    param.keyframes.dedup_by_key(|k| k.time);
    if let Some(k) = param.keyframes.first() {
        param.value = k.value.clone();
    }
}

/// Writes `track` onto the clip: the parameters its poses move, around the clip's rest at `rest_time`.
fn write(it: &mut TrackItem, track: &Track, rest_time: Tick, frame: (u32, u32)) {
    let rest = rest_at(it, rest_time, frame);
    let moves = |f: fn(&Pose) -> f64, still: f64| track.iter().any(|(_, p, _)| (f(p) - still).abs() > 1e-9);
    let (w, h) = (f64::from(frame.0), f64::from(frame.1));
    if let Some(m) = it.effect_mut("motion") {
        let uniform = !matches!(m.params.get("uniform_scale").map(|p| &p.value), Some(ParamValue::Bool(false)));
        if (moves(|p| p.dx, 0.0) || moves(|p| p.dy, 0.0))
            && let Some(p) = m.params.get_mut("position")
        {
            put(p, track, |q| ParamValue::Vec2(Vec2::new(rest.position.x + q.dx * w, rest.position.y + q.dy * h)));
        }
        if moves(|p| p.scale, 1.0) {
            if let Some(p) = m.params.get_mut("scale") {
                put(p, track, |q| ParamValue::Float(rest.scale * q.scale));
            }
            if !uniform && let Some(p) = m.params.get_mut("scale_width") {
                put(p, track, |q| ParamValue::Float(rest.scale_width * q.scale));
            }
        }
        if moves(|p| p.rotation, 0.0)
            && let Some(p) = m.params.get_mut("rotation")
        {
            put(p, track, |q| ParamValue::Float(rest.rotation + q.rotation));
        }
    }
    if moves(|p| p.opacity, 1.0)
        && let Some(p) = it.effect_mut("opacity").and_then(|e| e.params.get_mut("opacity"))
    {
        put(p, track, |q| ParamValue::Float(rest.opacity * q.opacity));
    }
    if moves(|p| p.blur, 0.0) {
        if !it.effects.iter().any(|e| e.effect == BLUR)
            && let Some(def) = filmcraft_project::find_effect(BLUR)
        {
            let e: EffectInstance = def.instance();
            it.effects.push(e);
        }
        if let Some(p) = it.effects.iter_mut().find(|e| e.effect == BLUR).and_then(|e| e.params.get_mut(BLUR_PARAM)) {
            // the blur is in pixels of the sequence's height at 1080 lines
            let k = h / 1080.0;
            put(p, track, |q| ParamValue::Float(rest.blur + q.blur * k));
        }
    }
}

/// One clip's share of an application: the keys, and where they play.
struct Job {
    clip: ClipId,
    keys: Vec<Key>,
    placement: Placement,
}

/// Engine command handler: apply an animation to clips.
fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "animations.apply";
    let id = str_p(p, "animation").ok_or_else(|| bad(CMD, "need `animation` (see animations.list)"))?;
    let a = find(id).ok_or_else(|| bad(CMD, format!("no animation `{id}` (see animations.list)")))?;
    let seconds = f64_p(p, "duration").filter(|d| d.is_finite() && *d > 0.0).map_or(a.seconds, |d| d.clamp(0.05, 30.0));
    let clips = clips_p(s, p);
    if clips.is_empty() {
        return Err(bad(CMD, "select a clip in the timeline first"));
    }
    let seq = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let frame = (seq.settings.width, seq.settings.height);
    let mut jobs = Vec::new();
    for c in &clips {
        let Some((track, it)) = seq.find_item(*c) else { continue };
        let Some(t) = seq.track(track).filter(|t| t.kind == TrackKind::Video) else { continue };
        jobs.push(Job { clip: *c, keys: a.keys.clone(), placement: a.placement });
        if a.category == Category::Transition {
            // the Out plays on the clip just before this one on its track
            if let Some(before) = t.items.iter().filter(|o| o.id != it.id && o.start < it.start).max_by_key(|o| o.start) {
                jobs.push(Job { clip: before.id, keys: a.out_keys.clone(), placement: Placement::Tail });
            }
        }
    }
    if jobs.is_empty() {
        return Err(bad(CMD, "animations move video clips, titles and stills: select one in the timeline"));
    }
    let label = format!("Animation {}", a.name);
    let mut applied = Vec::new();
    s.edit_sequence(&label, |q, _, _| {
        for t in q.all_tracks_mut().filter(|t| t.kind == TrackKind::Video) {
            for it in &mut t.items {
                let id = it.id;
                for job in jobs.iter().filter(|j| j.clip == id) {
                    let Some(track) = lay(&job.keys, job.placement, seconds, it) else { continue };
                    // an entrance settles at its last key, everything else leaves from its first
                    let rest_time = match job.placement {
                        Placement::Head => track.last().map(|k| k.0),
                        _ => track.first().map(|k| k.0),
                    };
                    write(it, &track, rest_time.unwrap_or(it.source_in), frame);
                    applied.push(it.id.0);
                }
            }
        }
        if applied.is_empty() {
            return Err(bad(CMD, "the selected clips are too short for this animation"));
        }
        Ok(())
    })?;
    applied.sort_unstable();
    applied.dedup();
    Ok(json!({"animation": a.id, "name": a.name, "clips": applied, "seconds": seconds}))
}

fn list(_: &mut Session, _: &Value) -> Result<Value> {
    Ok(Value::Array(
        all().iter().map(|a| json!({"id": a.id, "name": a.name, "category": a.category.id(), "description": a.description, "seconds": a.seconds})).collect(),
    ))
}

pub fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "animations.list",
            label: "List Animations",
            menu: &[],
            shortcut: None,
            params: "{}",
            enabled: always,
            run: list,
            journal: false,
            named: crate::commands::NamedKeys::NONE,
        },
        CommandSpec {
            id: "animations.apply",
            label: "Apply Animation",
            menu: &[],
            shortcut: None,
            params: r#"{"animation":str,"clips":[id]?,"duration":seconds?}"#,
            enabled: has_seq,
            run: apply,
            journal: true,
            named: crate::commands::NamedKeys::NONE,
        },
    ]
}
