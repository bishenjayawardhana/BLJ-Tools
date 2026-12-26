# BLJ Tools (`BLJ-Tools`)

A lightweight, 100% native **Rust** all-in-one Windows 10/11 desktop customization, hardware monitoring, and system tweaking suite — built as a clean, 100% English, zero-bloat counterpart to CTM Tools (*CTM工具*).

## Core Modules
- **Taskbar & Multi-Surface Shell Beautifier (`blj-toolbox.exe`):**
  - Style your native Windows 10/11 **Taskbar**, **Start Menu**, **Search Window**, **Quick Settings / Notifications**, and **System Tray Popup** with **Normal**, **Clear**, **Blur**, **Acrylic**, **Opaque**, or **Dynamic Per-State Mode** (Desktop Clear → Floating Blur → Maximized Acrylic).
- **Live Hardware Monitor + Inline Taskbar Strip:**
  - Real-time **CPU %**, **RAM GB/%**, **GPU % & Temperature**, **Network Download/Upload Speed**, **Disk C:**, **Battery % / AC**, and **Uptime** — plus a 1-click color-coded click-through **Taskbar Hardware Strip** pinned right next to the System Tray.
- **Desktop & Live Video Wallpaper Engine (`WorkerW`):**
  - 1-click **Hide / Show Desktop Icons** and drag-and-drop **MP4 / WebM Live Wallpaper** hosted behind desktop icons.
- **Safe Reversible Windows 10/11 Tweaks (Zero Admin / HKCU):**
  - Classic Win10 right-click menu, Disable Bing Search & Ads, Show File Extensions, Show Hidden Files, Dark Mode, DWM Transparency Effects, Hide Taskbar Widgets, Disable Lock Screen Ads, **Restart Explorer**, and **Restore Defaults**.
- **Optical Liquid Glass Dock & Spotlight (`blj-launcher.exe`):**
  - Optional macOS-style floating Liquid Glass Dock (Snell refraction, Cauchy chromatic dispersion, APCA adaptive contrast, Auto-Hide / Smart Hide) + `Alt+Space` Spotlight launcher.
- **Native GPU File Explorer + Offline Converter (`blj-files.exe`):**
  - Fast multi-tab File Explorer with built-in offline batch conversion (`PNG`, `JPEG`, `WebP`, `BMP`, `ZIP`, `MP4`, `MP3`, `WAV`).

## Quick Start & Building the Installer

```powershell
# Launch BLJ Tools Control Panel
.\scripts\dev.ps1

# Run all unit tests
.\scripts\dev.ps1 test

# Build optimized release binaries + standalone zero-admin installer (dist\BLJ-Tools-Setup.exe)
.\scripts\build-release.ps1
```

### 1-Click Installer (`dist\BLJ-Tools-Setup.exe`)
- **Zero admin / UAC required:** Installs cleanly into `%LOCALAPPDATA%\BLJ_Win\`.
- **Start Menu & Installed Apps integration:** Adds **BLJ Tools** to Start Menu and Windows Settings → Installed Apps (with clean `--uninstall`).
