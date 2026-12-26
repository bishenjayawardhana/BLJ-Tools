//! Smooth critically/slightly-underdamped spring physics for UI transitions
//! (Spotlight height expansion, Dock hover magnification & lift).

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    /// Snappy Apple-like spring for panel height / layout motion.
    pub fn panel(initial: f32) -> Self {
        Self::new(initial, 300.0, 30.0)
    }

    /// Responsive spring for Dock icon magnification & lift.
    pub fn dock(initial: f32) -> Self {
        Self::new(initial, 340.0, 28.0)
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Advance the spring by `dt_secs`, sub-stepping large deltas for unconditional stability.
    pub fn step(&mut self, dt_secs: f32) -> f32 {
        let mut remaining = dt_secs.clamp(0.0, 0.1);
        const MAX_SUBSTEP: f32 = 1.0 / 120.0;
        while remaining > 0.0 {
            let dt = remaining.min(MAX_SUBSTEP);
            let force = (self.target - self.value) * self.stiffness;
            let damp = -self.velocity * self.damping;
            self.velocity += (force + damp) * dt;
            self.value += self.velocity * dt;
            remaining -= dt;
        }
        self.value
    }

    /// Returns `true` when the spring has settled within `pos_eps` and `vel_eps`.
    pub fn is_settled_eps(&self, pos_eps: f32, vel_eps: f32) -> bool {
        (self.value - self.target).abs() <= pos_eps && self.velocity.abs() <= vel_eps
    }

    /// Default settlement check (good for normalized scales and pixel heights).
    pub fn is_settled(&self) -> bool {
        self.is_settled_eps(0.005, 0.02)
    }

    /// Snap directly to target if already settled to prevent sub-pixel drift.
    pub fn snap_if_settled(&mut self, pos_eps: f32, vel_eps: f32) {
        if self.is_settled_eps(pos_eps, vel_eps) {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_smoothly_to_target() {
        let mut s = Spring::panel(56.0);
        s.set_target(308.0);
        assert!(!s.is_settled());

        for _ in 0..90 {
            s.step(1.0 / 60.0);
        }
        assert!(
            (s.value - 308.0).abs() < 0.5,
            "Expected spring to converge to 308.0, got {}",
            s.value
        );
        assert!(s.is_settled_eps(0.5, 1.0));
    }

    #[test]
    fn dock_spring_scales_and_settles_back_to_rest() {
        let mut s = Spring::dock(1.0);
        s.set_target(1.32);
        for _ in 0..60 {
            s.step(1.0 / 60.0);
        }
        assert!((s.value - 1.32).abs() < 0.01);

        s.set_target(1.0);
        for _ in 0..90 {
            s.step(1.0 / 60.0);
        }
        assert!(s.is_settled());
    }
}
