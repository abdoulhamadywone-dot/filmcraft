//! Software updates, background check at startup, and startup prompt modal.

use serde_json::Value;

use crate::FilmcraftApp;

#[cfg(not(target_arch = "wasm32"))]
use craft::ui::dialog::DialogHost;
#[cfg(not(target_arch = "wasm32"))]
use craft::update::stack_dialogs::{CheckChoice, UpdateCheckDialog};
#[cfg(not(target_arch = "wasm32"))]
use craft::update::updater::{Action, Status, Updater};

pub(crate) struct Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    updater: Updater,
    /// The update prompt and the check result dialog.
    #[cfg(not(target_arch = "wasm32"))]
    dialogs: DialogHost,
    /// The desktop app turns the check at start on; tests and the web build leave it off.
    #[cfg(not(target_arch = "wasm32"))]
    startup_check: bool,
    /// The Nightly channel is updated by ArtCraft Launcher, never by this app's updater.
    #[cfg(not(target_arch = "wasm32"))]
    disabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    check_requested: bool,
    /// The context of the last frame, to wake the UI when a check is queued from a menu callback.
    #[cfg(not(target_arch = "wasm32"))]
    repaint: Option<egui::Context>,
    pub(crate) manual_window_open: bool,
    /// A status the control channel holds in place of the updater's (`ui.set {updater}`); the
    /// check result dialog shows it until it is closed or cleared.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) status_override: Option<Status>,
    /// Diagnostic Studio's own updater, which takes the place of FilmCraft's ([`crate::ds_update`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) ds: Option<crate::ds_update::DsUpdate>,
}

/// `ui.set {updater}`: puts the updater in a status without the network, or `null` to clear it.
/// `{status: checking|upToDate|failed|rateLimited|installing|ready|managed|updated|installFailed, detail?}`
/// shows that status in the check result dialog; `{available: {version, tag?, name?, url?}}`
/// offers a release, which opens the startup prompt.
///
/// The request is checked here and applied by the returned step, so a `ui.set` that another key refuses changes nothing.
pub(crate) fn check_status(v: &Value) -> Result<crate::control_holds::Apply, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if v.is_null() {
            return Ok(Box::new(|app: &mut crate::FilmcraftApp| {
                app.updates_rt.status_override = None;
                app.updates_rt.manual_window_open = false;
            }));
        }
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        if let Some(available) = v.get("available") {
            let version = text(available, "version").ok_or("`updater.available` needs `version`")?;
            let release = craft::update::Release {
                tag: text(available, "tag").unwrap_or_else(|| format!("v{version}")),
                version: craft::update::parse_version(&version),
                name: text(available, "name").unwrap_or_else(|| format!("FilmCraft {version}")),
                html_url: text(available, "url").unwrap_or_default(),
                ..Default::default()
            };
            return Ok(Box::new(move |app: &mut crate::FilmcraftApp| app.updates_rt.updater.offer(release)));
        }
        let detail = text(v, "detail").unwrap_or_default();
        let status = match text(v, "status").ok_or("`updater` needs `status` or `available`")?.as_str() {
            "checking" => Status::Checking,
            "upToDate" => Status::UpToDate,
            "failed" => Status::Failed(detail),
            "rateLimited" => Status::RateLimited,
            "installing" => Status::Installing,
            "ready" => Status::Ready,
            "managed" => Status::Managed,
            "updated" => Status::Updated(detail),
            "installFailed" => Status::InstallFailed(detail),
            other => return Err(format!("unknown updater status `{other}`")),
        };
        Ok(Box::new(move |app: &mut crate::FilmcraftApp| app.updates_rt.status_override = Some(status)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = v;
        Err("the updater is not available in the web build".into())
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: Updater::new(&crate::UPDATE_APP, env!("CARGO_PKG_VERSION")),
            #[cfg(not(target_arch = "wasm32"))]
            dialogs: DialogHost::new(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            disabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            check_requested: false,
            #[cfg(not(target_arch = "wasm32"))]
            repaint: None,
            manual_window_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            status_override: None,
            #[cfg(not(target_arch = "wasm32"))]
            ds: None,
        }
    }
}

impl FilmcraftApp {
    /// Whether the app asks for a newer release when it starts (off until the desktop app turns it on).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates_rt.startup_check = on;
    }

    /// Turn the updater off: a Nightly build is updated by ArtCraft Launcher, and offering stable
    /// releases here would replace it with a different channel.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn disable_updates(&mut self) {
        self.updates_rt.disabled = true;
        self.updates_rt.startup_check = false;
        self.updates_rt.ds = None;
    }

    /// Diagnostic Studio updates from its own GitHub releases: a check at each start, and Help ▸ Check for Updates.
    /// `version` is the release this build is (`0.21.1-ds.12`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn enable_ds_updates(&mut self, version: &str) {
        self.updates_rt.disabled = true;
        self.updates_rt.startup_check = false;
        self.updates_rt.ds = Some(crate::ds_update::DsUpdate::new(version));
    }
}

