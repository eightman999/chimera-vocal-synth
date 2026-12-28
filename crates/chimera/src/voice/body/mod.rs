//! Reduced mechanical singer. Every rigid mass is accounted for once in
//! the posture solve. At the breathing tick, mobile tissues also acquire
//! *relative* velocities and react on the moving walls. No audio-rate mesh.
//! See docs/whole-body.md for the reduction, assumptions and equations.
mod atlas;
mod distribution;
mod support;

use super::human_voice::{LUNG_FULL, LUNG_RECOIL_REST as REST, LUNG_VC};
use super::stage::Stage;
use crate::airway::network::{is_denormal, tiny};
use crate::math::{lerp, sqrt};
use atlas::*;
use distribution::Distribution;
use support::Support;

const G: f64 = 9.80665;
const PASCAL: f64 = crate::physics::CM_H2O * 0.1;
const VC: f64 = LUNG_VC * 1.0e-6;
const N: usize = LOADS.len();

#[derive(Debug, Clone, Copy, PartialEq)]
enum Site {
    Throat, Trachea, Chest, ChestWall, Dome, Abdomen, Pelvis,
}

struct Load {
    name: &'static str,
    site: Site,
    kg: [f64; 2],
    front: f64,
    up: f64,
}

/// One compliant load. The prescribed support velocity is the weighted
/// sum of radial rib expansion and cranial movements of the diaphragm,
/// its posterior minus anterior difference, and the hyoid suspension.
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    kg: f64,
    rib: f64,
    dome: f64,
    tilt: f64,
    throat: f64,
    /// Inverse of the implicit velocity coefficient, and spring term.
    inv: f64,
    kdt: f64,
    drag: f64,
}

