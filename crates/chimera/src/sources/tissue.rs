//! Self-oscillating vocal folds. Each side has independently moving
//! inferior and superior edges connected by an elastic spring. The two
//! sides share the airflow and contact forces. Positive displacement opens
//! the glottis on either side. At equal tension we can solve just one side.
//!
//! Based on the separated-jet two-mass model in Lucero & Gajo (2006),
//! Commun. Math. Sci. 4, 453–469, eqs. 2.6–2.7. CGS throughout. Here the
//! pressure drop comes from the two ends of the airway port. Bernoulli
//! supplies a *pressure distribution*, never a second injected airflow.
//! The port itself still carries momentum, viscous loss and turbulence.
//! The moving walls displace air on both sides of the port. These signed
//! volume velocities are conjugate to the forces on the two margins.

use crate::airway::network::{is_denormal, tiny};
use crate::math::{clamp, js_max, js_min, smoothstep, sqrt};
use crate::physics::CM_H2O;

use super::glottis::GlottisParams;

// 1 N/m = 1000 dyn/cm. Material constants are per reference fold.
const LOWER_MASS: f64 = 0.125;
const UPPER_MASS: f64 = 0.025;
const LOWER_K: f64 = 80_000.0;
const UPPER_K: f64 = 8_000.0;
const COUPLING: f64 = 25_000.0;
pub(crate) const LENGTH: f64 = 1.4;
const DEPTH: f64 = 0.25;
const UPPER_DEPTH: f64 = 0.05;
// CGS nonlinear spring coefficients, Ishizaka–Flanagan configuration
// (https://www2.ims.uni-stuttgart.de/EGG/pagem8.htm).
const STRETCH: f64 = 100.0;
const IMPACT: f64 = 500.0;
// Free-running rate of the reference pair at 8 cm H₂O (see tests).
const REF_HZ: f64 = 148.55;

/// Last mechanical sample in reference coordinates. Displacements and
/// velocities are the means of the two sides. Add each offset for the
/// left fold and subtract it for the right. Cycles count measured openings.
#[derive(Clone, Copy, Debug, Default)]
pub struct TissueState {
    pub steps: u32,
    pub cycles: u32,
    pub lower: f64,
    pub upper: f64,
    pub lower_velocity: f64,
    pub upper_velocity: f64,
    pub lower_offset: f64,
    pub upper_offset: f64,
    pub lower_velocity_offset: f64,
    pub upper_velocity_offset: f64,
    pub asymmetry: f64,
    pub lower_gap: f64,
    pub upper_gap: f64,
    pub drive: f64,
    pub upper_drive: f64,
    pub hz: f64,
    pub voicing: f64,
}

/// Dimensionless multipliers on the reference pair, independent of pitch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Material {
    pub upper_mass: f64,
    pub coupling: f64,
    pub damping: f64,
    pub gap: f64,
    pub asymmetry: f64,
}

impl Material {
    pub const REFERENCE: Self = Self { upper_mass: 1.0, coupling: 1.0, damping: 1.0, gap: 1.0, asymmetry: 0.0 };
}

/// Slowly changing posture and small perturbations of the tissue parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct Motor {
    pub hz: f64,
    pub engagement: f64,
    pub compression: f64,
    pub recruitment: f64,
    pub spread: f64,
    pub period_scale: f64,
    pub loss_scale: f64,
}

/// Mechanical control values. No phase, pitch signal, impulse train or
/// external displacement is used to advance the two masses.
#[derive(Clone, Copy, Debug)]
struct Load {
    /// Ratio of the elastic timescale to the reference, and static compliance.
    speed: f64,
    compliance: f64,
    gap: f64,
    taper: f64,
    damping: f64,
    upper_loss_delta: f64,
    upper_mass: f64,
    coupling: f64,
    supra: f64,
    /// Projection of common pressure onto the vibrating medial surface.
    projection: f64,
}

/// A linear slit with a mean half-gap x and end points x ± taper.
/// Return the mean open half-gap and the fraction in contact. The mean
/// compression is x minus the opening, so a partially touching fold resists
/// contact only along the closed part. The rectangular limit needs no divide.
#[inline]
fn section(x: f64, taper: f64) -> (f64, f64) {
    if x >= taper {
        (x, 0.0)
    } else if x <= -taper {
        (0.0, 1.0)
    } else {
        let open = (x + taper) / (2.0 * taper);
        (0.5 * (x + taper) * open, 1.0 - open)
    }
}

/// Minimum along a convex medial surface. For width a + (b-a)t -
/// span*t*(1-t), the constriction moves continuously between stations.
/// A rounded margin bulges in by at most 4% of the mean open width.
/// It flattens under load, down to 1.3% at full contact effort.
#[inline]
fn throat(a: f64, b: f64, flattening: f64) -> f64 {
    let span = (0.08 - 0.054 * flattening) * (a + b);
    let d = span - (a - b).abs();
    let narrow = js_min(a, b);
    if d > 0.0 { narrow - d * d / (4.0 * span) } else { narrow }
}

/// The elastic force increases faster at large displacements.
#[inline]
fn stretch(x: f64) -> f64 {
    x * (1.0 + STRETCH * x * x)
}

