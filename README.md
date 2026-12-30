<div align="center">
  <img src="docs/images/logo.png" width="96" height="96" alt="BLJ Tools Logo" />
  <h1>blj - tools</h1>
  <p><strong>A 100% Native Rust Liquid Glass Shell, Dynamic Now Bar &amp; Windows 11 Customization Suite</strong></p>
  <p>
    <img src="https://img.shields.io/badge/Built%20with-Rust-orange?style=for-the-badge&logo=rust" alt="Built with Rust" />
    <img src="https://img.shields.io/badge/Windows-11%20%2F%2010-0078D6?style=for-the-badge&logo=windows11&logoColor=white" alt="Windows 11 / 10" />
    <img src="https://img.shields.io/badge/Renderer-Direct2D%20%2F%20DirectComposition-9D7AFF?style=for-the-badge" alt="Direct2D / DirectComposition" />
    <img src="https://img.shields.io/badge/Idle%20CPU-~0%25-22C55E?style=for-the-badge" alt="Idle CPU ~0%" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-All%20Rights%20Reserved-blue?style=for-the-badge" alt="All Rights Reserved License" /></a>
  </p>
  <p>
    <a href="#-installation"><strong>Download &amp; Install</strong></a> ·
    <a href="#-visual-showcase"><strong>Visual Showcase</strong></a> ·
    <a href="#-setup-guides"><strong>2-Way Calendar &amp; Spotify</strong></a> ·
    <a href="#%EF%B8%8F-keyboard-shortcuts"><strong>Shortcuts</strong></a>
  </p>
</div>

<br />

<div align="center">
  <img src="docs/images/bar_hero.png" width="100%" alt="BLJ Glass Shell Symmetrical Floating Bar" />
  <br />
  <sub><em>Symmetrical Liquid Glass Island Bar — dead-center Now Bar, uniform 8px spacing, live telemetry, compact GitHub branch badge, unclipped clock &amp; circular frosted Wallpaper pill.</em></sub>
</div>

---

## ✨ Visual Showcase

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/now_bar.jpg" width="100%" alt="Expanded Now Bar with Live Audio Waveform & Stash" />
      <p align="center"><strong>Dynamic Now Bar &amp; Live Audio Waveform</strong><br /><sub>Album-tinted real-time audio hills, 2-finger player switching (Spotify, PotPlayer, Chrome), optional live Spotify queue, Clipboard Stash, To-Do &amp; Notifications.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/settings_ui.png" width="100%" alt="Unified Liquid Glass Settings UI" />
      <p align="center"><strong>Unified Liquid Glass Control Panel</strong><br /><sub>Instant glass tinting, custom <code>.ttf</code>/<code>.otf</code> fonts, Bar Island Order editor, Max Pills Per Side cap, Floating vs. Inline expansion, and Genie window animations.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/github_snake.jpg" width="100%" alt="Live 60fps GitHub Contribution Snake" />
      <p align="center"><strong>Live 60fps GitHub Contribution Snake</strong><br /><sub>Real-time animated contribution snake matching your GitHub profile palette, with today/week/streak stats and 1-click GitHub launch.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/calendar_tasks.png" width="100%" alt="2-Way Calendar & Schedule Panel" />
      <p align="center"><strong>2-Way Google Calendar &amp; Quick-Add Tasks</strong><br /><sub>Add events directly from the bar with natural dates/times and sync them straight to your phone via 1-Click Apps Script or OAuth2 PKCE.</sub></p>
    </td>
  </tr>
</table>

---

## 🚀 Why Native Rust + DirectComposition?

| Feature | **blj - tools** | Typical Electron / WebView Shells |
| :--- | :--- | :--- |
| **Idle CPU Usage** | **~0% CPU** (event-driven wakeups, sleeps between frames) | 2–8% constant background polling |
| **Frame Rate** | **60–360 Hz** hardware-accelerated Direct2D + DirectComposition | Often capped or janky under load |
| **Installer Size** | **~13 MB** single zero-admin `.exe` (no runtime deps) | 120–300+ MB Chromium bundle |
| **Safety & Reversibility** | **Zero Admin / HKCU only** — 1-click *Quit &amp; Restore Windows* | Often modifies system files |

### Key Capabilities
- **Symmetrical Island Bar (`blj-shell.exe`)**: Dead-center **Now Bar** (`Island::Pill`), **4 separate hardware telemetry pills** (Memory, Processor, Disks, Network), compact themed **GitHub** pill, circular frosted **Wallpaper** gallery switcher, **Screen Time**, and a **3-section Apps dock** (permanent pins + open windows + overflow).
- **Floating Panels or Inline Expansion**: Toggle **Floating panels** in **Settings → Bar** to either smoothly expand any pill inline on the bar or float it cleanly without shifting icons.
- **AirDrop-Style Quick Share Takeover**: Drag files onto the bar or send via Google Quick Share — live progress streams right in the centered Now Bar with instant cancel (`×`), background music switching, and 8-second auto-dismiss on received files.
- **Win11 XAML Visual Tree Glass & Desktop Widgets (`blj-toolbox.exe`)**: Optional Liquid Glass for Task View / 3-finger switcher & Tray Overflow (`blj_xaml_tap.dll`), floating desktop Clock & Hardware HUD, and auto-pausing Live Video Wallpaper (`WorkerW`).

