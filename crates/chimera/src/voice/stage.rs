//! Performer-relative posture and recording position. These belong to a performance,
//! not to the selected voice or the articulation score. The microphone origin is
//! the lips, in metres, with +x to the singer's right, +y forward and +z up.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Stage {
    /// Fraction of body coupling, independent of the recording position.
    pub motion: f64,
    /// Forward trunk inclination in degrees.
    pub lean: f64,
    /// Head extension relative to trunk, chin up in degrees.
    pub neck: f64,
    /// Anterior pelvic tilt, knee flexion and forward arm elevation in degrees.
    pub pelvis: f64,
    pub knees: f64,
    pub arms: f64,
    /// Available hallux support and abdominal co-contraction, fractions.
    pub toes: f64,
    pub brace: f64,
    /// Rotation of the supported body from standing toward supine, degrees.
    pub recline: f64,
    /// Relative load at a given stature, and interpolation between the two
    /// reference distributions. Both are independent of vocal pitch.
    pub mass: f64,
    pub atlas: f64,
    pub mic: bool,
    pub mic_x: f64,
    pub mic_y: f64,
    pub mic_z: f64,
    /// Distance between two omnidirectional capsules in metres.
    pub mic_width: f64,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            motion: 1., lean: 0., neck: 0., pelvis: 0., knees: 0., arms: 0.,
            toes: 0.5, brace: 0.5, recline: 0., mass: 1., atlas: 0.5,
            mic: false, mic_x: 0., mic_y: 0.5, mic_z: 0., mic_width: 0.17,
        }
    }
}

impl Stage {
    /// Reject malformed file input. Direct controls instead saturate at the travel stops.
    pub fn validate(&self) -> Result<(), &'static str> {
        if *self == self.clamped() {
            Ok(())
        } else {
            Err("stage value is non-finite or outside the stage control range")
        }
    }

    pub fn clamped(mut self) -> Self {
        let rest = Self::default();
        macro_rules! bound {
            ($field:ident, $lo:expr, $hi:expr) => {
                self.$field = if self.$field.is_finite() {
                    self.$field.clamp($lo, $hi)
                } else {
                    rest.$field
                };
            };
        }
        bound!(motion, 0., 1.);
        bound!(lean, -20., 30.);
        bound!(neck, -30., 30.);
        bound!(pelvis, -15., 15.);
        bound!(knees, 0., 45.);
        bound!(arms, 0., 150.);
        bound!(toes, 0., 1.);
        bound!(brace, 0., 1.);
        bound!(recline, 0., 90.);
        bound!(mass, 0.6, 1.6);
        bound!(atlas, 0., 1.);
        bound!(mic_x, -3., 3.);
        bound!(mic_y, -3., 3.);
        bound!(mic_z, -2., 2.);
        bound!(mic_width, 0., 0.4);
        self
    }

    pub(crate) fn head_pitch(self) -> f64 {
        (self.neck - self.lean + self.recline) * (crate::math::PI / 180.)
    }
}