/// Integrate compression over the part of the length in contact. This
/// force acts equally on both margins, regardless of individual tension.
#[inline]
fn collision(slit: f64, open: f64, taper: f64) -> f64 {
    if slit >= taper {
        return 0.0;
    }
    let square = if slit <= -taper { slit * slit + taper * taper } else { 0.5 * (taper - slit) * (taper - slit) };
    3.0 * (slit - open) * (1.0 + IMPACT * square)
}

impl TissueState {
    /// Retain the mean displacement and velocity when returning to the
    /// symmetric solution. Fade the mismatch for many cycles before
    /// discarding any differential motion. Never restart a cycle.
    #[inline]
    fn balance(&mut self, target: f64, k: f64) {
        if target != 0.0 || self.asymmetry != 0.0 {
            self.asymmetry += k * (target - self.asymmetry);
            if target == 0.0 && self.asymmetry.abs() < 1e-10 {
                self.asymmetry = 0.0;
                self.lower_offset = 0.0;
                self.upper_offset = 0.0;
                self.lower_velocity_offset = 0.0;
                self.upper_velocity_offset = 0.0;
            }
        }
    }

    /// Symplectic position update with the dashpots treated implicitly.
    /// Divide by fold length and depth common to mass, stiffness and load.
    /// For time ratio q and compliance c, m scales as 1/(cq²), k as 1/c
    /// and r as 1/(cq). At a steady posture only the air supplies energy.
    #[inline]
    /// Return signed volume velocities into the upstream and downstream
    /// nodes for both folds in reference coordinates (cm³/s).
    fn advance(&mut self, dt: f64, pressure: f64, load: Load) -> [f64; 2] {
        // A very slight convergence gives air access to the lower edge
        // even from rest. Above the constriction the jet has detached.
        let a = load.gap + 0.0003 + self.lower;
        let b = load.gap + self.upper;
        let (inlet, contact1) = section(a, load.taper);
        let (outlet, contact2) = section(b, load.taper);
        let transfer = if inlet > outlet && pressure > 0.0 {
            let ratio = outlet / inlet;
            // Pressure only acts along the length open to the jet
            // (Birkholz 2011, eq. 3). Regularize the last 10 µm.
            let exposed = (1.0 - contact1) * js_min(1.0, inlet * 1000.0);
            (1.0 - ratio * ratio) * exposed
        } else {
            0.0
        };
        // The detached jet is at pharyngeal pressure. Expose the upper
        // edge and the common pressure component of the lower edge.
        let common = load.projection * load.supra;
        let drive = pressure * (LENGTH * DEPTH) * transfer + common * (LENGTH * DEPTH) * (1.0 - contact1);
        let upper_drive = common * (LENGTH * UPPER_DEPTH) * (1.0 - contact2);
        let c1 = collision(a, inlet, load.taper);
        let c2 = collision(b, outlet, load.taper);
        // Tension factors Q = 1 ± asymmetry. Following Döllinger et al.
        // (MAVEBA 2001), Q scales each side's springs and divides its
        // masses. The air and the collision springs see the full slit.
        // Contact increases the internal viscous loss of each side.
        let velocities = |side: f64| {
            let (q, x, y, vx, vy) = if side == 0.0 {
                (1.0, self.lower, self.upper, self.lower_velocity, self.upper_velocity)
            } else {
                (
                    1.0 + side * self.asymmetry,
                    self.lower + side * self.lower_offset,
                    self.upper + side * self.upper_offset,
                    self.lower_velocity + side * self.lower_velocity_offset,
                    self.upper_velocity + side * self.upper_velocity_offset,
                )
            };
            let spring = q * load.coupling * (x - y);
            let lower = load.compliance * drive - spring - LOWER_K * (q * stretch(x) + c1);
            let upper = load.compliance * upper_drive + spring - UPPER_K * (q * stretch(y) + c2);
            let r1 = load.damping + 1500.0 * x * x + 12.0 * contact1;
            let r2 = load.damping + load.upper_loss_delta + 1500.0 * y * y + 12.0 * contact2;
            let h1 = dt * load.speed * q / LOWER_MASS;
            let h2 = dt * load.speed * q / load.upper_mass;
            ((vx + h1 * load.speed * lower) / (1.0 + h1 * r1), (vy + h2 * load.speed * upper) / (1.0 + h2 * r2))
        };
        if self.asymmetry == 0.0 {
            (self.lower_velocity, self.upper_velocity) = velocities(0.0);
        } else {
            let (left1, left2) = velocities(1.0);
            let (right1, right2) = velocities(-1.0);
            self.lower_velocity = 0.5 * (left1 + right1);
            self.upper_velocity = 0.5 * (left2 + right2);
            self.lower_velocity_offset = 0.5 * (left1 - right1);
            self.upper_velocity_offset = 0.5 * (left2 - right2);
            self.lower_offset += dt * self.lower_velocity_offset;
            self.upper_offset += dt * self.upper_velocity_offset;
        }
        self.lower += dt * self.lower_velocity;
        self.upper += dt * self.upper_velocity;
        self.drive = drive;
        self.upper_drive = upper_drive;
        self.lower_gap = load.gap + 0.0003 + self.lower;
        self.upper_gap = load.gap + self.upper;

        // Transpose the pressure-to-force map at this very same opening.
        // Two sides times mean velocity also holds for unequal tensions.
        // A positive opening velocity takes air out of the nodes.
        let lower = (2.0 * LENGTH * DEPTH) * self.lower_velocity;
        let upper = (2.0 * LENGTH * UPPER_DEPTH) * self.upper_velocity;
        let through = lower * transfer;
        let swept = load.projection * (lower * (1.0 - contact1) + upper * (1.0 - contact2));
        [-through, through - swept]
    }
}

