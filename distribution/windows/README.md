# Windows Installer (`.msi`) Packaging — PaperCraft

PaperCraft publishes both native per-user **Windows Installer (`.msi`)** packages and standalone **portable (`.exe`)** binaries side by side:

| App | Installer | Portable |
|---|---|---|
| PaperCraft (Desktop) | `papercraft-windows-x86_64.msi` | `papercraft-windows-x86_64-portable.exe` |
| Paper Craft Sync (Tray) | `papercraft-server-windows-x86_64.msi` | `papercraft-server-windows-x86_64-portable.exe` |

## What the `.msi` Installer Configures

- **Per-user installation** under `%LOCALAPPDATA%\Programs\PaperCraft\` (and `PaperCraft Server\`) with zero UAC elevation prompt.
- **User data isolation:** Installed builds store notebooks and preferences under `%LOCALAPPDATA%\PaperCraft\library\` (and `%LOCALAPPDATA%\PaperCraft Server\`, the legacy folder retained for Paper Craft Sync), preserving user data across upgrades and uninstalls.
- **Start Menu & optional Desktop shortcuts** tagged with explicit `System.AppUserModel.ID` values (`AlyxLabs.PaperCraft` / `AlyxLabs.PaperCraftServer`).
- **Apps & Features registration** and clean uninstall removing binaries, shortcuts, `App Paths`, and file-association registry keys.
- **Per-user file associations** (`HKCU\Software\Classes` + `Capabilities` + `RegisteredApplications`):
  - Default handlers for `.pcraft`, `.ncraft`, `.pcraftpkg`, `.ncraftpkg`, and `.pcraftstickers`.
  - Optional **Open With** handler for `.pdf` without overwriting the user's default PDF viewer.
- **Single-instance file handoff** via a local named pipe when double-clicking files while PaperCraft is already open.

## Building Locally (WiX Toolset v5)

Install the .NET 8 SDK, then install the pinned WiX CLI and extensions:

```powershell
dotnet tool install --global wix --version 5.0.2
wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2
```

Generate installer bitmaps (only needed after logo changes):

```powershell
cargo xtask branding
```

Build both `.msi` packages into `target/msi/`:

```powershell
cargo xtask windows-msi
```

Useful flags:

```powershell
cargo xtask windows-msi --app papercraft --skip-build --bin-dir target/release --out-dir target/msi
cargo xtask windows-msi --app papercraft-server --version 0.17.0
```

## Portable vs. Installed Detection

- Standalone portable `.exe` files without markers keep saving data beside the `.exe` and self-updating in place.
- A `.papercraft-installed` marker file (`install_kind=msi`) written by the `.msi` (or a matching `InstallFolder` value in `HKCU`/`HKLM\Software\Alyx Labs\<App>`) switches the app to **Installed** mode.
- Placing a `portable.txt` file beside the executable always forces **Portable** mode.

## Dual-Channel Auto-Update Testing

`latest.json` keeps portable `.exe` entries under `assets` (100% compatible with older clients) and publishes `.msi` entries under `installer_assets`. Test both channels locally with `cargo xtask update-dev-server`:

```powershell
cargo xtask update-dev-server `
  --version 9.9.9 `
  --papercraft-bin target\release\papercraft.exe `
  --papercraft-msi target\msi\papercraft-windows-x86_64.msi
```

Run the test copy with:

```powershell
$env:PAPERCRAFT_UPDATE_MANIFEST_URL = "http://127.0.0.1:8799/latest.json"
$env:PAPERCRAFT_UPDATE_CURRENT_VERSION = "0.1.0"
$env:PAPERCRAFT_UPDATE_CHANNEL = "msi"   # or "portable"
```