pub(crate) fn check(app: &mut FilmcraftApp) -> Result<Value, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled && app.updates_rt.ds.is_none() {
            return Err("Updates are managed by ArtCraft Launcher.".into());
        }
        app.updates_rt.check_requested = true;
        app.updates_rt.manual_window_open = true;
        if let Some(ctx) = &app.updates_rt.repaint {
            ctx.request_repaint();
        }
        Ok(Value::Null)
    }
    #[cfg(target_arch = "wasm32")]
    {
        app.updates_rt.manual_window_open = true;
        Ok(Value::Null)
    }
}

pub(crate) fn tick(app: &mut FilmcraftApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let rt = &mut app.updates_rt;
        rt.repaint = Some(ctx.clone());
        if let Some(ds) = &mut rt.ds {
            if std::mem::take(&mut rt.check_requested) {
                ds.check(ctx, true);
            } else {
                ds.check_at_start(ctx);
            }
            return;
        }
        if rt.disabled {
            return;
        }
        if std::mem::take(&mut rt.check_requested) {
            rt.updater.check_now();
        } else if rt.startup_check {
            rt.updater.check_at_start();
        }
        rt.updater.tick(ctx);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (app, ctx);
}

pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.ds.is_some() {
            ds_prompt(app, ui);
            return;
        }
        if app.updates_rt.disabled {
            return;
        }
        let ctx = &ui.ctx().clone();
        // The restart helper is scheduled before the app closes, so no update starts over unsaved work.
        let clean = !app.session.is_dirty();
        let rt = &mut app.updates_rt;
        let action = rt.updater.run(&mut rt.dialogs, clean);
        let status = rt.status_override.as_ref().unwrap_or_else(|| rt.updater.status());
        rt.manual_window_open = result_window_open(rt.manual_window_open, status, rt.check_requested);
        sync_check_dialog(rt);
        // Production's update dialogs stood their buttons at the end edge, the main one filled.
        craft::ui::runtime::env::with_env(
            ui,
            |overrides| {
                overrides.values.set(craft::ui::sections::DialogFooterLook::End);
            },
            |ui| rt.dialogs.run(ui),
        );
        if let Some(result) = rt.dialogs.take::<UpdateCheckDialog>() {
            match result.ok() {
                Some(CheckChoice::CheckAgain | CheckChoice::CheckNow) => rt.check_requested = true,
                // The next pass's `run` asks the window to close once nothing is unsaved.
                Some(CheckChoice::RestartToUpdate) => {
                    rt.updater.restart_to_update();
                    ctx.request_repaint();
                }
                // OK, Esc and the close box: a held status goes, else the updater's.
                _ => {
                    rt.manual_window_open = false;
                    if rt.status_override.take().is_none() {
                        rt.updater.dismiss_status();
                    }
                }
            }
        }
        // The dialogs' release-notes links go through `Cx::open_url` into the frame's open
        // requests, which `links::drain_open_requests` runs; only the updater's own action is
        // handed over here.
        match action {
            Action::OpenUrl(url) => crate::links::open(app, ctx, &url),
            Action::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    if app.updates_rt.manual_window_open {
        use craft::ui::contract::Bind;
        use craft::ui::dialog::Prompt;
        use craft::ui::sections::{DialogRole, FooterButton};

        let mut still_open = true;
        let shown = Prompt::new(tl!("FilmCraft Updates"), tl!("Update check is not supported in the web browser."))
            .automation_key("updates.unsupported")
            .opened(Bind::bound(&mut still_open))
            .answers([FooterButton::new(tl!("OK"), DialogRole::Accept)])
            .show(ui);
        if shown.picked.is_some() || shown.closed.is_some() || !still_open {
            app.updates_rt.manual_window_open = false;
        }
    }
}