#[derive(Clone, Debug)]
pub(super) struct Folds {
    pub active: bool,
    pub state: TissueState,
    pub wall_flow: [f64; 2],
    length: f64,
    scale: f64,
    target: Material,
    outside: f64,
    upper_mass: f64,
    coupling: f64,
    gap: f64,
    taper: f64,
    leak: f64,
    flattening: f64,
    damping: f64,
    upper_loss_delta: f64,
    compliance: f64,
    speed: f64,
    adjustment: f64,
    armed: bool,
    air_work: bool,
    elapsed: f64,
    requested: f64,
    previous: bool,
    last_period: f64,
}

impl Default for Folds {
    fn default() -> Self {
        Self {
            active: false,
            state: TissueState::default(),
            wall_flow: [0.0; 2],
            length: 1.0,
            scale: 1.0,
            target: Material::REFERENCE,
            outside: 0.0,
            upper_mass: UPPER_MASS,
            coupling: COUPLING,
            gap: 0.009,
            taper: 0.0,
            leak: 0.0,
            flattening: 0.0,
            damping: 20.0,
            upper_loss_delta: 0.0,
            compliance: 1.0,
            speed: 0.0,
            adjustment: 1.0,
            armed: false,
            air_work: false,
            elapsed: 0.0,
            requested: 0.0,
            previous: false,
            last_period: 0.0,
        }
    }
}

impl Folds {
    pub fn reset(&mut self) {
        *self = Self {
            active: self.active,
            length: self.length,
            scale: self.scale,
            target: self.target,
            ..Self::default()
        };
    }

    pub fn set(&mut self, active: bool, length: f64, scale: f64, material: Material) {
        if active != self.active {
            let (steps, cycles) = (self.state.steps, self.state.cycles);
            *self = Self::default();
            self.state.steps = steps;
            self.state.cycles = cycles;
        }
        self.active = active;
        self.length = length;
        self.scale = scale;
        self.target = material;
    }

    /// Time since a measured event for the scope and the ventricular
    /// constriction. No wrap or new cycle without another real crossing.
    pub fn phase(&self) -> f64 {
        if self.last_period > 0.0 {
            js_min(1.0, self.elapsed / self.last_period)
        } else if self.state.cycles > 0 {
            1.0
        } else {
            0.0
        }
    }

