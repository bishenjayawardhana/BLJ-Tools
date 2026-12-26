# BLJ_Win — Liquid Glass Launcher Research & Architecture Blueprint

> [!NOTE]
> This report distills the optical physics, UX/legibility principles (Apple's Liquid Glass HIG + APCA perceptual contrast), Windows native rendering architecture (DirectComposition + live desktop capture + context-aware state machine), and a 5-tier testing strategy for building **BLJ_Win** at ultra-low RAM (`< 20 MB`).

---

## 1. Why Real Liquid Glass Looks Different (Apple HIG & Optical Physics)

Most Windows "glass" apps (including IronBar) only apply a uniform Gaussian/Acrylic blur plus a flat 1px translucent border. Real **Liquid Glass** (as introduced in iOS 26 / macOS 26 Tahoe) behaves like a **physical curved lens** floating above the desktop.

### The 4 Optical Pillars
1. **Continuous-Curvature Squircle SDF & Edge Lensing (Snell's Law)**
   - A glass pill/panel is modeled with a **Signed Distance Field (SDF)** for continuous-curvature rounded corners (squircles, not circular arcs).
   - Near the center of the panel, the glass is nearly flat (minimal distortion so content behind stays recognizable).
   - Near the curved bevel edges, the surface normal tilts sharply; a displacement pass applies **Snell's Law** (Index of Refraction `IOR ≈ 1.45–1.50`) to physically **bend and compress** the wallpaper/window pixels behind the rim.
2. **Subtle Chromatic Dispersion (Cauchy Fringing)**
   - Light wavelengths refract at slightly different angles at thick curved edges (`IOR_R < IOR_G < IOR_B`), creating a subtle, natural prismatic glint along high-contrast edges—never an exaggerated rainbow, just enough to signal real glass depth.
3. **Fresnel Rim Reflection & Dynamic Specular Highlights**
   - Physical glass reflects more light at glancing angles (the **Fresnel effect**).
   - Instead of a static white 1px border, the rim brightness modulates dynamically based on the **ambient color/luminance behind it** and **cursor proximity / virtual light angle**, so moving the mouse across the launcher or dock causes light to glide across the glass edge.
4. **Dual-Pass Kawase Blur + Vibrancy Saturation Boost**
   - Standard blur turns colorful wallpapers into muddy gray. Liquid Glass uses a fast multi-pass **Dual Kawase blur** paired with a **vibrancy saturation boost** (`1.15x–1.35x` in perceptual space) so colors behind the glass stay rich and luminous.

### Strict Layer Hierarchy (Apple HIG Rule)
- **Glass belongs ONLY on the floating navigation/control layer** (launcher overlay, dock, top status pill, control flyouts).
- **Never stack glass on glass** (e.g., don't put a separate refracting glass card on top of another refracting glass panel—use clean tonal/vibrant surfaces inside a single glass container).
- **Never apply heavy refraction directly over dense reading content.**

---

## 2. Solving the Hardest Problem: Legibility & Adaptive Visibility

You raised the single most important UX challenge in transparent desktop UIs: **transparency fails the moment a bright white browser window, pure black terminal, or busy high-contrast photo sits behind your icons and text.**

To make BLJ_Win effortlessly readable in **every** scenario, we combine **three cooperating layers**:

### Layer A — Context-Aware Window State Machine
Instead of polling, we use Win32's out-of-context **`SetWinEventHook` (`WINEVENT_OUTOFCONTEXT`)** listening to `EVENT_SYSTEM_FOREGROUND`, `EVENT_OBJECT_LOCATIONCHANGE`, `EVENT_OBJECT_SHOW/HIDE`, and `EVENT_OBJECT_CREATE/DESTROY` (zero DLL injection, near-zero idle CPU).

```mermaid
stateDiagram-v2
    [*] --> DesktopClear
    DesktopClear --> FloatingGlass : Normal window opens
    FloatingGlass --> MaximizedSafe : Window maximized on monitor
    FloatingGlass --> DesktopClear : All windows minimized
    MaximizedSafe --> FullscreenSleep : Exclusive / borderless fullscreen detected
    FloatingGlass --> FullscreenSleep : Exclusive / borderless fullscreen detected
    FullscreenSleep --> FloatingGlass : Fullscreen exits
    DesktopClear --> AccessibilitySolid : Reduce Transparency / Battery Saver ON
    FloatingGlass --> AccessibilitySolid : Reduce Transparency / Battery Saver ON
    MaximizedSafe --> AccessibilitySolid : Reduce Transparency / Battery Saver ON
```

| Desktop Context | Glass Material Behavior | Capture & GPU Cost |
| :--- | :--- | :--- |
| **Desktop Visible** | **Clear Liquid Glass** — high refraction, subtle blur, vivid wallpaper lensing | Active on dirty frames only |
| **Floating Window(s)** | **Regular Liquid Glass** — balanced blur + adaptive luminance tint | Active on dirty frames only |
| **Maximized Window** | **High-Legibility Frosted Glass** — stronger blur + contrast tint so window scrollbars/borders don't bleed through | Active on dirty frames only |
| **Fullscreen Game / Video** | **Sleep / Hide** — pause desktop capture completely | **0% GPU / 0% CPU** |
| **Battery Saver / Reduce Transparency** | **Solid / Tinted Fallback** — respects Windows Accessibility & power state | **0% capture** |

### Layer B — Real-Time GPU Luminance Sampling + APCA Perceptual Contrast
Standard WCAG 2.x contrast ratios are known to fail on dark-mode and translucent UIs. Instead, we use **APCA (Accessible Perceptual Contrast Algorithm)** directly inside our GPU pipeline:

1. **Zero-Stall GPU Downsampling:** After capturing the desktop region behind the launcher/dock, the GPU generates a tiny mipmap chain (e.g., `8×1` or `16×4` grid covering the UI bounds). Nothing is ever copied back to CPU RAM unless needed.
2. **Effective Background Computation:** In linear RGB space, blend the sampled backdrop color $C_{bg}$ with the glass tint $(C_{glass}, \alpha_{glass})$ and compute luminance $Y$:
   $$Y = 0.2127\,R_{lin} + 0.7152\,G_{lin} + 0.0722\,B_{lin}$$
3. **APCA Contrast Polarity Check ($L_c$):**
   - Compare candidate foreground colors (crisp light ink vs. deep dark ink) against the effective glass luminance.
   - Enforce a minimum target of **$L_c \ge 60$** for secondary labels/icons and **$L_c \ge 75$** for primary launcher text.
   - If the raw glass background sits in the mid-gray "danger zone" (where *neither* white nor black hits $L_c \ge 60$), the shader automatically nudges the glass tint darker or lighter (just like Apple's `.regular` Liquid Glass adaptive luminosity) until $L_c \ge 60$ is guaranteed.
4. **Temporal Hysteresis + EMA Smoothing (Anti-Flicker):**
   - Never flip text from white to black on a single threshold!
   - Maintain a dead-zone hysteresis band ($\pm 7\,L_c$) plus an **Exponential Moving Average (~180–250 ms transition)** so scrolling a webpage or playing a video behind the glass glides smoothly without strobing.

### Layer C — Local Variance ("Busy Background") Protection
Average luminance alone is fooled by a 50% black / 50% white checkerboard or a detailed photo behind text (average luminance looks like mid-gray, yet sharp edges destroy readability).
- In the same GPU downsample pass, we compute **local luminance variance** ($\sigma^2 = E[Y^2] - E[Y]^2$).
- When variance is **low** (clean wallpaper, solid window), the glass stays crystal-clear with crisp edge refraction.
- When variance is **high** (text, icons, or noisy video behind the launcher), the shader automatically increases the **Dual Kawase blur radius** and adds a **subtle soft legibility scrim** behind text/glyphs.

---

## 3. Low-RAM Native Windows Architecture (`< 20 MB` Target)

To beat WPF/Electron apps on both RAM and visual fidelity, **BLJ_Win** keeps all pixels in GPU VRAM and avoids managed runtimes entirely.

```mermaid
flowchart LR
    A["Live Desktop (DWM)"] -->|"DXGI Desktop Duplication / WGC"| B["VRAM Backdrop Texture"]
    W["Glass HWND (WDA_EXCLUDEFROMCAPTURE)"] -.->|"Excluded from capture (no mirror loop)"| A
    B --> C["GPU Pass 1: Mipmap Luminance + Variance"]
    B --> D["GPU Pass 2: Dual Kawase Blur"]
    C --> E["GPU Pass 3: Liquid Glass Optics Shader (SDF + Snell + Fresnel + APCA Adaptive Tint)"]
    D --> E
    E --> F["GPU Pass 4: Crisp Vector UI + Text + Icons"]
    F --> G["DirectComposition SwapChain (Premultiplied Alpha)"]
```

### Key Windows Engineering Tricks (Proven in Open-Source Repos)
- **Zero Mirror Feedback Loop (`WDA_EXCLUDEFROMCAPTURE`):** Calling `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` makes our launcher/glass window visible to your eyes on the monitor while completely invisible to `DXGI Desktop Duplication` / `Windows.Graphics.Capture`. That gives us a clean, real-time texture of everything *behind* the glass.
- **Event-Driven Dirty Rendering:** Only re-capture and re-run the glass shader when DXGI reports a dirty rect behind our window bounds, the mouse moves over the launcher, or an animation is running. When static, GPU usage drops to **~0%**.
- **DirectComposition Presentation:** Binding our swapchain (`DXGI_ALPHA_MODE_PREMULTIPLIED`) to `DirectComposition` enables hardware-accelerated, tear-free, per-pixel transparent windows with rounded hit-testing and zero legacy GDI overhead.
- **Shader Architecture:** Physics-based WGSL/HLSL optical equations (Snell's law + Cauchy dispersion + Fresnel) paired with Win32 + D3D11 + DXGI + DirectComposition.

### Tech Stack Recommendation: Rust vs. C++20
Both achieve `< 20 MB` RAM and zero GC overhead:
- **Rust (`windows-rs` + `wgpu` or direct `D3D11`/`DirectComposition`) — Recommended:**
  - Memory-safe Win32/COM wrappers (`windows` crate), clean modular workspace (`crates/glass-engine`, `crates/launcher`, future `crates/file-explorer`), easy to reuse WGSL optical shaders, and `cargo test` for automated unit/shader tests.
- **C++20 (Win32 + D3D11 + HLSL + DirectComposition):**
  - Absolute smallest binary (`< 1 MB`) at the cost of more manual build/memory management.

*(Local machine check: `git` and `winget` are already installed; whichever stack we pick, we can install Rust + MSVC Build Tools cleanly via `winget` in one step.)*

---

## 4. How We Test Something Like This (5-Tier QA Strategy)

Testing a native GPU desktop launcher/overlay requires a structured approach so you **never break your Windows desktop** and can **prove** readability and low RAM objectively:

### Tier 1 — Safe Sandbox Mode (Zero Risk to Your Windows Desktop)
- During development, the launcher runs as a **normal standalone overlay** triggered by a global hotkey (e.g., `Alt+Space`) — it does **not** hide `explorer.exe` or touch your Windows Taskbar.
- If we later add an optional taskbar/dock mode, it will include a **watchdog process** + emergency `Ctrl+Alt+Shift+Esc` kill switch that immediately restores the native taskbar on crash or exit.

### Tier 2 — Synthetic Backdrop Stress-Test Harness (Automated Legibility QA)
We build a built-in `--test-backdrops` mode (and automated headless test) that feeds **7 worst-case synthetic backgrounds** directly into our Liquid Glass shader instead of live desktop capture:
1. Pure `#FFFFFF` white (simulates bright browser/Word)
2. Pure `#000000` black (simulates OLED/dark terminal)
3. Mid-gray `#808080` (the classic contrast "dead zone")
4. High-frequency black/white checkerboard (worst-case local variance)
5. Saturated neon cyan/magenta stripes (tests optical refraction bending & chromatic dispersion)
6. Animated sweeping gradient (tests **temporal hysteresis** to verify zero text flickering)
7. Dense small text backdrop (tests blur + legibility scrim isolation)

The test harness reads back the rendered test frame and **asserts automatically** that every text/icon bounding box achieves **APCA $L_c \ge 60$**!

### Tier 3 — Visual Shader Regression Snapshots
- Offscreen GPU rendering tests save PNG snapshots of the glass pill over a reference grid (straight lines + color bars) on every shader change.
- You (and I, by inspecting the PNGs directly) can immediately verify true curved-edge refraction bending, smooth squircle corners, and specular rim highlights.

### Tier 4 — RAM, GPU & Idle Profiling
- Built-in lightweight debug HUD (`F12` in dev builds) displaying:
  - **Private Working Set RAM** (target: `< 20 MB`)
  - **GPU Shader Frame Time** (target: `< 1.5 ms`)
  - **Idle CPU %** (target: `< 0.2%`)
  - **Current State Machine Mode** (`DesktopClear` / `FloatingGlass` / `MaximizedSafe` / `FullscreenSleep`)
  - **Live Sampled Luminance ($Y$), Variance ($\sigma^2$), and APCA $L_c$**
- Automated PowerShell/Windows Performance Recorder check to confirm zero memory leaks over repeated open/close cycles.

### Tier 5 — Real-World Windows Edge-Case Matrix
Before tagging any release to `BLJ_Win`, we verify:
- Clean coexistence with native Windows shell components (no flickering or DWM fights)
- Multi-monitor & mixed DPI scaling (`100%`, `125%`, `150%`)
- Fullscreen games/videos (verify capture pauses to `0%` GPU)
- Sleep/wake, lock screen, UAC prompt, and Windows **Reduce Transparency** toggle

---

## 5. Proposed Repo Structure & Launcher Roadmap (`BLJ_Win`)

Target repository: `https://github.com/bishenjayawardhana/BLJ-Tools.git`

```text
BLJ_Win/
├── docs/                   # Architecture, optical math notes, contrast benchmarks
├── crates/                 # (If Rust; or libs/ if C++20)
│   ├── glass-engine/       # Reusable Liquid Glass engine (Capture + Shaders + APCA + DirectComposition)
│   ├── win-context/        # SetWinEventHook state machine (Desktop / Maximized / Fullscreen / Accessibility)
│   ├── launcher/           # Phase 1: Ultra-fast Spotlight-style Liquid Glass Launcher
│   └── file-explorer/      # Phase 2 (later): NT-level ultra-fast File Explorer sharing glass-engine
└── tests/                  # Synthetic backdrop contrast & shader snapshot harness
```

### Phase 1 — Launcher MVP Milestones
1. **Milestone 1 (Glass Sandbox & Proof of Optics):** Native borderless window + `WDA_EXCLUDEFROMCAPTURE` + live desktop capture + real Liquid Glass shader (SDF squircle, Snell refraction, Fresnel specular, Dual Kawase blur) + synthetic backdrop test harness.
2. **Milestone 2 (Adaptive Legibility & Context Engine):** GPU luminance/variance mipmap pass, APCA auto-contrast + hysteresis, and `SetWinEventHook` state machine (with fullscreen sleep & Reduce Transparency fallback).
3. **Milestone 3 (Fast Launcher Core):** Global hotkey (`Alt+Space`), instant fuzzy app search (indexed Start Menu / UWP / PATH apps in `< 5 ms`), quick calculator/web/system commands, keyboard navigation, and smooth spring open/close animations.
4. **Milestone 4 (Polish & Release):** Settings config, RAM/GPU profiling verification (`< 20 MB`), and clean README + build instructions pushed to `BLJ_Win`.