/// Diagnostic Studio's update prompt: the offer at start, the download's progress, and the answer to
/// Help ▸ Check for Updates.
#[cfg(not(target_arch = "wasm32"))]
fn ds_prompt(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    use crate::ds_update::{State, installs_itself};
    use craft::ui::dialog::Prompt;
    use craft::ui::sections::{DialogRole, FooterButton};

    let ctx = ui.ctx().clone();
    let dirty = app.session.is_dirty();
    let Some(ds) = app.updates_rt.ds.as_mut() else { return };
    if !ds.wants_prompt() {
        return;
    }
    let title = tl!("Diagnostic Studio Updates").to_string();
    let state = ds.state();
    let (prompt, kind) = match &state {
        State::Idle | State::Checking => (Prompt::new(title, tl!("Checking for updates…").to_string()), Kind::Close),
        State::UpToDate => (Prompt::new(title, tlf!("You have the newest version of Diagnostic Studio ({version}).", version = ds.version())), Kind::Close),
        State::Failed(error) => (Prompt::new(title, tl!("The update could not be checked or installed.").to_string()).paragraph(error.clone()), Kind::Close),
        State::Available { release, version, asset } => {
            let mut prompt = Prompt::new(
                tl!("An update is available").to_string(),
                tlf!("Diagnostic Studio {new} is available. You have {old}.", new = version, old = ds.version()),
            );
            let notes: String = crate::ds_update::whats_new(&release.notes).chars().take(1500).collect();
            if !notes.trim().is_empty() {
                prompt = prompt.paragraph(notes);
            }
            if asset.is_some() && installs_itself() {
                prompt = prompt.note(if cfg!(windows) {
                    tl!("Update now downloads it, closes Diagnostic Studio, installs it over this copy and opens the new version. Nothing to uninstall.")
                        .to_string()
                } else {
                    tl!("Update now downloads the installer and opens it.").to_string()
                });
                if dirty {
                    prompt = prompt.note(tl!("Save your project first: the update closes the app.").to_string());
                }
                (prompt, Kind::Offer { install: true, url: release.html_url.clone() })
            } else {
                (prompt.note(tl!("Download the installer from the release page.").to_string()), Kind::Offer { install: false, url: release.html_url.clone() })
            }
        }
        State::Downloading { version, done, total } => {
            let percent = if *total > 0 { done.saturating_mul(100) / total } else { 0 };
            (Prompt::new(title, tlf!("Downloading Diagnostic Studio {version}… {percent}%", version = version, percent = percent)), Kind::Hide)
        }
        State::Installing { version } => {
            let text = if cfg!(windows) {
                tlf!("Installing Diagnostic Studio {version}. The app closes now and opens again when the update is installed.", version = version)
            } else if cfg!(target_os = "macos") {
                tl!("The disk image is open: drag Diagnostic Studio into Applications, replace the old copy, then open it again.").to_string()
            } else {
                tl!("The package is open in your software installer: install it, then open Diagnostic Studio again.").to_string()
            };
            if cfg!(windows) && !ds.close_wanted {
                ds.close_wanted = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            (Prompt::new(title, text), Kind::Close)
        }
    };
    let answers: Vec<FooterButton> = match &kind {
        Kind::Close => vec![FooterButton::new(tl!("OK").to_string(), DialogRole::Accept).key("ok")],
        Kind::Hide => vec![FooterButton::new(tl!("Hide").to_string(), DialogRole::Cancel).key("hide")],
        Kind::Offer { install: true, .. } => vec![
            FooterButton::new(tl!("Update now").to_string(), DialogRole::Accept).key("update").stays_open(true),
            FooterButton::new(tl!("Later").to_string(), DialogRole::Cancel).key("later"),
        ],
        Kind::Offer { install: false, .. } => vec![
            FooterButton::new(tl!("Open the release page").to_string(), DialogRole::Accept).key("download"),
            FooterButton::new(tl!("Later").to_string(), DialogRole::Cancel).key("later"),
        ],
    };
    let out = craft::ui::runtime::env::with_env(ui, crate::panels::dialogs::small_window, |ui| prompt.automation_key("updates.ds").answers(answers).show(ui));
    let Some(ds) = app.updates_rt.ds.as_mut() else { return };
    match (kind, out.picked) {
        (Kind::Offer { install: true, .. }, Some(0)) => {
            if dirty {
                app.ui.status = tl!("Save your project first: the update closes the app.").to_string();
            } else {
                ds.install(&ctx);
            }
        }
        (Kind::Offer { install: false, url }, Some(0)) => {
            ds.later();
            crate::links::open(app, &ctx, &url);
        }
        (Kind::Offer { .. }, _) if out.closed.is_some() => ds.later(),
        (Kind::Hide, _) | (Kind::Close, _) if out.picked.is_some() || out.closed.is_some() => ds.later(),
        _ => {}
    }
}

/// What the Diagnostic Studio prompt offers.
#[cfg(not(target_arch = "wasm32"))]
enum Kind {
    Close,
    Hide,
    Offer { install: bool, url: String },
}

/// Whether the check result dialog shows this frame. It answers Help ▸ Check for Updates until the
/// requested check ends, and it shows whenever the status is not idle: at the first start after an
/// update, the check at start leaves `Updated` or `InstallFailed`. A check that finds a release
/// leaves the status idle and the startup prompt takes over, so the dialog closes then.
#[cfg(not(target_arch = "wasm32"))]
fn result_window_open(open: bool, status: &Status, check_requested: bool) -> bool {
    !matches!(status, Status::Idle) || (open && check_requested)
}

/// Opens the check result dialog on the host while it should show and feeds it the updater's
/// status, or closes it once it should not.
#[cfg(not(target_arch = "wasm32"))]
fn sync_check_dialog(rt: &mut Runtime) {
    use craft::ui::dialog::StackDialog;
    if !rt.manual_window_open {
        if let Some(id) = rt.dialogs.get::<UpdateCheckDialog>().map(StackDialog::id) {
            rt.dialogs.close_by_id(id);
        }
        return;
    }
    let status = rt.status_override.clone().unwrap_or_else(|| rt.updater.status().clone());
    if let Some(dialog) = rt.dialogs.get_mut::<UpdateCheckDialog>() {
        dialog.set_status(status);
    } else {
        let mut dialog = UpdateCheckDialog::new(env!("CARGO_PKG_VERSION"));
        dialog.set_status(status);
        rt.dialogs.open(dialog);
    }
}

/// Starts an update that waits for the app to exit. Called from `on_exit`; dropping the updater
/// does the same, and later calls do nothing.
pub(crate) fn exiting(app: &mut FilmcraftApp) {
    #[cfg(not(target_arch = "wasm32"))]
    app.updates_rt.updater.start_pending_update();
    #[cfg(target_arch = "wasm32")]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offers `release` and returns once its prompt is open. The updater reads the installed
    /// files for an offer on a thread of its own and does not wake the UI when it answers: each
    /// tick polls for the answer, so the test ticks until the prompt opens, and fails rather than
    /// waits forever if the answer never comes. A copy the launcher manages ignores the offer and
    /// fails the test.
    #[cfg(not(target_arch = "wasm32"))]
    fn offer_and_wait(updater: &mut Updater, release: craft::update::Release) {
        let ctx = egui::Context::default();
        updater.offer(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !updater.prompt_open() {
            // `offer`, and the tick that takes the thread's answer, read the launcher's choice: a
            // managed copy opens no prompt, and no further answer would come.
            assert!(updater.managed().is_none(), "the launcher manages this copy, so it ignored the offer");
            assert!(std::time::Instant::now() < deadline, "the offer's inspection never answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
            updater.tick(&ctx);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn update_notes_link_reaches_the_desktop_host() {
        use craft::ui::runtime::open::OpenRequest;
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        let url = "https://github.com/storytold/filmcraft/releases/tag/v99.0.0";
        offer_and_wait(
            &mut app.updates_rt.updater,
            craft::update::Release { tag: "v99.0.0".into(), version: craft::update::parse_version("99.0.0"), html_url: url.into(), ..Default::default() },
        );
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |app: &mut FilmcraftApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut app, vec![]);
        let output = frame(&mut app, vec![]);
        let link = craft::update::stack_dialogs::UpdateWords::default().whats_new.as_str().to_owned();
        fn position(shape: &egui::Shape, link: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| position(shape, link)),
                egui::Shape::Text(t) if t.galley.text() == link => Some(t.pos + t.galley.rect.center().to_vec2()),
                _ => None,
            }
        }
        let at = output.shapes.iter().find_map(|shape| position(&shape.shape, &link)).expect("update notes link");
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        // Each `frame` starts with `before_input`, which takes the previous frame's output and
        // drains it: the click's request is still unread right after its own frame, and no
        // later frame runs, so nothing is opened for real.
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let opened: Vec<Option<String>> = craft::ui::runtime::frame::take_output(&ctx)
            .opened
            .into_iter()
            .map(|request| match request {
                OpenRequest::Url { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(opened, [Some(url.to_string())]);
    }

    /// Every status but Idle opens the result dialog by itself; Idle keeps it open only while a
    /// requested check is still queued.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn result_window_shows_every_status_but_idle() {
        let shown = [
            Status::Checking,
            Status::UpToDate,
            Status::Failed("offline".into()),
            Status::Installing,
            Status::Ready,
            Status::Managed,
            Status::Updated("1.2.3".into()),
            Status::InstallFailed("access denied".into()),
        ];
        for status in &shown {
            assert!(result_window_open(false, status, false), "{status:?} opens the dialog without a requested check");
        }
        assert!(!result_window_open(false, &Status::Idle, false));
        assert!(!result_window_open(true, &Status::Idle, false), "a check that found a release closes it");
        assert!(result_window_open(true, &Status::Idle, true), "a queued check keeps it open");
        assert!(!result_window_open(false, &Status::Idle, true), "a queued check does not open it");
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nightly_tests {
    /// A Nightly build is updated by ArtCraft Launcher: the stable updater must not run, and a
    /// manual check says so instead of offering a release from another channel.
    #[test]
    fn a_nightly_app_never_asks_the_stable_updater() {
        let mut app = crate::FilmcraftApp::new(filmcraft_engine::Session::default(), &egui::Context::default());
        app.set_startup_update_check(true);
        app.disable_updates();
        assert!(super::check(&mut app).unwrap_err().contains("ArtCraft Launcher"));
    }
}