impl Spring {
    fn new(load: &Load, masses: [f64; 2], size: f64, dt: f64, s: Stage) -> Self {
        let reference = lerp(load.kg[0], load.kg[1], s.atlas);
        let mass = lerp(masses[0], masses[1], s.atlas);
        let kg = mass * size * size * size * s.mass;
        let height = ((load.up - HIP[1]) / (DOME[1] - HIP[1])).clamp(0., 1.);
        let anterior = ((load.front - DOME[0]) / DOME_DEPTH).clamp(-0.5, 0.5);
        // Transfer and time scales are hypotheses. A low pelvic load
        // follows less than a high abdominal one. The breast follows
        // rib motion. The trachea is suspended between both ends.
        let (rib, dome, throat, seconds) = match load.site {
            Site::Abdomen => (-0.08, 0.22 + 0.66 * height, 0., 0.046 - 0.021 * height),
            Site::Pelvis => (0., 0.12, 0., 0.055),
            Site::Chest => (0.24, 0.38, 0., 0.034),
            Site::ChestWall => (0.83, 0., 0., 0.041),
            Site::Dome => (0., 1., 0., 0.010),
            Site::Trachea => (0.06, 0.14, 0.60, 0.026),
            Site::Throat => (0., 0., if load.name == "tongue" { 0.22 } else { 0.85 }, 0.014),
        };
        let stiffness = if matches!(load.site, Site::Abdomen | Site::Pelvis) { 0.65 + 0.70*s.brace } else { 1. };
        // Reweight inertia, leaving the attachment and its spring stiffness
        // alone. A missing reference organ exerts no reaction at this endpoint.
        let ratio = if mass > 0. { reference / mass } else { 1. };
        let omega = sqrt(stiffness * ratio / (size * s.mass)) / seconds;
        let kdt = omega * omega * dt;
        let inv = 1. / (1. + dt * (kdt + 1.6 * omega));
        Self { kg, rib, dome, tilt: -dome * anterior, throat, inv, kdt, drag: kg * (1. - inv) / dt }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Motion {
    z: f64,
    velocity: f64,
}

/// Wall equation before coupling, in fractions of VC and cm of water.
pub(super) struct Step {
    pub dt: f64,
    pub flow: f64,
    pub fraction: f64,
    pub rib: f64,
    pub abdomen: f64,
    pub drive: f64,
    pub impedance: f64,
    pub stiffness: f64,
    pub rib_spring: f64,
    pub rib_damping: f64,
}

/// Symmetric coupling of wall volume exchange, diaphragm tilt and
/// suspension height. Eliminate the 42 individual velocities first.
/// Each impedance contributes a positive semi-definite outer product.
#[derive(Default, Clone, Copy, Debug)]
struct Coupling {
    xx: f64, xu: f64, xh: f64, uu: f64, uh: f64, hh: f64,
    x: f64, u: f64, h: f64,
}

impl Coupling {
    #[inline]
    fn add(&mut self, x: f64, u: f64, h: f64, force: f64, drag: f64) {
        self.x += force * x;
        self.u += force * u;
        self.h += force * h;
        self.xx += drag * x * x;
        self.xu += drag * x * u;
        self.xh += drag * x * h;
        self.uu += drag * u * u;
        self.uh += drag * u * h;
        self.hh += drag * h * h;
    }

    /// Scale only the force returned to the wall. At any non-zero
    /// coupling this is equivalent to multiplying the load system's mass,
    /// stiffness and damping by the same factor. No division by that factor.
    fn solve(self, drive: f64, impedance: f64, gain: f64) -> [f64; 3] {
        let det = self.uu * self.hh - self.uh * self.uh;
        let free_u = (self.hh*self.u - self.uh*self.h) / det;
        let free_h = (self.uu*self.h - self.uh*self.u) / det;
        let du = (self.hh*self.xu - self.uh*self.xh) / det;
        let dh = (self.uu*self.xh - self.uh*self.xu) / det;
        let rhs = self.x - self.xu * free_u - self.xh * free_h;
        let drag = self.xx - self.xu * du - self.xh * dh;
        let rate = (drive + gain * rhs) / (impedance + gain * drag);
        [rate, free_u - du * rate, free_h - dh * rate]
    }
}

/// State at the last respiratory tick, available without rendering again.
/// Loads are named, and their positions are measured along the local
/// direction of travel (cranial, or outward for the chest wall).
#[derive(Clone, Copy, Debug, Default)]
pub struct BodyLoad {
    pub name: &'static str,
    pub mass_kg: f64,
    pub displacement_m: f64,
    pub velocity_m_s: f64,
}

/// Static reactions for the posed body. The support plane follows recline, independent of trunk lean.
#[derive(Clone, Copy, Debug, Default)]
pub struct Balance {
    pub weight_n: f64,
    pub back_rest_n: f64,
    pub feet_n: [f64; 3],
    pub support_moment_nm: f64,
    pub effort: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Body {
    size: f64,
    dt: f64,
    stage: Stage,
    distribution: Distribution,
    pose: Support,
    springs: [Spring; N],
    particles: [Motion; N],
    lift_goal: f64,
    lift: f64,
    effort: f64,
    reference: Option<f64>,
    height: f64,
    tilt: f64,
    gap: f64,
    initialized: bool,
    motion: [f64; 8],
}

impl Body {
    pub fn new(size: f64, dt: f64) -> Self {
        let mut b = Self {
            size, dt, stage: Stage::default(), pose: Support::default(),
            distribution: Distribution::REFERENCE,
            springs: [Spring::default(); N], particles: [Motion::default(); N],
            lift_goal: 0., lift: 0., effort: 0., reference: None, height: 0., tilt: 0.,
            gap: 0., initialized: false, motion: [0.; 8],
        };
        b.configure(Stage::default());
        b
    }

    pub fn configure(&mut self, s: Stage) {
        // Microphone edits cannot change physiology or reset the spring state.
        let s = Stage { mic: false, mic_x: 0., mic_y: 0., mic_z: 0., mic_width: 0., ..s };
        if self.stage == s {
            return;
        }
        self.stage = s;
        self.recalculate();
    }

    pub fn set_masses(&mut self, changes: impl Iterator<Item = [f64; 11]>) -> Result<(), &'static str> {
        self.apply(Distribution::from_rows(changes)?);
        Ok(())
    }

    pub fn copy_masses(&mut self, from: &Self) {
        self.apply(from.distribution);
    }

    fn apply(&mut self, profile: Distribution) {
        if self.distribution != profile {
            self.distribution = profile;
            self.recalculate();
        }
    }

    fn recalculate(&mut self) {
        let s = self.stage;
        self.pose = Support::with_distribution(s, self.size, &self.distribution);
        let mut abdominal = 0.;
        for (i, (p, load)) in self.springs.iter_mut().zip(&LOADS).enumerate() {
            *p = Spring::new(load, self.distribution.loads[i], self.size, self.dt, s);
            if load.site == Site::Abdomen {
                abdominal += p.kg;
            }
        }
        // The unloaded column settles toward the head as the singer reclines.
        // Convert dV/dP = 1 ml/Pa to axial stiffness using the squared piston
        // area, with an additional factor for passive abdominal support.
        let stiffness = DOME_AREA * DOME_AREA * self.size * 1.0e6 * (2.2 + s.brace);
        self.lift_goal = (abdominal * G / stiffness) * self.pose.unloading;
        if s.motion == 0. {
            self.reset_motion();
        }
    }

    pub fn reset(&mut self) {
        self.reference = None;
        self.reset_motion();
    }

    fn reset_motion(&mut self) {
        self.initialized = false;
        self.motion = [0.; 8];
        self.particles.fill(Motion::default());
        self.tilt = 0.;
        self.height = 0.;
        self.gap = 0.;
        self.lift = 0.;
        self.effort = 0.;
    }

    pub fn balance(&self) -> Balance {
        let p = self.pose;
        Balance { weight_n: p.weight, back_rest_n: p.back, feet_n: p.forces,
            support_moment_nm: p.assist, effort: p.demand }
    }

    pub fn loads(&self) -> impl Iterator<Item = BodyLoad> + '_ {
        LOADS.iter().zip(&self.springs).zip(&self.particles).map(|((load, spring), p)| {
            BodyLoad { name: load.name, mass_kg: spring.kg,
                displacement_m: if spring.kg > 0. { p.z } else { 0. },
                velocity_m_s: if spring.kg > 0. { p.velocity } else { 0. } }
        })
    }

    pub fn readings(&self) -> [f64; 8] {
        self.motion
    }

    pub fn denormals(&self) -> usize {
        self.particles.iter().filter(|p| is_denormal(p.z) || is_denormal(p.velocity)).count()
            + self.motion.iter().filter(|x| is_denormal(**x)).count()
    }

    /// Advance all coordinates together. Return the exchange of volume
    /// per second and the pressure exerted on the rib wall (cm H₂O).
    pub fn step(&mut self, w: Step) -> (f64, f64) {
        let dt = w.dt;
        let s = self.size;
        let gain = self.stage.motion;
        let rib_m = VC * s / RIB_AREA;
        let dome_m = VC * s / DOME_AREA;
        // Capture before the bypass. An edit may disable coupling while
        // the singer keeps exhaling, without starting a new breath.
        let reference = *self.reference.get_or_insert(-dome_m * w.abdomen);
        if gain == 0. {
            return (w.drive / w.impedance, 0.);
        }
        let work = VC * s * s * s * PASCAL;
        // At fixed lung volume a cranial lift of the dome requires
        // equal swept volume at the ribs. Move both rest surfaces
        // together, including their velocities in the organ solve.
        if !self.initialized {
            self.lift = self.lift_goal;
        }
        let rib = rib_m * w.rib + self.lift * (DOME_AREA / RIB_AREA);
        let mut mean = -dome_m * w.abdomen + self.lift;
        let volume = w.rib + w.abdomen;
        // During a sustained expiration the posterior dome tends to move
        // earlier, the anterior one later. A changing preferred curvature
        // exerts a couple, with zero change in air volume at fixed mean.
        let fill = (volume / (LUNG_FULL - REST)).clamp(0., 1.);
        let target = 0.006 * s * 4. * fill * (1. - fill);
        if !self.initialized {
            self.initialized = true;
            self.tilt = target;
            self.height = self.pose.head;
            self.effort = self.pose.brace;
            for (p, b) in self.particles.iter_mut().zip(&self.springs) {
                p.z = b.rib * rib + b.dome * mean + b.tilt * self.tilt + b.throat * self.height;
            }
        }
        let lift_rate = (self.lift_goal - self.lift) / (dt + self.pose.tau);
        self.lift += dt * lift_rate;
        self.effort += dt / (dt + self.pose.tau) * (self.pose.brace - self.effort);
        tiny(&mut self.lift);
        tiny(&mut self.effort);
        let rib_rate = w.fraction * w.flow * rib_m + lift_rate * (DOME_AREA / RIB_AREA);
        let mean_rate = -(1. - w.fraction) * w.flow * dome_m + lift_rate;
        let mut joint = Coupling::default();
        let ku = 0.48 * 1.0e6 * DOME_AREA * DOME_AREA * s;
        joint.add(0., 1., 0., ku * (target - self.tilt), ku * (dt + 0.042));
        // Opposing strap muscles and the connection to the moving trachea.
        // The suspension feels a fraction of the dome's travel. Return
        // the equal and opposite generalized force to the abdomen.
        let arm = 0.040;
        let kh = 240. * s;
        let zh = kh * (dt + 0.056);
        let fh = kh * (self.pose.head + arm * (mean - reference) - self.height);
        joint.add(-arm * dome_m, 0., 1., fh + zh * arm * mean_rate, zh);
        joint.x += self.effort * work;

        // Backward Euler, eliminating each independent moving mass. The
        // force the support sees is -m Δv/dt. No additional Pdi term.
        let mut free = [0.; N];
        for (i, (b, p)) in self.springs.iter().zip(&self.particles).enumerate() {
            let base = b.rib * rib + b.dome * mean + b.tilt * self.tilt + b.throat * self.height;
            let known = b.rib * rib_rate + b.dome * mean_rate;
            let v = (p.velocity - b.kdt * (p.z - base)) * b.inv + (1. - b.inv) * known;
            free[i] = v;
            let force = b.kg * (p.velocity - v) / dt;
            joint.add(b.rib * rib_m + b.dome * dome_m, b.tilt, b.throat, force, b.drag);
        }
        let [rate, tilt_rate, height_rate] = joint.solve(w.drive * work, w.impedance * work, gain);
        let dr = rib_m * rate;
        let dd = dome_m * rate;
        let (mut rib_force, mut moment, mut abdominal) = (0., 0., 0.);
        for (i, (b, p)) in self.springs.iter().zip(&mut self.particles).enumerate() {
            let speed = b.rib * dr + b.dome * dd + b.tilt * tilt_rate + b.throat * height_rate;
            let next = free[i] + (1. - b.inv) * speed;
            rib_force += b.kg * (p.velocity - next) * b.rib / dt;
            p.velocity = next;
            p.z += dt * next;
            tiny(&mut p.velocity);
            tiny(&mut p.z);
            if LOADS[i].site == Site::Abdomen {
                moment += b.kg * p.z;
                abdominal += b.kg;
            }
        }
        self.tilt += dt * tilt_rate;
        self.height += dt * height_rate;
        tiny(&mut self.tilt);
        tiny(&mut self.height);
        let extra = -gain * rib_force / (RIB_AREA * s * s * PASCAL);
        // Pressure difference from the same imposed volume history with
        // the body uncoupled. Track only the difference in wall exchange.
        let without = (w.drive + w.stiffness * self.gap) / w.impedance;
        self.gap += dt * (rate - without);
        tiny(&mut self.gap);
        let trim = w.rib_spring * self.gap + w.rib_damping * (rate - without) + extra;
        let pressure = self.motion[6] + dt / (dt + 0.021) * (trim - self.motion[6]);
        mean += dt * (mean_rate + dd);
        self.motion = [
            self.pose.cop, rib + dt * (rib_rate + dr),
            mean - 0.5 * self.tilt, mean + 0.5 * self.tilt,
            moment / abdominal, 100. * self.height * gain, pressure, self.pose.forces[2],
        ];
        for x in &mut self.motion {
            tiny(x);
        }
        (rate, extra)
    }
}

#[cfg(test)]
mod tests;
