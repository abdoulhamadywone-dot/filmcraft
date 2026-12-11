//! Diagnostic Studio's own updates: at each start the app asks its GitHub repository for the newest release, and when
//! that release is newer it offers it in a prompt. Update downloads the installer for this system, checks it against
//! the release's published SHA-256, and then:
//!
//! - **Windows:** runs the installer silently over this copy (same install folder, for this account or for every
//!   account as it was installed), closes the app, and the installer starts the new version when it is done. Nothing
//!   to uninstall, no wizard to click through.
//! - **macOS:** opens the downloaded disk image, for the app to be dragged over the old one.
//! - **Linux:** opens the downloaded package in the system's software installer.
//!
//! FilmCraft's own updater (`craft::update::updater`) replaces only code-signed Windows copies and FilmCraft's
//! package formats; Diagnostic Studio ships an unsigned Inno Setup installer, so it updates through this module,
//! which reuses the shared crate's GitHub client, release parsing, checksum-verified download and version order.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use craft::update::http::{Fetched, Transfer};
use craft::update::release::parse_sha256sums;
use craft::update::{Asset, Http, Release, Stop, Version, is_newer, parse_github_release, parse_version};

/// The repository Diagnostic Studio's releases are published in.
pub const REPO: &str = "abdoulhamadywone-dot/filmcraft";
/// The tag prefix of Diagnostic Studio's releases (`ds-v0.21.1-ds.12`).
const TAG_PREFIX: &str = "ds-v";
/// The name of the program in a Windows installation; any other name is a build the installer did not make.
#[cfg(windows)]
const INSTALLED_EXE: &str = "Diagnostic Studio.exe";

/// Where the update flow is.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Nothing asked yet.
    Idle,
    /// Asking GitHub for the newest release.
    Checking,
    /// This copy is the newest release.
    UpToDate,
    /// A newer release, and the installer for this system.
    Available { release: Box<Release>, version: String, asset: Option<Asset> },
    /// Downloading the installer.
    Downloading { version: String, done: u64, total: u64 },
    /// The installer is running, or was opened; the app should close.
    Installing { version: String },
    /// The check or the update failed.
    Failed(String),
}

/// Diagnostic Studio's updater: its state, shared with the check's and the download's threads.
pub struct DsUpdate {
    version: String,
    state: Arc<Mutex<State>>,
    /// The prompt is open (an offer at start, or Help ▸ Check for Updates).
    pub(crate) open: bool,
    /// The user asked for this check (Help ▸ Check for Updates), so "up to date" and failures are shown too.
    asked: bool,
    started: bool,
    /// The user put the offer off until the next start (Later).
    asked_later: bool,
    /// The installer started: close the app once the prompt has said so.
    pub(crate) close_wanted: bool,
}

