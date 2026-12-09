//! Idle detection: when no app has been reading the virtual mic for a while, the engine drops to a
//! low-power mode (AI bypassed, silence out) and wakes as soon as a session becomes active.

use std::time::Duration;

#[derive(Clone, Debug)]
pub struct IdleTracker {
    after: Duration,
    quiet_for: Duration,
    idle: bool,
}

impl IdleTracker {
    pub fn new(after: Duration) -> Self {
        Self {
            after,
            quiet_for: Duration::ZERO,
            idle: false,
        }
    }
    /// Feed one poll. `active` = at least one capture session on the virtual mic is active.
    /// Returns the new idle state.
    pub fn update(&mut self, active: bool, elapsed: Duration) -> bool {
        if active {
            self.quiet_for = Duration::ZERO;
            self.idle = false;
        } else {
            self.quiet_for += elapsed;
            if self.quiet_for >= self.after {
                self.idle = true;
            }
        }
        self.idle
    }
    pub fn is_idle(&self) -> bool {
        self.idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idles_after_timeout_and_wakes_instantly() {
        let mut t = IdleTracker::new(Duration::from_secs(60));
        let s = Duration::from_secs(1);
        for _ in 0..59 {
            assert!(!t.update(false, s));
        }
        assert!(t.update(false, s));
        assert!(!t.update(true, s));
        assert!(!t.update(false, s));
    }
}
