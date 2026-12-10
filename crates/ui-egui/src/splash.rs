//! The startup screen: the app's name, the studio's logo and its designer, over the window for a
//! few seconds after launch. A click or a key press dismisses it early; it fades as it goes.
//!
//! The desktop app turns it on ([`start`]) once its window exists; tests and headless sessions never
//! do, so nothing waits on it.

use craft::ui::contract::Show as _;
use craft::ui::display::{Picture, PictureSize, Shade, Text};
use craft::ui::style::TypeRole;

use crate::brand;

/// How long the screen stays, in seconds, before it fades.
const HOLD: f64 = 2.6;
/// How long the fade takes, in seconds.
const FADE: f64 = 0.5;
/// The card's width, in points.
const CARD_WIDTH: f32 = 440.0;
/// The logo's width, in points.
const LOGO_WIDTH: f32 = 380.0;

fn key() -> egui::Id {
    egui::Id::unique("diagnostic-studio.splash")
}

/// Shows the startup screen from now.
pub fn start(ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(key(), now));
}

/// Draws the startup screen while it is on, over everything else.
pub fn show(ctx: &egui::Context) {
    let Some(started) = ctx.data(|d| d.get_temp::<f64>(key())) else { return };
    let (now, dismissed) = ctx.input(|i| (i.time, i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))));
    let elapsed = now - started;
    if dismissed || elapsed >= HOLD + FADE {
        ctx.data_mut(|d| d.remove::<f64>(key()));
        ctx.request_repaint();
        return;
    }
    let opacity = if elapsed <= HOLD { 1.0 } else { (1.0 - (elapsed - HOLD) / FADE).clamp(0.0, 1.0) as f32 };
    let screen = ctx.content_rect();
    egui::Area::new(key()).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        ui.multiply_opacity(opacity);
        let visuals = ui.visuals().clone();
        // the window's own ground, so the editor does not show through while the screen holds
        ui.painter().rect_filled(screen, 0.0, visuals.extreme_bg_color);
        // swallows clicks meant for the editor under it
        ui.allocate_rect(screen, egui::Sense::click());
        let card = egui::Rect::from_center_size(screen.center(), egui::vec2(CARD_WIDTH, 0.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(egui::pos2(card.min.x, screen.center().y - 170.0), egui::vec2(CARD_WIDTH, 360.0))),
        );
        child.vertical_centered(|ui| {
            ui.set_width(CARD_WIDTH);
            ui.spacing_mut().item_spacing.y = 10.0;
            // the studio's logo, as wide as the card allows
            ui.allocate_ui(egui::vec2(LOGO_WIDTH, LOGO_WIDTH * 128.0 / 506.0), |ui| {
                let dark = ui.visuals().dark_mode;
                let svg: &'static [u8] = if dark {
                    include_bytes!("../../../assets/brand/diagnostic-production-white.svg")
                } else {
                    include_bytes!("../../../assets/brand/diagnostic-production.svg")
                };
                Picture::svg(brand::STUDIO, svg).extent(PictureSize::Fill).show(ui);
            });
            ui.add_space(14.0);
            Text::new(brand::NAME).role(TypeRole::Display).show(ui);
            Text::new(tlf!("By {studio}", studio = brand::STUDIO)).role(TypeRole::BodyLarge).show(ui);
            Text::new(tlf!("Conception: {designer}", designer = brand::DESIGNER)).shade(Shade::Muted).show(ui);
            ui.add_space(18.0);
            Text::new(brand::BASED_ON).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        });
    });
    ctx.request_repaint();
}