    /// One update per airway sample. Pitch is a request to the laryngeal
    /// muscles. The passive mechanical pair determines when the next cycle occurs.
    #[inline]
    pub fn step(&mut self, p: &GlottisParams, fs: f64, pressure: f64, supra: f64, motor: Motor) -> f64 {
        let dt = 1.0 / fs;
        let target = clamp(motor.hz, 36.0, 1500.0);
        // At 8 cm H₂O the fixed-load pair slows from 148.55 to 144.71
        // Hz at ±8%. Prepare a slightly higher tension before the cycle
        // observer can act. Swapping sides cannot affect the target.
        let bias = 4.2 * self.state.asymmetry * self.state.asymmetry;
        let speed = (target / REF_HZ) * (1.0 + bias) * self.adjustment * (1.0 / motor.period_scale);
        let k = dt * 350.0;
        self.state.balance(self.target.asymmetry, k);
        self.upper_mass += k * (UPPER_MASS * self.target.upper_mass - self.upper_mass);
        // Shear stiffness varies inversely with the depth of tissue
        // engaged between the two moving margins.
        let depth = 1.0 + p.natural * (0.42 * smoothstep(0.34, 1.0, p.effort) - 0.18) + 0.08 * motor.recruitment;
        self.coupling += k * (COUPLING * self.target.coupling / depth - self.coupling);
        if self.speed == 0.0 {
            self.speed = speed;
        }
        self.speed += (dt * 1200.0) * (speed - self.speed);
        let squeeze = clamp(p.closure, 0.0, 1.0);
        let lax = clamp(p.open_quotient - 0.58 - motor.compression, -0.2, 0.45);
        let compliance = (0.85 + 0.15 * p.thickness) / sqrt(clamp(self.speed * self.length, 0.60, 2.8));
        let width = 2.0 * LENGTH * self.length * self.scale;
        // The two margins can lose synchrony on a soft, breathy vowel.
        // Adduct the relaxed edges slightly more at low effort. Leave
        // the posterior leak, deliberate abduction and air supply alone.
        let mut opening = 0.009 + 0.020 * lax + 0.030 * js_max(0.0, lax);
        if self.state.asymmetry != 0.0 {
            // The control is even in left/right tension. At the maximum
            // imbalance the softest, most relaxed edge closes up to
            // 27.36% of its *rest* gap (under 2% for a 3% imbalance).
            let recruit = 19.0 * self.state.asymmetry * self.state.asymmetry * p.natural * smoothstep(0.72, 0.30, p.effort);
            opening *= 1.0 - recruit * smoothstep(0.0, 0.18, lax);
        }
        let rest = opening * compliance * self.target.gap;
        let abducted = js_max(0.0, p.abduction);
        let posterior = js_min(abducted, p.posterior);
        // A posterior leak carries flow through the port but does not
        // pull the vibrating part of the fold away from its opposite.
        let widened = (abducted - posterior) * p.inverse_area_scale;
        let apart = (abducted - posterior) / width;
        let gap = rest + apart - 0.045 * squeeze;
        // Comfortable phonation can close front-to-back, pressed voice
        // more nearly all at once (Orlikoff et al., PMCID PMC3508318).
        // Interpolate between rectangular and triangular resting slits.
        // A loaded, thick edge can present a flatter medial surface.
        // Leave the edge rounded in head voice and at low effort.
        let flat = p.natural * p.contact_strength * p.thick * (1.0 - p.register) * smoothstep(0.16, 0.70, p.effort);
        let tilt = clamp(
            0.25 + 0.55 * motor.spread + 0.25 * (1.0 - p.thick) + 0.15 * p.register
                - 0.6 * (p.closure_sharpness - 0.35),
            0.05,
            1.0,
        );
        self.taper += k * ((rest * tilt * (1.0 - 0.70 * flat) + apart) * (1.0 - squeeze) - self.taper);
        self.flattening += k * (flat - self.flattening);
        let inactive = p.amplitude <= 0.0;
        let engagement = if inactive { 0.0 } else { motor.engagement };
        let spread = if inactive { 1.0 } else { smoothstep(0.045, 0.17, widened) };
        let damp = 20.0 * self.target.damping - 3.0 * (p.closure_sharpness - 0.25) + 55.0 * spread + 38.0 * squeeze;
        self.upper_loss_delta += k * (40.0 * self.target.damping * (motor.loss_scale - 1.0) - self.upper_loss_delta);
        self.compliance += k * (compliance - self.compliance);
        self.gap += k * (gap - self.gap);
        self.damping += k * (damp - self.damping);
        self.leak += k * ((p.chink + posterior) * (1.0 - 0.92 * squeeze) - self.leak);
        // Backing tissue follows changes of the mean pharyngeal load.
        // Project the remaining common pressure on a linearly moving
        // surface (anchored at one side, free at the other).
        self.outside += (190.0 * dt) * (supra - self.outside);
        // The medial surface becomes thinner at high tension. This
        // bounded depth law is a model assumption, not a measured curve.
        let projection = 0.5 * (1.0 - 0.35 * smoothstep(1.25, 2.6, self.speed * self.length));
        let load = Load {
            speed: self.speed,
            compliance: self.compliance,
            gap: self.gap,
            taper: self.taper,
            damping: self.damping,
            upper_loss_delta: self.upper_loss_delta,
            upper_mass: self.upper_mass,
            coupling: self.coupling,
            supra: engagement * clamp(supra - self.outside, -35.0 * CM_H2O, 35.0 * CM_H2O),
            projection,
        };
        let dp = engagement * clamp(pressure, 0.0, 35.0 * CM_H2O);
        let old = self.state.lower;
        let flow = self.state.advance(dt, dp, load);
        // The mean of a fixed-end sinusoidal mode along the fold is 2/π.
        // Its effective length and two transverse dimensions restore the
        // scale factored out of the mechanical equations above.
        let volume = engagement * (2.0 / crate::math::PI) * self.length * self.scale * self.scale;
        self.wall_flow = [volume * flow[0], volume * flow[1]];
        self.state.steps = self.state.steps.wrapping_add(1);
        self.observe(old, fs, target);
        // The narrowest cross-section of the two moving margins determines
        // the membranous area. A posterior gap leaks independently of contact.
        let a = section(self.state.lower_gap, self.taper).0;
        let b = section(self.state.upper_gap, self.taper).0;
        let opening = throat(a, b, self.flattening);
        self.leak + width * opening
    }

    fn observe(&mut self, old: f64, fs: f64, target: f64) {
        // The margins can bounce across rest when a silent closure
        // is released. Such motion still opens the port, but it is not
        // a sung cycle unless the air did work during the excursion.
        if !self.air_work {
            let s = &self.state;
            self.air_work = s.drive * s.lower_velocity + s.upper_drive * s.upper_velocity > 0.0;
        }
        self.elapsed += 1.0;
        self.requested += target;
        if self.state.lower < -0.0006 {
            self.armed = true;
        }
        if self.armed && old < 0.0 && self.state.lower >= 0.0 {
            self.armed = false;
            let after = self.state.lower / (self.state.lower - old);
            let period = self.elapsed - after;
            if !self.air_work {
                self.state.hz = 0.0;
                self.last_period = 0.0;
            } else if self.previous && period > fs / 2400.0 {
                self.state.cycles = self.state.cycles.wrapping_add(1);
                self.state.hz = fs / period;
                self.last_period = period;
                // Compare the intended and observed *periods* after closure.
                // A bounded, slow tension trim compensates for changes in
                // pressure and vocal-tract loading. It cannot initiate motion.
                let ratio = (self.requested - after * target) / fs;
                if (0.5..1.45).contains(&ratio) {
                    let gain = js_min(0.45, 55.0 * period / fs);
                    self.adjustment = clamp(self.adjustment + gain * (ratio - 1.0), 0.55, 1.28);
                }
            }
            self.previous = self.air_work;
            self.air_work = false;
            self.elapsed = after;
            self.requested = after * target;
        }
        if self.elapsed > fs * 0.05 || (self.last_period > 0.0 && self.elapsed > 2.1 * self.last_period) {
            self.state.hz = 0.0;
            self.previous = false;
            self.air_work = false;
            self.last_period = 0.0;
            self.elapsed = 0.0;
            self.requested = 0.0;
            self.adjustment = 1.0;
        }
        let sounding = if self.state.hz > 0.0 { 1.0 } else { 0.0 };
        self.state.voicing += (180.0 / fs) * (sounding - self.state.voicing);
    }

