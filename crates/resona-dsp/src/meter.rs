//! Block meters.

use serde::{Deserialize, Serialize};

/// Peak and RMS of one block, linear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
}

impl Level {
    pub fn measure(buf: &[f32]) -> Self {
        Self {
            peak: crate::util::peak(buf),
            rms: crate::util::rms(buf),
        }
    }
}
