//! Hierarchical desktop context state machine.
//! Evaluates active window/accessibility/power signals and selects the optimal Liquid Glass profile.

use glass_engine::GlassParams;

/// Inputs sampled from Windows (via Win32 APIs / SetWinEventHook).
#[derive(Debug, Clone, Copy, Default)]
pub struct DesktopSignals {
    /// Any normal top-level user window is visible on the active monitor
    pub has_visible_window: bool,
    /// A top-level window is maximized on the active monitor
    pub has_maximized_window: bool,
    /// An exclusive or borderless fullscreen app/game/video is covering the monitor
    pub has_fullscreen_app: bool,
    /// Windows Settings -> Personalization -> Colors -> Transparency effects is OFF
    pub reduce_transparency: bool,
    /// Windows Battery Saver is currently active
    pub battery_saver: bool,
}

/// Resolved visual/performance state of BLJ_Win.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextState {
    /// Pure desktop wallpaper visible — maximum optical refraction & clear glass
    DesktopClear,
    /// Floating windows visible — balanced Liquid Glass
    FloatingGlass,
    /// Maximized window touching launcher/dock — high-legibility frosted glass
    MaximizedSafe,
    /// Fullscreen game/video — pause capture & sleep (0% GPU/CPU)
    FullscreenSleep,
    /// Accessibility / Battery Saver — solid high-contrast fallback (0% capture)
    AccessibilitySolid,
}

impl ContextState {
    /// Resolve highest-priority state from current desktop signals.
    pub fn evaluate(signals: DesktopSignals) -> Self {
        if signals.has_fullscreen_app {
            Self::FullscreenSleep
        } else if signals.reduce_transparency || signals.battery_saver {
            Self::AccessibilitySolid
        } else if signals.has_maximized_window {
            Self::MaximizedSafe
        } else if signals.has_visible_window {
            Self::FloatingGlass
        } else {
            Self::DesktopClear
        }
    }

    pub fn should_capture_backdrop(self) -> bool {
        !matches!(self, Self::FullscreenSleep | Self::AccessibilitySolid)
    }

    pub fn glass_params(self) -> GlassParams {
        match self {
            Self::DesktopClear => GlassParams::desktop_clear(),
            Self::FloatingGlass => GlassParams::floating_regular(),
            Self::MaximizedSafe => GlassParams::maximized_safe(),
            Self::FullscreenSleep | Self::AccessibilitySolid => GlassParams::accessibility_solid(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DesktopClear => "DesktopClear",
            Self::FloatingGlass => "FloatingGlass",
            Self::MaximizedSafe => "MaximizedSafe",
            Self::FullscreenSleep => "FullscreenSleep (0% GPU)",
            Self::AccessibilitySolid => "AccessibilitySolid",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_takes_highest_priority() {
        let state = ContextState::evaluate(DesktopSignals {
            has_visible_window: true,
            has_maximized_window: true,
            has_fullscreen_app: true,
            reduce_transparency: true,
            battery_saver: true,
        });
        assert_eq!(state, ContextState::FullscreenSleep);
        assert!(!state.should_capture_backdrop());
    }

    #[test]
    fn accessibility_overrides_maximized_and_desktop() {
        let state = ContextState::evaluate(DesktopSignals {
            has_visible_window: true,
            has_maximized_window: true,
            reduce_transparency: true,
            ..Default::default()
        });
        assert_eq!(state, ContextState::AccessibilitySolid);
        assert!(!state.should_capture_backdrop());
    }

    #[test]
    fn maximized_triggers_high_legibility_safe_mode() {
        let state = ContextState::evaluate(DesktopSignals {
            has_visible_window: true,
            has_maximized_window: true,
            ..Default::default()
        });
        assert_eq!(state, ContextState::MaximizedSafe);
        assert!(state.should_capture_backdrop());
        assert!(state.glass_params().blur_strength > GlassParams::desktop_clear().blur_strength);
    }

    #[test]
    fn empty_desktop_uses_clear_liquid_glass() {
        let state = ContextState::evaluate(DesktopSignals::default());
        assert_eq!(state, ContextState::DesktopClear);
    }
}