    pub fn flush_tiny(&mut self) {
        tiny(&mut self.state.lower);
        tiny(&mut self.state.upper);
        tiny(&mut self.state.lower_velocity);
        tiny(&mut self.state.upper_velocity);
        tiny(&mut self.state.lower_offset);
        tiny(&mut self.state.upper_offset);
        tiny(&mut self.state.lower_velocity_offset);
        tiny(&mut self.state.upper_velocity_offset);
        tiny(&mut self.state.asymmetry);
        tiny(&mut self.state.voicing);
        tiny(&mut self.taper);
        tiny(&mut self.gap);
        tiny(&mut self.leak);
        tiny(&mut self.flattening);
        tiny(&mut self.wall_flow[0]);
        tiny(&mut self.wall_flow[1]);
        tiny(&mut self.outside);
        tiny(&mut self.upper_loss_delta);
    }

    pub fn denormals(&self) -> usize {
        [
            self.state.lower,
            self.state.upper,
            self.state.lower_velocity,
            self.state.upper_velocity,
            self.state.lower_offset,
            self.state.upper_offset,
            self.state.lower_velocity_offset,
            self.state.upper_velocity_offset,
            self.state.asymmetry,
            self.state.voicing,
            self.taper,
            self.gap,
            self.leak,
            self.flattening,
            self.outside,
            self.wall_flow[0],
            self.wall_flow[1],
            self.upper_loss_delta,
        ]
        .iter()
        .filter(|x| is_denormal(**x))
        .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::glottis::{DEFAULT_GLOTTIS, ParametricGlottis};

    // Isolate the mechanical system: no pitch servo, jitter, airway,
    // independent excitation or parameter changes anywhere in a run.
    const FIXED: Load = Load {
        speed: 1.0,
        compliance: 1.0,
        gap: 0.009,
        taper: 0.0,
        damping: 20.0,
        upper_loss_delta: 0.0,
        upper_mass: UPPER_MASS,
        coupling: COUPLING,
        supra: 0.0,
        projection: 0.5,
    };

    #[derive(Default, Debug)]
    struct Trace {
        n: usize,
        pairs: usize,
        hz: f64,
        peak: f64,
        first: f64,
        lag: f64,
        work: f64,
        loss: f64,
        energy_change: f64,
        contact: usize,
    }

    // Mean energy per fold. Each fold has one coupling spring. Each
    // collision spring depends on the total gap and stores energy just
    // once for the pair. It has twice the travel of the half-gap.
    fn energy(s: TissueState, load: Load) -> f64 {
        let compression1 = js_min(0.0, s.lower_gap);
        let compression2 = js_min(0.0, s.upper_gap);
        assert_eq!(load.taper, 0.0);
        let potential = |x: f64, eta: f64| x * x * (1.0 + 0.5 * eta * x * x);
        let contact = 3.0 * (LOWER_K * potential(compression1, IMPACT) + UPPER_K * potential(compression2, IMPACT));
        let side = |sign: f64| {
            let q = 1.0 + sign * s.asymmetry;
            let x = s.lower + sign * s.lower_offset;
            let y = s.upper + sign * s.upper_offset;
            let vx = s.lower_velocity + sign * s.lower_velocity_offset;
            let vy = s.upper_velocity + sign * s.upper_velocity_offset;
            let kinetic = (LOWER_MASS * vx * vx + load.upper_mass * vy * vy) / (q * load.speed * load.speed);
            let elastic = LOWER_K * potential(x, STRETCH) + UPPER_K * potential(y, STRETCH)
                + load.coupling * (x - y) * (x - y);
            kinetic + q * elastic
        };
        0.5 * (0.5 * (side(-1.0) + side(1.0)) + contact) / load.compliance
    }

    fn trace(s: &mut TissueState, fs: usize, p: f64, load: Load) -> Trace {
        let dt = 1.0 / fs as f64;
        let mut t = Trace::default();
        let mut last = None;
        let mut from = 0.0;
        let mut elapsed = 0.0;
        for i in 0..fs {
            let old = *s;
            s.advance(dt, p * CM_H2O, load);
            if i < fs / 100 {
                t.first = js_max(t.first, s.lower.abs());
            }
            if i < fs / 2 {
                continue;
            }
            if i == fs / 2 {
                t.energy_change = -energy(old, load);
            }
            t.peak = js_max(t.peak, s.lower.abs());
            if s.upper_gap <= 0.0 || s.lower_gap <= 0.0 {
                t.contact += 1;
            }
            // Work and dissipation in erg for this half second, per side.
            t.work += s.drive * (s.lower - old.lower) + s.upper_drive * (s.upper - old.upper);
            let power = |sign: f64| {
                let x = old.lower + sign * old.lower_offset;
                let y = old.upper + sign * old.upper_offset;
                let vx = s.lower_velocity + sign * s.lower_velocity_offset;
                let vy = s.upper_velocity + sign * s.upper_velocity_offset;
                let r1 = load.damping + 1500.0 * x * x + if old.lower_gap < 0.0 { 12.0 } else { 0.0 };
                let r2 = load.damping + load.upper_loss_delta + 1500.0 * y * y + if old.upper_gap < 0.0 { 12.0 } else { 0.0 };
                r1 * vx * vx + r2 * vy * vy
            };
            t.loss += dt * 0.5 * (power(-1.0) + power(1.0)) / (load.speed * load.compliance);
            // Independent of Folds::observe. Verify the lower edge leads.
            if old.lower < 0.0 && s.lower >= 0.0 {
                let now = dt * (i as f64 - s.lower / (s.lower - old.lower));
                if let Some(start) = last {
                    elapsed += now - start;
                    t.n += 1;
                }
                last = Some(now);
                from = now;
            }
            if from > 0.0 && old.upper < 0.0 && s.upper >= 0.0 {
                t.lag += dt * (i as f64 - s.upper / (s.upper - old.upper)) - from;
                t.pairs += 1;
                from = 0.0;
            }
        }
        t.energy_change += energy(*s, load);
        if t.n > 0 {
            t.hz = t.n as f64 / elapsed;
        }
        if t.pairs > 0 {
            t.lag /= t.pairs as f64;
        }
        t
    }

    #[test]
    fn unequal_folds_exchange_sides_without_changing_the_sound_source() {
        let mut a = TissueState { asymmetry: 0.08, ..TissueState::default() };
        let mut b = TissueState { asymmetry: -0.08, ..TissueState::default() };
        let mut offset = 0.0;
        for i in 0..96000 {
            a.advance(1.0 / 96000.0, 8.0 * CM_H2O, FIXED);
            b.advance(1.0 / 96000.0, 8.0 * CM_H2O, FIXED);
            assert_eq!((a.lower_gap, a.upper_gap), (b.lower_gap, b.upper_gap));
            assert_eq!((a.lower_offset, a.upper_offset), (-b.lower_offset, -b.upper_offset));
            if i >= 48000 {
                offset = js_max(offset, a.lower_offset.abs());
            }
        }
        assert!(offset > 0.001, "motion must separate at unequal tension: {offset}");
    }

    #[test]
    fn both_sides_need_work_from_air_to_keep_moving() {
        for asymmetry in [0.04, 0.08, 0.12] {
            let mut s = TissueState { asymmetry, ..TissueState::default() };
            let run = trace(&mut s, 96000, 8.0, FIXED);
            let residual = (run.work - run.loss - run.energy_change).abs() / run.work;
            eprintln!("asymmetry {asymmetry}, energy residual {residual:.6}: {run:?}");
            assert!(run.n > 50 && run.contact > 0 && run.loss > 0.0 && run.work > 0.0);
            assert!(residual < 0.01);
            let coast = trace(&mut s, 96000, 0.0, FIXED);
            assert!(coast.peak < 1e-12 && coast.work == 0.0 && energy(s, FIXED) < 1e-18);
            // Even motion hidden from the mean opening has to die away.
            s.lower_velocity_offset = 12.0;
            s.upper_velocity_offset = -6.0;
            assert!(energy(s, FIXED) > 1.0);
            trace(&mut s, 96000, 0.0, FIXED);
            assert!(energy(s, FIXED) < 1e-18);
        }
    }

    #[test]
    fn constriction_moves_continuously_and_a_sealed_margin_never_passes_air() {
        for flat in [0.0, 0.5, 1.0] {
            for a in [0.0, 0.001, 0.025, 0.080] {
                assert_eq!(throat(a, 0.0, flat), 0.0);
                for b in [0.0, 0.001, 0.025, 0.030, 0.080] {
                    let slit = throat(a, b, flat);
                    assert_eq!(slit, throat(b, a, flat));
                    assert!((0.0..=js_min(a, b)).contains(&slit));
                }
            }
            // A straight line joining the two stations would change slope
            // abruptly at zero even when the folds are apart.
            let f = |x| throat(0.02 + x, 0.02 - x, flat);
            let h = 1e-7;
            assert!((f(h) + f(-h) - 2.0 * f(0.0)).abs() / h < 0.001);
        }
        assert!(throat(0.02, 0.02, 1.0) > throat(0.02, 0.02, 0.0));
    }

    #[test]
    fn contact_and_spring_force_are_local_to_the_closed_part() {
        const N: usize = 4096;
        for taper in [0.0, 0.002, 0.013, 0.07] {
            for x in [-0.1, -0.003, 0.0, 0.0015, 0.025] {
                let (open, touching) = section(x, taper);
                let mut sum = [0.0; 3];
                for i in 0..N {
                    let local = x + taper * ((2 * i + 1) as f64 / N as f64 - 1.0);
                    sum[0] += js_max(local, 0.0);
                    if local < 0.0 {
                        sum[1] += 1.0;
                        sum[2] += 3.0 * local * (1.0 + IMPACT * local * local);
                    }
                }
                let avg = sum.map(|y| y / N as f64);
                assert!((open - avg[0]).abs() < 1e-8);
                assert!((touching - avg[1]).abs() <= 1.0 / (N as f64));
                assert!((collision(x, open, taper) - avg[2]).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn displaced_air_and_tissue_exchange_the_same_power() {
        // Pressures relative to the backing. Check only pressure work,
        // independently of changes in spring and collision energy.
        let mut s = TissueState { asymmetry: 0.11, ..Default::default() };
        let mut motion = [false; 2];
        let mut closed = false;
        for i in 0..8000 {
            let dp = if i < 7000 { 8.0 * CM_H2O } else { 0.0 };
            let supra = if i % 311 < 143 { -0.8 } else { 1.1 } * CM_H2O;
            let projection = if i < 3000 { 0.5 } else { 0.325 };
            let load = Load { taper: 0.004, supra, projection, ..FIXED };
            let sealed = s.lower + load.gap + 0.0003 <= -load.taper && s.upper + load.gap <= -load.taper;
            let [below, above] = s.advance(1.0 / 96000.0, dp, load);
            if sealed {
                closed = true;
                assert_eq!([below, above], [0.0; 2]);
            }
            if dp == 0.0 {
                assert_eq!(below, 0.0);
            }
            motion[0] |= below < -0.1;
            motion[1] |= below > 0.1;
            let tissue = 2.0 * (s.drive * s.lower_velocity + s.upper_drive * s.upper_velocity);
            let air = (dp + supra) * below + supra * above;
            let scale = 1.0 + ((dp + supra) * below).abs() + (supra * above).abs();
            assert!((air + tissue).abs() < 1e-13 * scale, "step {i}, {air} + {tissue}");
        }
        assert!(closed && motion == [true, true]);
    }

    #[test]
    fn wall_flow_scales_with_volume_and_clears_on_mute_or_reset() {
        let motor = Motor { hz: 150.0, engagement: 1.0, compression: 0.0, recruitment: 0.0, spread: 0.0, period_scale: 1.0, loss_scale: 1.0 };
        let mut folds = Folds::default();
        folds.set(true, 1.0, 1.0, Material::REFERENCE);
        let mut small = folds.clone();
        small.set(true, 1.0, 0.5, Material::REFERENCE);
        let mut p = GlottisParams { amplitude: 1.0, abduction: 0.0, ..DEFAULT_GLOTTIS };
        for _ in 0..1024 {
            for f in [&mut folds, &mut small] {
                f.step(&p, 96000.0, 8.0 * CM_H2O, CM_H2O, motor);
            }
            assert_eq!(folds.wall_flow.map(|v| v * 0.25), small.wall_flow);
        }
        assert_ne!(folds.wall_flow, [0.0; 2]);
        p.amplitude = 0.0;
        folds.step(&p, 96000.0, 8.0 * CM_H2O, CM_H2O, motor);
        assert_eq!(folds.wall_flow, [0.0; 2]);
        small.reset();
        assert_eq!(small.wall_flow, [0.0; 2]);
    }

    #[test]
    fn strongly_driven_contact_and_extreme_bends_stay_finite() {
        for fs in [60_000.0, 96_000.0] {
            for (gap, asymmetry) in [(0.7, 0.0), (1.3, 0.0), (0.7, 0.12), (1.3, 0.12)] {
                let mut folds = Folds::default();
                let material = Material { upper_mass: 0.8, coupling: 1.2, damping: 0.8, gap, asymmetry };
                folds.set(true, 0.21, 0.59, material);
                let mut p = GlottisParams { thickness: 1.3, closure_sharpness: 1.0, ..DEFAULT_GLOTTIS };
                for i in 0..75000 {
                    p.closure = if i % 5003 < 911 { 1.0 } else { 0.0 };
                    let hz = if i % 7079 < 4027 { 1e6 } else { 35.0 };
                    let dp = if i % 103 < 83 { 35.0 } else { -5.0 };
                    let motor = Motor {
                        engagement: 1.0,
                        hz,
                        compression: 0.0,
                        recruitment: 0.0,
                        spread: 0.5,
                        period_scale: 0.65,
                        loss_scale: 0.7,
                    };
                    let supra = if i % 817 < 487 { 35.0 } else { -35.0 };
                    let area = folds.step(&p, fs, dp * CM_H2O, supra * CM_H2O, motor);
                    let s = folds.state;
                    assert!(
                        folds.wall_flow.iter().all(|x| x.is_finite())
                            && (0.0..1.0).contains(&area)
                            && s.lower.abs() + s.lower_offset.abs() < 0.5
                            && s.upper.abs() + s.upper_offset.abs() < 0.5
                            && s.lower_velocity_offset.is_finite() && s.upper_velocity_offset.is_finite(),
                        "{i}, fs={fs} gap={gap}: {s:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn steady_air_alone_starts_and_pays_for_the_motion() {
        let mut s = TissueState::default();
        let rest = trace(&mut s, 96000, 0.0, FIXED);
        assert_eq!((rest.n, rest.peak, rest.work), (0, 0.0, 0.0));
        let run = trace(&mut s, 96000, 8.0, FIXED);
        eprintln!("steady pressure: {run:?}");
        assert!(run.n > 50 && run.peak > 0.01 && run.peak > run.first * 1.1);
        assert!(run.contact > 0 && run.lag > 0.0 && run.lag * run.hz < 0.5);
        assert!(run.work > 0.0 && run.loss > 0.0);
        assert!((run.work - run.loss - run.energy_change).abs() < 0.04 * run.work);
        let coast = trace(&mut s, 96000, 0.0, FIXED);
        eprintln!("after pressure removal: {coast:?}");
        assert!(coast.first > 0.001 && coast.peak < 1e-12 && coast.work == 0.0);
        let restart = trace(&mut s, 96000, 8.0, FIXED);
        assert!((restart.hz - run.hz).abs() < 0.1);
    }

    #[test]
    fn count_paired_margin_crossings_even_when_the_last_period_is_incomplete() {
        // Each opening pair gives a lag. A period requires a further
        // lower-edge crossing, which can be outside the observation window.
        let t = trace(&mut TissueState::default(), 96000, 1.75, FIXED);
        assert_eq!(t.pairs, t.n + 1);
        assert!((t.lag * 1000.0 - 1.055).abs() < 0.004, "{t:?}");
    }

    #[test]
    fn pressure_and_damping_can_each_prevent_self_oscillation() {
        for (pressure, load) in
            [(0.5, FIXED), (1.75, Load { damping: 200.0, ..FIXED }), (8.0, Load { gap: 0.15, ..FIXED })]
        {
            let stopped = trace(&mut TissueState::default(), 96000, pressure, load);
            eprintln!("control p={pressure}, {load:?}: {stopped:?}");
            assert!(stopped.first > 0.0 && stopped.n == 0 && stopped.work.abs() < 1e-5);
        }
        let weak = trace(&mut TissueState::default(), 96000, 1.75, FIXED);
        assert!(weak.work > 1.0 && weak.n > 20);
        let base = trace(&mut TissueState::default(), 96000, 8.0, FIXED);
        // Both dashpots ten times stiffer need not quench ALL motion at
        // high pressure. Test residual work even if the gap never closes.
        let overdamped = trace(&mut TissueState::default(), 96000, 8.0, Load { damping: 200.0, ..FIXED });
        assert!(overdamped.contact == 0 && overdamped.work < 0.05 * base.work);
        let light = trace(&mut TissueState::default(), 96000, 8.0, Load { speed: 1.5, ..FIXED });
        assert!((light.hz / base.hz - 1.5).abs() < 0.02);
    }

    #[test]
    fn oscillation_survives_finer_airway_steps() {
        let fine = trace(&mut TissueState::default(), 384000, 8.0, FIXED);
        for rate in [64000, 88200, 96000, 192000] {
            let t = trace(&mut TissueState::default(), rate, 8.0, FIXED);
            eprintln!("fs={rate}, {:.4} Hz, peak {:.6} cm, work {:.3} erg", t.hz, t.peak, t.work);
            assert!((t.hz / fine.hz - 1.0).abs() < 0.01);
            assert!((t.peak / fine.peak - 1.0).abs() < 0.04);
            assert!((t.work / fine.work - 1.0).abs() < 0.05);
        }
        eprintln!("reference: {fine:?}");
    }

    #[test]
    fn pitch_commands_never_substitute_for_air_or_reset_a_running_pair() {
        let mut g = ParametricGlottis::new(96000.0);
        g.set_tissue(true, 1.0, 1.0, Material::REFERENCE);
        g.params = GlottisParams { jitter: 0.0, shimmer: 0.0, drift: 0.0, ..DEFAULT_GLOTTIS };
        for (pressure, target) in [(0.0, 120.0), (-5.0, 660.0), (0.0, 55.0)] {
            g.params.f0 = target;
            for _ in 0..24000 {
                g.next(pressure * CM_H2O);
            }
            let x = g.tissue_state();
            assert_eq!((x.cycles, x.hz, x.lower, x.upper), (0, 0.0, 0.0, 0.0));
        }
        for target in [85.0, 180.0, 220.0, 440.0, 660.0, 990.0] {
            g.params.f0 = target;
            let before = g.tissue_state().cycles;
            for i in 0..48000 {
                if i % 128 == 0 {
                    g.set_tissue(true, 1.0, 1.0, Material::REFERENCE);
                }
                let a = g.next(8.0 * CM_H2O);
                assert!(a.is_finite() && a >= 0.0);
            }
            let x = g.tissue_state();
            eprintln!("requested {target}, measured {:.3} Hz, {} cycles", x.hz, x.cycles - before);
            assert!((x.hz / target - 1.0).abs() < 0.025 && (x.cycles - before) as f64 > 0.35 * target);
        }
        let cycles = g.tissue_state().cycles;
        g.params.amplitude = 0.0;
        g.params.abduction = 0.2;
        for _ in 0..24000 {
            g.next(8.0 * CM_H2O);
        }
        assert_eq!(g.tissue_state().hz, 0.0);
        assert!(g.tissue_state().cycles - cycles < 20);
        assert!(g.tissue_state().voicing < 1e-9);
    }
}
