//! The Animations panel: one-click In, Out, Emphasis and Transition animations for the clips selected in the
//! timeline, each tile previewing its move (`animations.list`, `animations.apply`).

use craft::behavior::{EditEvent, keyed};
use craft::ui::choice::Segmented;
use craft::ui::contract::{ActivateOn, Bind, CollectionEvent, Entry as MenuEntry, Props as _, Show as _, ShowCollection as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::ThumbAspect;
use craft::ui::primitives::{ContentPainterCx, StrokeWidth};
use craft::ui::text::NumberField;
use craft::ui::tile_grid::{CardText, GridZoom, Tile, TileGrid};
use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use filmcraft_engine::animations::{Animation, Category, Pose};
use serde_json::json;

use crate::FilmcraftApp;

/// How long one loop of a tile's preview lasts, in seconds.
const LOOP_SECONDS: f64 = 2.4;
/// The still phase a tile shows while the pointer is away from the panel: mid-move, so each tile reads at a glance.
fn still_phase(category: Category) -> f64 {
    match category {
        Category::In => 0.2,
        Category::Out => 0.55,
        Category::Emphasis => 0.12,
        Category::Transition => 0.3,
    }
}

fn category(app: &FilmcraftApp) -> Category {
    Category::ALL.into_iter().find(|c| c.id() == app.ui.animations_category).unwrap_or(Category::In)
}

/// Shows the Animations panel.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let rect = ui.max_rect();
    let ui = &mut super::padded_body(ui, rect);
    let current = category(app);
    // previews move only while the pointer is over the panel, so an idle panel costs nothing
    let live = ui.rect_contains_pointer(rect);
    let phase = if live { (ui.input(|i| i.time) / LOOP_SECONDS).rem_euclid(1.0) } else { still_phase(current) };
    if live {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    Stack::new().fill_width().show(ui, |ui, _| {
        Row::new().fill_width().wrap(true).show(ui, |ui, _| {
            let entries: Vec<_> = Category::ALL
                .iter()
                .map(|c| MenuEntry::new(c.id().to_owned(), crate::i18n::t(c.label()).to_owned()).full_key(format!("animations.category.{}", c.id())))
                .collect();
            let picked = Segmented::new(tl!("Animation family"), Bind::given(current.id().to_owned()), &entries).show(ui);
            if let Some(id) = picked.value() {
                app.ui.animations_category = id.clone();
            }
            Text::new(tl!("Length (seconds)")).shade(Shade::Muted).show(ui);
            let length = NumberField::new(tl!("Length (seconds)"), Bind::given(app.ui.animations_seconds))
                .range(0.1..=10.0)
                .scrub_step(0.05)
                .fixed_decimals(2)
                .unit("s")
                .automation_key("animations.length")
                .show(ui);
            for event in &length.events {
                if let EditEvent::Commit { after, .. } | EditEvent::Set { after, .. } = event {
                    app.ui.animations_seconds = after.filter(|s| s.is_finite() && *s > 0.0);
                }
            }
        });
        let hint = match current {
            Category::Transition => tl!("Select the clip after a cut, then click a transition: the clip before it leaves as this one arrives."),
            Category::Emphasis => tl!("Select clips in the timeline, then click an animation: it plays over the whole clip."),
            _ => tl!("Select clips in the timeline, then click an animation. Leave Length empty to use each animation's own."),
        };
        Text::new(hint).shade(Shade::Muted).show(ui);
        let shown: Vec<Animation> = filmcraft_engine::animations::all().into_iter().filter(|a| a.category == current).collect();
        let keys: Vec<String> = shown.iter().map(|a| a.id.clone()).collect();
        let source = keyed(&keys, |key: &String| key.clone());
        let out = TileGrid::new(tl!("Animations"))
            .automation_key("animations.grid")
            .aspect(16.0 / 9.0)
            .zoom(GridZoom::Fixed(1.0))
            .card()
            .card_text(CardText::Library)
            .activate(ActivateOn::Click)
            .show_items(ui, &source, &mut |_, cx| {
                let a = shown[cx.at].clone();
                let (name, tip, id) = (crate::i18n::t(&a.name).to_string(), crate::i18n::t(&a.description).to_string(), a.id.clone());
                Tile::new(name).automation_key(format!("animations.{id}")).tooltip(tip).thumb(ThumbAspect::new(16, 9), move |cx, rect| {
                    let (pose, second) = filmcraft_engine::animations::preview(&a, phase);
                    paint_preview(cx, rect, pose, second);
                })
            });
        for event in out.response.events {
            if let CollectionEvent::Activate(id) = event {
                apply(app, ui.ctx(), &id);
            }
        }
    });
}

/// Applies animation `id` to the selected clips, and says what happened in the status bar.
fn apply(app: &mut FilmcraftApp, ctx: &egui::Context, id: &str) {
    let mut params = json!({"animation": id});
    if let Some(seconds) = app.ui.animations_seconds {
        params["duration"] = json!(seconds);
    }
    app.ui.status = match crate::menus::invoke(app, ctx, "animations.apply", params) {
        Ok(out) => {
            let name = out["name"].as_str().map(crate::i18n::t).unwrap_or_default().to_string();
            let count = out["clips"].as_array().map_or(0, Vec::len);
            tlf!("{name} applied to {count} clip(s)", name = name, count = count)
        }
        Err(error) => error,
    };
}

/// Paints a tile's preview: the frame as an outline and the clip as a card moved by `pose`, the second clip of a
/// transition drawn hollow so the two read apart without colour.
fn paint_preview(cx: &ContentPainterCx<'_>, rect: Rect, pose: Pose, second: bool) {
    let ink = cx.ink();
    let hair = cx.stroke_width(StrokeWidth::Hairline);
    let frame = rect.shrink(rect.height() * 0.12);
    cx.painter.rect_stroke(frame, 0.0, Stroke::new(hair, ink.gamma_multiply(0.35)), StrokeKind::Inside);
    let center = frame.center() + vec2((pose.dx * f64::from(frame.width())) as f32, (pose.dy * f64::from(frame.height())) as f32);
    let half = vec2(frame.width(), frame.height()) * 0.32 * pose.scale.max(0.0) as f32;
    let alpha = pose.opacity.clamp(0.0, 1.0) as f32;
    let turn = pose.rotation.to_radians() as f32;
    let corners = |grow: f32| -> Vec<Pos2> {
        let (s, c) = turn.sin_cos();
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|(x, y)| {
                let (px, py) = (x * (half.x + grow), y * (half.y + grow));
                pos2(center.x + px * c - py * s, center.y + px * s + py * c)
            })
            .collect()
    };
    cx.clipped(rect, |cx| {
        // a blur reads as soft, widening halos around the card
        let blur = (pose.blur as f32 / 40.0).clamp(0.0, 1.0) * rect.height() * 0.12;
        for step in 1..=3 {
            if blur > 0.5 {
                let grow = blur * step as f32 / 3.0;
                cx.painter.add(Shape::convex_polygon(corners(grow), ink.gamma_multiply(alpha * 0.12), Stroke::NONE));
            }
        }
        let face = if second { Color32::TRANSPARENT } else { ink.gamma_multiply(alpha * 0.85) };
        cx.painter.add(Shape::convex_polygon(corners(0.0), face, Stroke::new(hair * 2.0, ink.gamma_multiply(alpha))));
    });
}