---

## 📦 Installation

### Option 1: 1-Click Standalone Installer (Recommended)
1. Download [**`BLJ-Tools-Setup.exe`**](https://github.com/bishenjayawardhana/BLJ-Tools/releases/latest/download/BLJ-Tools-Setup.exe) (or view the [Latest Release](https://github.com/bishenjayawardhana/BLJ-Tools/releases/latest)).
2. Run **`BLJ-Tools-Setup.exe`** — **no Administrator / UAC prompt required**.
   - Installs cleanly into `%LOCALAPPDATA%\BLJ_Tools\`.
   - Registers **BLJ Tools** in Start Menu and Windows Settings → Installed Apps (supports `--quiet` and `--uninstall`).

### Option 2: Portable ZIP (No Installer)
1. Download [**`BLJ-Tools-Portable.zip`**](https://github.com/bishenjayawardhana/BLJ-Tools/releases/latest/download/BLJ-Tools-Portable.zip) (or browse the [Latest Release](https://github.com/bishenjayawardhana/BLJ-Tools/releases/latest)).
2. Extract anywhere and launch `blj-shell.exe` or `blj-toolbox.exe`.

---

## ⚙️ Setup Guides

<details>
<summary><strong>📅 2-Way Google Calendar Setup (60-Second Apps Script Bridge or OAuth2 PKCE)</strong></summary>
<br />

BLJ Glass Shell reads `.ics` calendar feeds out of the box and supports **2-way event creation** (events added on PC sync directly to your phone). Open **Settings → Weather and accounts → Google Calendar (2-Way Sync)**:

#### Method A: 1-Click Apps Script Bridge (Recommended — 60 Seconds, Zero Cloud Console)
1. Click **`Copy script`** next to **Copy 1-Click Apps Script Bridge** in BLJ Settings.
2. Open [script.google.com](https://script.google.com) → **New project**, paste the script, and save.
3. Click **Deploy → New deployment → Web app**:
   - **Execute as:** `Me`
   - **Who has access:** `Anyone` (only you hold the private deployment URL)
4. Authorize Google Calendar access once and copy the generated `https://script.google.com/macros/s/…/exec` URL.
5. Paste the URL into **Or 1-Click Apps Script URL** in BLJ Settings and press Enter.

#### Method B: Direct Google Cloud OAuth2 PKCE
1. Open [Google Cloud Console](https://console.cloud.google.com/) → enable **Google Calendar API**.
2. Create an **OAuth client ID** (Application type: **Desktop app**) and copy your **Client ID** &amp; **Client Secret** into BLJ Settings.
3. > **💡 Pro Tip (Never-Expiring Tokens):** In **OAuth consent screen**, click **Publish App** (leave unverified — no Google review is needed for personal use) so Google issues long-lived refresh tokens instead of expiring after 7 days in Testing mode!
4. Click **`Connect`** — tokens are encrypted locally via **Windows DPAPI**.

</details>

<details>
<summary><strong>🎵 Optional: Spotify Live Queue Setup (PKCE OAuth2)</strong></summary>
<br />

Display your real upcoming Spotify queue inside the expanded Now Bar media drawer:
1. Open the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) and create an app.
2. Add this **Redirect URI**:
   ```text
   http://127.0.0.1:43821/callback
   ```
3. Paste your **Client ID** into **Settings → Weather and accounts → Spotify (Live Queue)** and click **`Connect`**.

</details>

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Win` | Open Start &amp; Spotlight Search |
| `Win + 1…9` | Open or focus pinned / running app |
| `Win + Shift + 1…9` | Launch a new window of that app |
| `Win + A` | Quick Settings Control Center |
| `Win + B` | System Tray / Background Apps |
| `Win + V` | Visual Clipboard Stash |
| `Alt + Tab` | Live Window Switcher (type to filter, `Del` closes) |
| `Esc` | Close active panel |

---

## 🔒 Privacy &amp; License
- **100% Local &amp; Private**: No telemetry, no analytics, no accounts required. Settings, clipboard stash, todos, and screen time stay exclusively on your PC (`%LOCALAPPDATA%\BLJ_Glass\` and `%APPDATA%\BLJ_Tools\`).
- **License**: Copyright © 2026 Bishen Jayawardhana. All rights reserved. Free for personal, non-commercial use of official compiled releases — see [LICENSE](LICENSE) for full terms and `blj - ` branding protection. Independent project, not affiliated with Microsoft, Google, or Spotify.
