# Diagnostic Studio installers

Diagnostic Studio is this repository's build of FilmCraft, by Diagnostic Production
(conception: Abdoulhamady Wone). It installs beside an official FilmCraft: its own name, app id
(`com.diagnosticproduction.studio`), install folder and settings folder.

`.github/workflows/diagnostic-studio.yml` builds the installers and publishes them on the
repository's Releases page:

| System  | File                                          | Built by            |
|---------|-----------------------------------------------|---------------------|
| Windows | `DiagnosticStudio-<version>-windows-x64-setup.exe` | `windows.iss` (Inno Setup) |
| macOS   | `DiagnosticStudio-<version>-macos-universal.dmg`   | `macos.sh`          |
| Linux   | `diagnostic-studio_<version>_amd64.deb`, `.tar.gz` | `linux.sh`          |

Run it from the repository's **Actions** tab ▸ *Diagnostic Studio installers* ▸ *Run workflow*, or
push a tag `ds-v<version>`. The installers are not signed with a paid certificate: Windows SmartScreen
asks to confirm ("More info" ▸ "Run anyway"), and macOS asks once (right-click the app ▸ Open).

The logo is drawn by `packaging/brand/make_logo.py`; `packaging/icons.sh` renders every icon size.