impl DsUpdate {
    /// An updater for this build, which reports `version` (`0.21.1-ds.12`).
    pub fn new(version: &str) -> Self {
        Self {
            version: version.to_owned(),
            state: Arc::new(Mutex::new(State::Idle)),
            open: false,
            asked: false,
            started: false,
            asked_later: false,
            close_wanted: false,
        }
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set(state: &Mutex<State>, value: State, ctx: &egui::Context) {
        *state.lock().unwrap_or_else(PoisonError::into_inner) = value;
        ctx.request_repaint();
    }

    /// The check at start: once per run.
    pub fn check_at_start(&mut self, ctx: &egui::Context) {
        if !self.started {
            self.started = true;
            self.check(ctx, false);
        }
    }

    /// Asks GitHub for the newest release; `asked`: the user asked, so the prompt also shows the answer when there
    /// is nothing to install.
    pub fn check(&mut self, ctx: &egui::Context, asked: bool) {
        self.asked = asked;
        if asked {
            self.open = true;
            self.asked_later = false;
        }
        if matches!(self.state(), State::Checking | State::Downloading { .. } | State::Installing { .. }) {
            return;
        }
        Self::set(&self.state, State::Checking, ctx);
        let (state, waker, version) = (Arc::clone(&self.state), ctx.clone(), self.version.clone());
        let spawned = std::thread::Builder::new().name("ds-update-check".into()).spawn(move || {
            let found = latest(&version);
            let next = match found {
                Ok(Some((release, v))) => State::Available { asset: pick(&release), version: v, release: Box::new(release) },
                Ok(None) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            Self::set(&state, next, &waker);
        });
        if let Err(e) = spawned {
            Self::set(&self.state, State::Failed(e.to_string()), ctx);
        }
    }

    /// Whether the prompt should show: always for an offer, and for the other answers when the user asked.
    pub fn wants_prompt(&mut self) -> bool {
        match self.state() {
            State::Available { .. } | State::Downloading { .. } | State::Installing { .. } => {
                if !self.open && !self.dismissed_offer() {
                    self.open = true;
                }
            }
            State::Idle | State::Checking | State::UpToDate | State::Failed(_) => {
                if !self.asked {
                    self.open = false;
                }
            }
        }
        self.open
    }

    fn dismissed_offer(&self) -> bool {
        self.asked_later
    }

    /// The user chose Later: the offer stays until the next start, and Help ▸ Check for Updates shows it again.
    pub fn later(&mut self) {
        self.open = false;
        self.asked = false;
        self.asked_later = true;
    }

    /// Downloads the installer and starts it (`Update`). The caller checked that no work is unsaved.
    pub fn install(&mut self, ctx: &egui::Context) {
        let State::Available { release, version, asset } = self.state() else { return };
        let Some(asset) = asset else { return };
        Self::set(&self.state, State::Downloading { version: version.clone(), done: 0, total: asset.size }, ctx);
        let (state, waker, own) = (Arc::clone(&self.state), ctx.clone(), self.version.clone());
        let spawned = std::thread::Builder::new().name("ds-update-install".into()).spawn(move || {
            let outcome = download(&own, &release, &asset, &version, &state, &waker).and_then(|file| run_installer(&file));
            let next = match outcome {
                Ok(()) => State::Installing { version },
                Err(e) => State::Failed(e),
            };
            Self::set(&state, next, &waker);
        });
        if let Err(e) = spawned {
            Self::set(&self.state, State::Failed(e.to_string()), ctx);
        }
    }
}

/// The newest release and its version, when it is newer than `running`.
fn latest(running: &str) -> Result<Option<(Release, String)>, String> {
    let http = Http::new(&format!("DiagnosticStudio/{running}"))?;
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let text = match http.get_api(&url, None)? {
        Fetched::Body { text, .. } => text,
        Fetched::NotFound => return Ok(None),
        Fetched::RateLimited { .. } => return Err("GitHub asks to wait before checking again; try again in an hour.".into()),
        _ => return Err("GitHub gave no answer.".into()),
    };
    let mut release = parse_github_release(&text, REPO)?;
    let Some(version) = release_version(&release.tag) else { return Ok(None) };
    let Some(current) = parse_version(running) else { return Ok(None) };
    if !is_newer(&version, &current) {
        return Ok(None);
    }
    // GitHub publishes each file's digest; `SHA256SUMS.txt` covers releases whose files have none.
    if release.assets.iter().any(|a| a.sha256.is_none())
        && let Some(sums) = release.sums_asset().cloned()
        && let Ok(Some(text)) = http.get_text(&sums.url)
    {
        release.apply_sums(&parse_sha256sums(&text));
    }
    Ok(Some((release, version.to_string())))
}

/// What the prompt shows of a release's notes: the list under « Nouveautés » (what changed), else nothing — the rest
/// of the notes is the download table, for the web page.
pub fn whats_new(notes: &str) -> String {
    let Some((_, after)) = notes.split_once("### Nouveautés") else { return String::new() };
    after.lines().map(str::trim).skip_while(|l| l.is_empty()).take_while(|l| l.starts_with("- ")).collect::<Vec<_>>().join("\n")
}

/// The version of a Diagnostic Studio release tag (`ds-v0.21.1-ds.12`).
pub fn release_version(tag: &str) -> Option<Version> {
    parse_version(tag.strip_prefix(TAG_PREFIX)?)
}

/// The installer for this system among the release's files.
fn pick(release: &Release) -> Option<Asset> {
    let suffix = if cfg!(windows) {
        "-windows-x64-setup.exe"
    } else if cfg!(target_os = "macos") {
        "-macos-universal.dmg"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "_amd64.deb"
    } else {
        return None;
    };
    release.assets.iter().find(|a| a.name.ends_with(suffix) && a.sha256.is_some()).cloned()
}

/// Whether this copy can install an update itself; otherwise the prompt offers the download page.
pub fn installs_itself() -> bool {
    #[cfg(windows)]
    {
        std::env::current_exe().ok().and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(INSTALLED_EXE))).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        cfg!(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))
    }
}

