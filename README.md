<p align="center">
  <img src="docs/banner.png" alt="FlagPost — multi-account mail notifier for Windows and Linux, written in Rust" width="100%">
</p>

<p align="center">
  <b>A flag in your taskbar the moment new mail lands.</b><br>
  Lightweight tray notifier for Windows and Linux, for any number of IMAP accounts.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux-0078D6" alt="Platform: Windows 10 | 11 | Linux">
  <img src="https://img.shields.io/badge/built%20with-Rust-DEA584" alt="Built with Rust">
  <img src="https://img.shields.io/badge/license-MIT-00F5A0" alt="License: MIT">
</p>

<p align="center">
  <img src="docs/preview.png" alt="FlagPost preview" width="820">
</p>

---

## Why FlagPost?

Most mail clients are heavy, noisy or want to live in the foreground. FlagPost does one job and does it well: it sits in the notification area and tells you, at a glance, whether there is new mail — across **all** of your accounts.

| Flag | Meaning |
|---|---|
| 🟩 green | All good — accounts connected, no new mail |
| 🟥 red | New mail in at least one account |
| ⬜ grey, faded | Offline or no account set up yet |

## Features

- **Multiple accounts** — GMX, WEB.DE, IONOS, Gmail, Telekom, Yahoo, iCloud, Posteo, your own domain … all at once.
- **Instant push via IMAP IDLE** — the server tells FlagPost about new mail within seconds. No constant polling.
- **Auto-configuration** — type your e-mail address and FlagPost fills in server, port and webmail for 20+ providers. Custom domains are detected through their DNS MX record (IONOS, STRATO, Google Workspace, ALL-INKL, netcup …).
- **Secure by design**
  - TLS-only connections (port 993) — plaintext IMAP is never used
  - Passwords stored in the system keyring — **Windows Credential Manager** or **GNOME Keyring / KWallet** on Linux — never in a file
  - No telemetry, no tracking, no cloud
  - Read-only: FlagPost never changes, moves or deletes your mail
- **Desktop notifications** — sender and subject the moment a message arrives; click to open the inbox. They fade out by themselves after a few seconds while the flag stays red.
- **Preview in the menu** — the latest unread messages (sender — subject) right under each account; click one to open the inbox. Can be hidden, e.g. for screen sharing.
- **Sound on new mail** — uses the system “new mail” sound; can be switched off.
- **One-click inbox** — left-click opens your webmail or mail client and resets the flag.
- **Tiny footprint** — native Rust binary, no runtime, no Electron, a few MB of RAM.
- **Autostart** — optional, per user, no admin rights required.
- **Windows and Linux** — same features on both; on Linux the flag lives in any tray that supports StatusNotifierItem (Cinnamon, KDE, XFCE, MATE, Budgie, GNOME with the AppIndicator extension).
- **English & German** — pick your language on first launch, switch anytime from the menu.

## Installation

