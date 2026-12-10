//! Reels: one-click sequences for short-form and social video. Each format is a frame size and a
//! rate that the platforms expect (9:16 vertical, 1:1 square, 4:5 portrait, 16:9 landscape, 21:9
//! cinema), so nobody has to type 1080 × 1920 into Sequence Settings.
//!
//! `reels.new` makes the sequence, marks it to scale placed media with `fillFrame` (every clip
//! covers the frame, centred, as an ordinary Motion ▸ Scale that stays editable), and with `paths`
//! or `items` imports and places the media end to end in the same undo step. Clips edited in
//! later, by drag or Insert / Overwrite, fill the frame as well. `reels.formats` lists the formats.

use serde_json::{Value, json};

use crate::commands::{CommandSpec, NamedKeys, always, bad, str_p};
use crate::{EngineError, Result, Session};

/// A reel format: its id (the `format` parameter), its name, the frame size and the aspect label.
pub struct ReelFormat {
    pub id: &'static str,
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub aspect: &'static str,
}

const fn f(id: &'static str, name: &'static str, width: u32, height: u32, aspect: &'static str) -> ReelFormat {
    ReelFormat { id, name, width, height, aspect }
}

/// Every reel format, in the order the Reels page shows them.
pub const FORMATS: [ReelFormat; 8] = [
    f("instagramReels", "Instagram Reels", 1080, 1920, "9:16"),
    f("facebookReels", "Facebook Reels", 1080, 1920, "9:16"),
    f("youtubeShorts", "YouTube Shorts", 1080, 1920, "9:16"),
    f("tiktok", "TikTok", 1080, 1920, "9:16"),
    f("square", "Square post", 1080, 1080, "1:1"),
    f("portrait", "Portrait post", 1080, 1350, "4:5"),
    f("landscape", "Landscape video", 1920, 1080, "16:9"),
    f("cinema", "Cinema widescreen", 2560, 1080, "21:9"),
];

/// The rate a reel gets unless `fps` says otherwise: what phones record and the platforms play.
const REEL_FPS: f64 = 30.0;

/// The scaling a reel's placed media gets ([`crate::settings::apply_media_scaling`]).
pub const REEL_SCALING: &str = "fillFrame";

pub fn format(id: &str) -> Option<&'static ReelFormat> {
    FORMATS.iter().find(|f| f.id.eq_ignore_ascii_case(id))
}

fn ids(p: &Value, key: &str) -> Result<Vec<Value>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => Ok(a.clone()),
        Some(_) => Err(bad("reels.new", format!("`{key}` must be a list"))),
    }
}

fn new_reel(s: &mut Session, p: &Value) -> Result<Value> {
    let id = str_p(p, "format").ok_or_else(|| bad("reels.new", "need `format`"))?;
    let fmt = format(id).ok_or_else(|| {
        let known: Vec<&str> = FORMATS.iter().map(|f| f.id).collect();
        bad("reels.new", format!("unknown format `{id}` ({})", known.join(", ")))
    })?;
    let paths = ids(p, "paths")?;
    let mut items = ids(p, "items")?;
    let fps = p.get("fps").and_then(Value::as_f64).unwrap_or(REEL_FPS);
    let n = s.project.sequences().filter(|i| i.name.starts_with(fmt.name)).count() + 1;
    let name = str_p(p, "name").map(str::to_string).unwrap_or_else(|| format!("{} {n:02}", fmt.name));
    s.edit_group("New Reel", |s| {
        let mut q = json!({"name": name, "width": fmt.width, "height": fmt.height, "fps": fps, "video": 3, "audio": 3});
        if let Some(bin) = p.get("bin").filter(|b| !b.is_null()) {
            q["bin"] = bin.clone();
        }
        let made = s.execute("file.newSequence", q)?;
        let seq = made["sequence"].as_u64().map(filmcraft_project::ItemId).ok_or_else(|| EngineError::Other("no sequence was made".into()))?;
        s.edit("New Reel", |pr, _| {
            if let Some(q) = pr.sequence_mut(seq) {
                q.settings.media_scaling = Some(REEL_SCALING.into());
                q.settings.preset = format!("{} {}×{}", fmt.name, fmt.width, fmt.height);
            }
            Ok(())
        })?;
        let mut errors = Vec::new();
        if !paths.is_empty() {
            let mut imp = json!({"paths": paths});
            if let Some(bin) = p.get("bin").filter(|b| !b.is_null()) {
                imp["bin"] = bin.clone();
            }
            let imported = s.execute("file.import", imp)?;
            items.extend(imported["items"].as_array().cloned().unwrap_or_default());
            errors = imported["errors"].as_array().cloned().unwrap_or_default();
        }
        // only what can stand on a timeline: media, subclips and sequences (an imported preset or caption file is not)
        items.retain(|v| {
            v.as_u64().and_then(|i| s.project.item(filmcraft_project::ItemId(i))).is_some_and(|i| {
                matches!(i.kind, filmcraft_project::ItemKind::Media(_) | filmcraft_project::ItemKind::Subclip { .. } | filmcraft_project::ItemKind::Sequence(_))
            })
        });
        let clips = if items.is_empty() { json!([]) } else { s.execute("timeline.place", json!({"items": items, "time": 0}))?["clips"].clone() };
        Ok(json!({
            "sequence": seq.0,
            "format": fmt.id,
            "width": fmt.width,
            "height": fmt.height,
            "items": items,
            "clips": clips,
            "errors": errors,
        }))
    })
}

fn list_formats(_: &mut Session, _: &Value) -> Result<Value> {
    Ok(json!({
        "formats": FORMATS
            .iter()
            .map(|f| json!({"id": f.id, "name": f.name, "width": f.width, "height": f.height, "aspect": f.aspect, "fps": REEL_FPS}))
            .collect::<Vec<_>>()
    }))
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "reels.new",
            label: "New Reel",
            menu: &[],
            shortcut: None,
            params: r#"{"format":"instagramReels|facebookReels|youtubeShorts|tiktok|square|portrait|landscape|cinema","name":str?,"fps":f64=30,"paths":[str]?,"items":[itemId]?,"bin":binId?}"#,
            enabled: always,
            run: new_reel,
            journal: true,
            named: NamedKeys::NONE,
        },
        CommandSpec {
            id: "reels.formats",
            label: "Reel Formats",
            menu: &[],
            shortcut: None,
            params: "{}",
            enabled: always,
            run: list_formats,
            journal: false,
            named: NamedKeys::NONE,
        },
    ]
}
