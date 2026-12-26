# BLJ Tools — Versioning & Release Guide

This repository uses **Semantic Versioning (`MAJOR.MINOR.PATCH`)** starting from the current base version.

## Current Base Version

| Component | Manifest | Current Base Version |
| :--- | :--- | :--- |
| **BLJ Tools (Workspace)** | `Cargo.toml` (`[workspace.package]`) | `0.1.0` |
| **BLJ Glass Shell** | `blj-shell/Cargo.toml` (`[workspace.package]`) | `0.5.0` |

> **Tip:** Both `Cargo.toml` and `blj-shell/Cargo.toml` drive the Windows PE `FileVersion` / `ProductVersion` metadata automatically at build time. Keep `0.1.0` as the BLJ Tools base version and bump according to the rules below.

---

## When to Bump Each Level

### 1. `PATCH` (`0.1.0` → `0.1.1`)
Bump **PATCH** for backwards-compatible fixes and optimizations that do not add major new features:
- Bug fixes (e.g., animation glitches, tray/focus bugs, auto-hide edge cases, widget layering fixes)
- Memory usage reductions, CPU/GPU idle-loop optimizations, and responsiveness improvements
- Minor UI alignment, spacing, wording, or theme/contrast polish
- Dependency updates or build/installer script fixes without user-facing feature changes

### 2. `MINOR` (`0.1.x` → `0.2.0`, reset `PATCH` to `0`)
Bump **MINOR** for new backwards-compatible capabilities and noticeable feature additions:
- New user-facing features (e.g., new taskbar islands, media visualizer upgrades, Quick Share, Start menu modules)
- New desktop widgets, live wallpaper modes, or Win11 tweaks
- New settings or toggles in `blj-toolbox` that preserve compatibility with existing `config.toml` files
- Significant UX redesigns of an existing panel or workflow

### 3. `MAJOR` (`0.x.y` → `1.0.0`, reset `MINOR` and `PATCH` to `0`)
Bump **MAJOR** for milestone or breaking releases:
- Graduating from `0.x.y` development builds to the first stable `1.0.0` release
- Breaking changes to `config.toml` schema/paths that require manual migration or drop backwards compatibility
- Complete architectural rewrites or removal of major existing features

---

## Version Bump Checklist

1. **Update version number(s):**
   - Edit `version = "X.Y.Z"` under `[workspace.package]` in `Cargo.toml`.
   - If `blj-shell` changed, update `version = "X.Y.Z"` under `[workspace.package]` in `blj-shell/Cargo.toml` (or align both to the same version if desired).
2. **Verify tests & build release artifacts:**
   ```powershell
   .\scripts\build-release.ps1
   ```
3. **Commit and tag the release:**
   ```powershell
   git add Cargo.toml blj-shell/Cargo.toml
   git commit -m "chore: bump version to vX.Y.Z"
   git tag -a vX.Y.Z -m "BLJ Tools vX.Y.Z"
   ```