- **Windows:** [Option A](#option-a--download-recommended) (download) or [Option B](#option-b--build-from-source) (build)
- **Linux:** [Option C](#option-c--linux-package-ubuntu--mint--debian) (package) or [Option D](#option-d--linux-build-from-source) (build)

### Option A — Download (recommended)

1. Go to **[Releases](https://github.com/DrZeroTrace/FlagPost/releases/latest)** and download `FlagPost.exe`.
2. Put it anywhere you like, e.g. `C:\Tools\FlagPost\`.
3. Double-click `FlagPost.exe` and pick your language. A flag appears in the notification area.

No installer, no admin rights, no dependencies — it's a single portable file.

> **SmartScreen:** FlagPost is not code-signed yet, so Windows may show *"Windows protected your PC"* on first launch.
> Click **More info → Run anyway**. If you prefer, build it yourself from source (Option B) — it's the same code.

### Option B — Build from source

**Requirements:** Windows 10/11 (64-bit), [Rust](https://rustup.rs), Microsoft C++ Build Tools.

1. Install the tools once (PowerShell):

   ```powershell
   winget install --id Rustlang.Rustup -e
   winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   winget install --id Git.Git -e
   ```

   Close and reopen PowerShell afterwards so the new tools are on your `PATH`.

2. Get the source:

   ```powershell
   git clone https://github.com/DrZeroTrace/FlagPost.git
   cd FlagPost
   ```

   Or click **Code → Download ZIP** on this page and extract it.

3. Build — double-click **`build.bat`**, or run:

   ```powershell
   cargo build --release
   ```

   The first build downloads dependencies and takes a few minutes. Afterwards **`FlagPost.exe`** is in the project folder.

> **Windows 11 tip:** new tray icons start hidden behind the `^` overflow arrow. To keep the flag visible, go to
> *Settings → Personalization → Taskbar → Other system tray icons* and switch **FlagPost** on.

### Option C — Linux package (Ubuntu · Mint · Debian)

1. Download `flagpost_<version>_amd64.deb` from **[Releases](https://github.com/DrZeroTrace/FlagPost/releases/latest)**.
2. Install it in a terminal:

   ```bash
   cd ~/Downloads
   sudo apt install ./flagpost_*_amd64.deb
   ```

   Keep the `./` in front of the file name. If a double-click installer (e.g. gdebi) hangs after the password prompt, close it and use this command instead.

3. Start **FlagPost** from the application menu (or run `flagpost`) and pick your language.

The package pulls in everything it needs (Ubuntu 22.04 / Mint 21 / Debian 12 or newer). Passwords go to the desktop keyring (GNOME Keyring on Ubuntu and Mint, KWallet on KDE).

<p align="center">
  <img src="docs/linux.png" alt="FlagPost on Linux: tray icon, menu with mail preview and notification" width="820">
</p>

### Option D — Linux: build from source

1. Install the tools once:

   ```bash
   sudo apt install -y build-essential pkg-config libdbus-1-dev git curl
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
   source "$HOME/.cargo/env"
   ```

   Fedora: `sudo dnf install gcc pkgconf-pkg-config dbus-devel git` · Arch: `sudo pacman -S base-devel dbus git`

2. Get the source and build:

   ```bash
   git clone https://github.com/DrZeroTrace/FlagPost.git
   cd FlagPost
   ./build.sh          # → ./flagpost
   ./build.sh deb      # optional: also build the .deb package
   ```

> **GNOME (vanilla):** GNOME hides tray icons by default. Ubuntu already ships the AppIndicator extension; on other
> distributions install *AppIndicator and KStatusNotifierItem Support* from extensions.gnome.org.

## First launch

On the first start FlagPost asks for your language — just click a flag. **Start with Windows** (Linux: **Start at login**) is pre-selected, so FlagPost will be there after every reboot.

<p align="center">
  <img src="docs/language-picker.png" alt="Language selection on first launch" width="560">
</p>

You can change both later: right-click the flag → **Sprache / Language** or **Start with Windows** / **Start at login**.

> Autostart points to where `FlagPost.exe` lives. Put it in a permanent folder (e.g. `C:\Tools\FlagPost\`) before the first launch.

## Setting up accounts

Right-click the flag → **Manage accounts …**

<p align="center">
  <img src="docs/accounts.png" alt="Account manager" width="680">
</p>

1. Click **+ Add account** and type your e-mail address — FlagPost detects the provider and fills in the server settings.
2. If your provider needs an app password, the yellow box links straight to the right page.
3. Enter the password and click **Save**. The connection is tested first; the flag updates within seconds.

Server, port, folder and the page opened on click can be changed under **Advanced**.

### Provider notes

> **Gmail and most big providers don't accept your normal password** in e-mail programs. Create an **app password** once and use that in FlagPost.
> Gmail: turn on 2-Step Verification, then open **https://myaccount.google.com/apppasswords**, name it `FlagPost`, click **Create** and paste the 16-character code.


| Provider | What you need |
|---|---|
| **GMX, WEB.DE, freenet** | Enable IMAP once in the webmail settings (*POP3/IMAP access*). |
| **Gmail, Yahoo, iCloud, AOL** | Create an **app password** in your account's security settings. |
| **Telekom (T-Online)** | Use the *password for e-mail programs*, not your login password. |
| **Outlook.com, Hotmail, Microsoft 365** | ❌ Not supported — Microsoft only allows OAuth2 sign-in for IMAP. |
| **Proton Mail** | ❌ Not supported — IMAP is only available through Proton Mail Bridge. |

## Notifications & tray menu

<p align="center">
  <img src="docs/notifications.png" alt="Notification and tray menu" width="680">
</p>

## Usage

| Action | Result |
|---|---|
| **Left-click** the flag | Opens the inbox of every account with new mail and resets the flag |
| **Right-click** the flag | Per-account overview with counts |
| Click an account in the menu | Opens that account's inbox |
| **Mark all as seen** | Resets the flag without opening anything |
| **Check now** | Checks all accounts immediately |
| **Start with Windows** | Toggles autostart |
| **Notifications** | Desktop notification with sender and subject |
| **Sound on new mail** | Plays the system “new mail” sound |
| **Preview in menu** | Shows sender and subject of the latest unread mails under each account |
| **Sprache / Language** | Switch between English and German |

### How often does it check?

| Situation | Behavior |
|---|---|
| Server supports IDLE (almost all do) | Notified within seconds of arrival |
| IDLE connection refresh | Every 25 minutes |
| Server without IDLE | Checks every 60 seconds |
| Connection lost | Retries after 5 s, backing off up to 5 min |
| Wrong password | No automatic retry — protects your account from lockout |

## Files & privacy

**Windows**

| What | Where |
|---|---|
| Account list (no passwords) | `%APPDATA%\Dr.ZeroTrace\FlagPost\config.toml` |
| Passwords | Windows Credential Manager → *Windows Credentials* → entries named `DrZeroTrace.FlagPost` |
| Autostart entry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` → `Dr.ZeroTrace FlagPost` |
| Notification registration | `HKCU\Software\Classes\AppUserModelId\DrZeroTrace.FlagPost` and `%LOCALAPPDATA%\Dr.ZeroTrace\FlagPost\flagpost.png` |

**Linux**

| What | Where |
|---|---|
| Account list (no passwords) | `~/.config/Dr.ZeroTrace/FlagPost/config.toml` |
| Passwords | Desktop keyring (Secret Service) → entries for `DrZeroTrace.FlagPost` — visible in *Passwords and Keys* (Seahorse) |
| Autostart entry | `~/.config/autostart/flagpost.desktop` |
| Notification icon | `~/.local/share/Dr.ZeroTrace/FlagPost/flagpost.png` |

FlagPost only ever talks to the IMAP servers you configure and to your DNS resolver (for provider detection). Nothing else.

## Uninstall

**Windows**

1. Right-click the flag → uncheck **Start with Windows** → **Quit**.
2. Delete `FlagPost.exe` (or the whole project folder).
3. Optional cleanup:
   - delete the folder `%APPDATA%\Dr.ZeroTrace\FlagPost`
   - remove the `DrZeroTrace.FlagPost` entries from the Windows Credential Manager
   - delete `%LOCALAPPDATA%\Dr.ZeroTrace\FlagPost` and the registry key `HKCU\Software\Classes\AppUserModelId\DrZeroTrace.FlagPost`

**Linux**

1. Right-click the flag → uncheck **Start at login** → **Quit**.
2. `sudo apt remove flagpost` (or delete the self-built `flagpost` file).
3. Optional cleanup: `rm -rf ~/.config/Dr.ZeroTrace/FlagPost ~/.local/share/Dr.ZeroTrace/FlagPost` and remove the `DrZeroTrace.FlagPost` entries in *Passwords and Keys*.

## Language

FlagPost speaks **English** and **German**. The choice is stored in `config.toml` and can be changed anytime via **Sprache / Language** in the tray menu.

## License

[MIT](LICENSE) © 2026 Dr.ZeroTrace
