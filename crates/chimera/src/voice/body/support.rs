//! Sagittal equilibrium of a supported pose, evaluated only on an edit.
//! Forces on the two sides are combined. +x faces the audience, +z is cranial.
use super::atlas::*;
use super::{Distribution, G, PASCAL, Stage};
use crate::math::{PI, cos, sin, sqrt};

type Point = [f64; 2];
const RAD: f64 = PI / 180.;

#[derive(Clone, Copy)]
struct Frame {
    c: f64,
    s: f64,
    offset: Point,
}

impl Frame {
    const REST: Self = Self { c: 1., s: 0., offset: [0.; 2] };

    fn child(self, pivot: Point, angle: f64) -> Self {
        let c = cos(angle);
        let s = sin(angle);
        let [x, z] = self.at(pivot);
        Self { c, s, offset: [x - c * pivot[0] - s * pivot[1], z + s * pivot[0] - c * pivot[1]] }
    }

    fn at(self, [x, z]: Point) -> Point {
        [self.offset[0] + self.c * x + self.s * z, self.offset[1] - self.s * x + self.c * z]
    }
}

/// The heel, metatarsal heads and great toes support the vertical load.
/// A reclined support takes the component normal to the tilted support plane. Outside
/// the support polygon a couple must be supplied by an external support.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Support {
    pub cop: f64,
    pub forces: [f64; 3],
    pub weight: f64,
    pub back: f64,
    pub assist: f64,
    pub demand: f64,
    pub brace: f64,
    pub head: f64,
    pub unloading: f64,
    pub tau: f64,
}

impl Support {
    #[cfg(test)]
    pub fn pose(s: Stage, size: f64) -> Self {
        Self::with_distribution(s, size, &Distribution::REFERENCE)
    }

    pub(super) fn with_distribution(s: Stage, size: f64, profile: &Distribution) -> Self {
        let mass = crate::math::lerp(profile.total[0], profile.total[1], s.atlas);
        let lean = RAD * s.lean;
        let chin = RAD * s.neck;
        let knee = RAD * s.knees;
        let tilt = RAD * s.pelvis;
        let recline = RAD * s.recline;
        // Resolve knee flexion between the shank and the thigh. The arms
        // rotate together with straight elbows. Angles below are absolute.
        let lower = Frame::REST.child(ANKLE, 0.44 * knee);
        let thigh = lower.child(KNEE, -0.56 * knee);
        let pelvis = thigh.child(HIP, tilt);
        let spine = pelvis.child(LUMBAR, (lean + tilt) * 0.5);
        let chest = spine.child(DOME, lean);
        let neck = chest.child(CERVICAL, lean - 0.5 * chin);
        let head = neck.child(ATLAS, lean - chin);
        let arms = chest.child(SHOULDER, lean - RAD * s.arms);
        let poses = [Frame::REST, Frame::REST, lower, thigh, pelvis, spine, chest, neck, head, arms, arms, arms];

        let hip = pelvis.at(HIP);
        let waist = spine.at(LUMBAR);
        let (mut first, mut inertia, mut hip_arm, mut waist_arm) = (0., 0., 0., 0.);
        for (i, (link, pose)) in profile.links.iter().zip(poses).enumerate() {
            for ([m, x, z, gyration], fraction) in link.iter().copied().zip([1. - s.atlas, s.atlas]) {
                let [x, z] = pose.at([x, z]);
                let m = m * fraction;
                first += x * m;
                if i >= 4 {
                    hip_arm += m * (x - hip[0]);
                }
                if i >= 5 {
                    let dx = x - waist[0];
                    let dz = z - waist[1];
                    waist_arm += m * dx;
                    inertia += m * (gyration + dx * dx + dz * dz);
                }
            }
        }
        let kg = size * size * size * s.mass;
        let weight = G * kg * mass;
        // At full recline the back takes the entire weight. The residual
        // cos(π/2) would let an unloaded toe change the abdominal drive.
        let vertical = if s.recline == 90. { 0. } else { weight * cos(recline).max(0.) };
        let back = weight * sin(recline);
        let centre = first / mass;
        // A flexor tension acts over a short sesamoid moment arm. Hallux
        // support is limited by strength and by the available normal load.
        let cap = (HALLUX * size * size * s.toes * 0.009 / (TOE - BALL)).min(vertical);
        let limit = if vertical > 1e-8 { BALL + (TOE - BALL) * (cap / vertical) } else { BALL };
        let cop = centre.clamp(HEEL, limit);
        let moment = vertical * (cop - HEEL);
        let least = ((moment - vertical * (BALL - HEEL)) / (TOE - BALL)).max(0.);
        let share = 0.32 * s.toes * moment / (TOE - HEEL);
        let toe = share.max(least).min(cap);
        let ball = ((moment - toe * (TOE - HEEL)) / (BALL - HEEL)).max(0.);
        let heel = (vertical - ball - toe).max(0.);
        let assist = vertical * (centre - cop) * size;
        // Tonic support uses only a fraction of maximal isometric strength.
        // The long toe flexor also crosses the ankle. Subtract its moment
        // before assigning the balance to soleus or tibialis anterior.
        let ankle = vertical * (cop - ANKLE[0]) - toe * (TOE - BALL) / 0.009 * 0.022;
        let area = size * size;
        let foot = ankle.abs() / (area * if ankle >= 0. { SOLEUS * 0.045 } else { TIBIALIS * 0.030 });
        let hip_load = hip_arm.abs() * vertical / mass / (area * GLUTEUS * 0.050);
        let torso = waist_arm.abs() * vertical / mass / (area * ERECTOR * 0.050);
        let demand = sqrt(foot * foot + hip_load * hip_load + torso * torso).min(1.);
        // Small abdominal component of co-contraction. Equal opposing
        // efforts primarily stiffen the trunk, leaving little net pressure.
        let brace = (s.brace - 0.5) * 0.016 + 0.012 * demand;
        let pressure = 0.08 * brace * OBLIQUES / (DOME_AREA * PASCAL);
        let raised = head.at(HYOID)[1] - neck.at(HYOID)[1];
        // A fraction of the change in attachment length is taken up by
        // the suspension. The joint itself is not a displacement of the glottis.
        let extension = (0.24 * raised - 0.003 * sin(lean - tilt)) * size;
        Self {
            cop: if vertical > 1e-8 { (cop - ANKLE[0]) * size } else { 0. },
            forces: [heel, ball, toe], weight, back, assist, demand, brace: pressure,
            head: extension, unloading: (1. - cos(lean - recline)).clamp(0., 1.),
            // Time scale of a stabilised inverted pendulum about the waist.
            tau: (0.43 * sqrt(inertia * size / (G * mass * 0.18))).clamp(0.05, 0.24),
        }
    }
}