fn download(running: &str, release: &Release, asset: &Asset, version: &str, state: &Mutex<State>, ctx: &egui::Context) -> Result<PathBuf, String> {
    let http = Http::new(&format!("DiagnosticStudio/{running}"))?;
    let dir = std::env::temp_dir().join("DiagnosticStudio-updates").join(&release.tag);
    let file = dir.join(&asset.name);
    let sha = asset.sha256.clone().ok_or("The release publishes no checksum for this file.")?;
    let stop = Stop::default();
    http.download(&asset.url, &file, asset.size, &sha, &stop, &mut |t| {
        let (Transfer::Bytes { done, total } | Transfer::Reconnecting { done, total }) = t;
        DsUpdate::set(state, State::Downloading { version: version.to_owned(), done, total }, ctx);
    })?;
    Ok(file)
}

/// Starts the downloaded installer.
fn run_installer(file: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        // Inno Setup: no wizard, no prompts, install over this copy for the same accounts, then start the new version.
        let everyone = std::env::current_exe().ok().is_some_and(|exe| {
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
                .iter()
                .filter_map(|var| std::env::var_os(var))
                .any(|dir| !dir.is_empty() && exe.starts_with(PathBuf::from(dir)))
        });
        let scope = if everyone { "/ALLUSERS" } else { "/CURRENTUSER" };
        std::process::Command::new(file)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/SP-", scope])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("The installer could not start ({e})."))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(file).spawn().map(|_| ()).map_err(|e| format!("The disk image could not be opened ({e})."))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(file).spawn().map(|_| ()).map_err(|e| format!("The package could not be opened ({e})."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_release_counts_after_the_one_before_it() {
        let older = release_version("ds-v0.21.1-ds.9").unwrap();
        let newer = release_version("ds-v0.21.1-ds.10").unwrap();
        assert!(is_newer(&newer, &older), "ds.10 comes after ds.9");
        assert!(is_newer(&release_version("ds-v0.22.0-ds.1").unwrap(), &newer), "a FilmCraft version bump comes after");
        // a local build reports the workspace version, which no release replaces by itself
        assert!(!is_newer(&newer, &parse_version("0.21.1").unwrap()));
        assert!(release_version("v0.21.1").is_none(), "FilmCraft's own tags are not Diagnostic Studio releases");
    }

    #[test]
    fn the_prompt_shows_what_changed() {
        let notes = "**Diagnostic Studio 1**\n\n### Nouveautés\n- DS: Animations panel\n- DS: update from inside the app\n\n| Système | Fichier |";
        assert_eq!(whats_new(notes), "- DS: Animations panel\n- DS: update from inside the app");
        assert_eq!(whats_new("| Système | Fichier |"), "");
    }

    #[test]
    fn the_installer_for_this_system_needs_a_checksum() {
        let asset = |name: &str, sha: bool| Asset { name: name.into(), size: 1, url: String::new(), sha256: sha.then(|| "0".repeat(64)) };
        let names = ["DiagnosticStudio-1-windows-x64-setup.exe", "DiagnosticStudio-1-macos-universal.dmg", "diagnostic-studio_1_amd64.deb"];
        let release = Release { assets: names.iter().map(|n| asset(n, true)).collect(), ..Default::default() };
        let unsummed = Release { assets: names.iter().map(|n| asset(n, false)).collect(), ..Default::default() };
        if cfg!(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))) {
            assert!(pick(&release).is_some());
        }
        assert!(pick(&unsummed).is_none(), "a file without a published checksum is never installed");
    }
}
