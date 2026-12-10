//! Reels page: one card per short-form and social format (`filmcraft_engine::reels::FORMATS`). A click asks for
//! media and makes a reel of that format with it (`reels.new`): the frame size and rate are set, and every clip
//! is scaled to fill the frame, centred, as a Motion ▸ Scale that stays editable. "Empty reel" cards make the
//! sequence alone, for media already in the project.

use craft::behavior::{IconId, keyed};
use craft::ui::contract::{ActivateOn, Bind, CollectionEvent, Gap, Props as _, Show as _, ShowCollection as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Stack;
use craft::ui::list::ThumbSize;
use craft::ui::primitives::IconSpec;
use craft::ui::shell::{RecentRows, RecentSort, RecentView, StartLayout, StartPlace, StartScreen};
use craft::ui::style::TypeRole;
use craft::ui::tile_grid::{CardText, GridZoom, Tile, TileGrid};
use filmcraft_engine::reels::{FORMATS, ReelFormat};
use serde_json::json;

use crate::FilmcraftApp;

/// A card's picture is this many glyphs wide, as the Import page's.
const CARD_GLYPHS: f32 = 4.75;

/// A card's picture is this many glyphs high, as the Import page's.
const CARD_ROWS: f32 = 1.5;

/// The glyph a format's card shows: a tall frame for vertical and portrait, a wide one for the rest.
fn icon(f: &ReelFormat) -> &'static str {
    if f.height > f.width { "sequence" } else { "film" }
}

/// What a card does when clicked.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Action {
    /// Pick media, then make a reel of this format with it.
    WithMedia(&'static str),
    /// Make an empty reel of this format.
    Empty(&'static str),
}

fn grid(ui: &mut egui::Ui, title: &str, cards: &[(Action, String, String, &'static str)]) -> Option<Action> {
    let source = keyed(cards, |card| card.0);
    let grid = TileGrid::new(title.to_string())
        .card()
        .card_text(CardText::Source)
        .thumb_size(ThumbSize::Large)
        .zoom(GridZoom::Fixed(f64::from(CARD_GLYPHS)))
        .aspect(CARD_GLYPHS / CARD_ROWS)
        .detail_line()
        .activate(ActivateOn::Click)
        .natural_height(true);
    let result = grid.show_items(ui, &source, &mut |key, _| match cards.iter().find(|card| card.0 == *key) {
        Some((action, name, detail, glyph)) => {
            let auto = match action {
                Action::WithMedia(id) => format!("reels.{id}"),
                Action::Empty(id) => format!("reels.empty.{id}"),
            };
            Tile::new(name.clone()).icon(IconSpec::svg(IconId::new(glyph))).detail(detail.clone()).automation_key(auto)
        }
        None => Tile::new(""),
    });
    let mut picked = None;
    for event in result.response.events {
        if let CollectionEvent::Activate(key) = event {
            picked = Some(key);
        }
    }
    picked
}

/// Shows the reel formats.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let with_media: Vec<_> = FORMATS
        .iter()
        .map(|f| (Action::WithMedia(f.id), crate::i18n::t(f.name).to_string(), format!("{} · {} × {}", f.aspect, f.width, f.height), icon(f)))
        .collect();
    // one empty card per distinct frame size
    let mut empty: Vec<(Action, String, String, &'static str)> = Vec::new();
    for f in &FORMATS {
        if !empty.iter().any(|(_, _, d, _)| d.starts_with(f.aspect)) {
            empty.push((Action::Empty(f.id), tlf!("Empty {aspect} reel", aspect = f.aspect), format!("{} · {} × {}", f.aspect, f.width, f.height), icon(f)));
        }
    }
    let mut action = None;
    let _ = StartScreen::new(Bind::given(RecentView::List), Bind::given(RecentSort::Opened), &[])
        .layout(StartLayout::Greeting)
        .recent_rows(RecentRows::Inline)
        .offers_new(false)
        .offers_open(false)
        .max_recent(0)
        .section(StartPlace::BeforeRecent, |ui, _| {
            Stack::new().gap(Gap::PageSection).fill_width().show(ui, |ui, _| {
                Stack::new().gap(Gap::CardRow).fill_width().show(ui, |ui, _| {
                    Stack::new().gap(Gap::PageTitle).show(ui, |ui, _| {
                        Text::new(tl!("Reels")).role(TypeRole::PageTitle).show(ui);
                        Text::new(tl!(
                            "Pick a format, then choose your videos: the reel gets the right frame size, and each clip is scaled to fill the frame and centred. Every clip stays editable in Effect Controls ▸ Motion."
                        ))
                        .shade(Shade::Muted)
                        .show(ui);
                    });
                    if let Some(a) = grid(ui, tl!("New reel with media"), &with_media) {
                        action = Some(a);
                    }
                });
                Stack::new().gap(Gap::CardRow).fill_width().show(ui, |ui, _| {
                    Text::new(tl!("Empty reels")).role(TypeRole::Heading).show(ui);
                    if let Some(a) = grid(ui, tl!("Empty reels"), &empty) {
                        action = Some(a);
                    }
                });
            });
        })
        .show(ui);
    match action {
        Some(Action::WithMedia(format)) => {
            if let Err(e) = app.pick_reel_media(format) {
                app.status(e);
            }
        }
        Some(Action::Empty(format)) => match app.session.execute("reels.new", json!({"format": format, "bin": app.import_bin().0})) {
            Ok(_) => app.ui.mode = crate::state::Mode::Edit,
            Err(e) => app.status(e.to_string()),
        },
        None => {}
    }
}
