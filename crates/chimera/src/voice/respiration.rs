//! Quasi-static respiratory drive for the mechanical singer. The airway
//! already computes flow and the pressure waves. Only its net volume change
//! is imposed on these two moving walls at the slower control rate.
//!
//! Volumes are fractions of vital capacity, rates per second, muscle
//! pressures in cm H₂O (positive on expiration). See docs/tissue.md for
//! the evidence and the assumptions behind the time constants.
use super::body::{Body, Step};
use super::human_voice::{LUNG_FULL, LUNG_RECOIL, LUNG_RECOIL_REST as REST, LUNG_VC, VoiceSource};
use crate::airway::network::tiny;
use crate::math::{clamp, js_max, js_min, ln, log2, smoothstep};
use crate::physics::CM_H2O;

pub(super) const ABDOMEN: f64 = 0.35;
const STIFFNESS: f64 = 20.0; // static contribution of the two walls together
const MARGIN: f64 = LUNG_RECOIL * (LUNG_FULL - REST);

/// Composite relaxation pressure, zero at functional residual capacity.
/// At rest, dV/dP is 1 ml/Pa for the reference body (scale compliance
/// with capacity). CM_H2O is in dyn/cm², 10 times the value in Pa.
/// Limit the end stops before the asymptotes.
fn recoil(volume: f64) -> f64 {
    let v = clamp(volume, 0.025, 0.93);
    LUNG_VC / (CM_H2O * 0.1) * REST * (1.0 - REST) * ln(v * (1.0 - REST) / (REST * (1.0 - v)))
}

fn follow(state: &mut f64, target: f64, tau: f64, dt: f64) {
    *state += dt / (dt + tau) * (target - *state);
    tiny(state);
}

#[derive(Default, Debug, Clone)]
pub(super) struct ChestWall {
    /// Allocated once with the voice. Isolated wall tests can omit the external loads.
    pub body: Option<Box<Body>>,
    volume: f64,
    ribs: f64,  // fraction of static compliance, zero before the first sample
    shift: f64, // isovolume displacement towards the ribs
    slow_flow: f64,
    brake: f64, // signed cancellation of the passive recoil
    brace: f64, // expiratory abdominal pressure relative to the ribs
    recruitment: f64, // additional expiratory activity at the start of a swell
    last_pitch: f64,
    diaphragm: f64, // extra inspiratory effort on a downward leap
    load: f64,      // cycle-averaged dynamic pressure
    correction: f64,
}

impl ChestWall {
    pub fn new(size: f64, dt: f64) -> Self {
        Self { body: Some(Box::new(Body::new(size, dt))), ..Self::default() }
    }

    /// Signed rib and abdominal volume excursions relative to relaxed
    /// expiration, inspiratory effort and pressure correction before mixing.
    pub fn motion(&self) -> [f64; 4] {
        if self.ribs == 0.0 {
            return [0.0; 4];
        }
        let v = self.volume - REST;
        let rib = self.ribs * v + self.shift;
        [rib, v - rib, self.diaphragm, self.correction]
    }

    pub fn prepared(&self, pressure: f64) -> f64 {
        pressure * self.recruitment
    }

    pub fn clear(&mut self) {
        if self.ribs != 0.0 {
            let mut body = self.body.take();
            if let Some(b) = &mut body {
                b.reset();
            }
            *self = Self { body, ..Self::default() };
        }
    }

    /// Two Kelvin–Voigt elements under one pressure. R = r(V−REST)+x,
    /// A = a(V−REST)−x. Solve the pressure equality
    /// kR R + nR R' + pR = kA A + nA A' + pA at the end of the step
    /// by backward Euler. Only pA−pR enters the exchange of volume.
    fn advance(&mut self, flow: f64, dt: f64, difference: f64) -> f64 {
        let r = self.ribs;
        let a = 1.0 - r;
        let kr = STIFFNESS / r;
        let ka = STIFFNESS / a;
        let nr = 0.105 * kr;
        let na = 0.043 * ka;
        let drive = difference - (kr + ka) * self.shift + (na * a - nr * r) * flow;
        let impedance = nr + na + dt * (kr + ka);
        let (rate, extra) = if let Some(body) = &mut self.body {
            let before = self.volume - REST - flow * dt;
            let rib = r * before + self.shift;
            body.step(Step {
                dt, flow, fraction: r, rib, abdomen: before - rib, drive, impedance,
                stiffness: kr + ka, rib_spring: kr, rib_damping: nr,
            })
        } else {
            (drive / impedance, 0.)
        };
        self.shift += dt * rate;
        tiny(&mut self.shift);
        // The static part, STIFFNESS*(V−REST), is already in recoil().
        kr * self.shift + nr * (r * flow + rate) + extra
    }

    /// A brief reversal on a descending interval. Use only the score,
    /// before vibrato and acoustic perturbations, and forget across rests.
    fn check_leap(&mut self, pitch: Option<f64>, effort: f64, dt: f64) {
        let next = pitch.unwrap_or(0.0);
        let connected = next >= 40.0 && self.last_pitch >= 40.0 && effort > 0.0;
        let drop = if connected && next < self.last_pitch {
            12.0 * log2(self.last_pitch / next)
        } else {
            0.0
        };
        if connected {
            follow(&mut self.last_pitch, next, 0.074, dt);
        } else {
            self.last_pitch = if effort > 0.0 { next } else { 0.0 };
        }
        let height = 0.42 + 0.58 * smoothstep(130.0, 410.0, self.last_pitch);
        let goal = 0.24 * effort * height * smoothstep(0.8, 5.5, drop);
        follow(&mut self.diaphragm, goal, 0.023, dt);
    }

    /// Return pressure available relative to the set pressure, before
    /// the separate low-volume falloff, pulse and vocal effort.
    pub fn supply(
        &mut self,
        s: &VoiceSource,
        volume: f64,
        gate: f64,
        pitch: Option<f64>,
        drive: f64,
        dt: f64,
    ) -> f64 {
        let support = clamp(s.lung_support, 0.0, 1.0);
        let simple = 1.0 + LUNG_RECOIL * (1.0 - support) * (volume - REST);
        if s.tissue < 0.5 || s.natural <= 0.0 || s.pressure <= 0.0 {
            self.clear();
            return simple;
        }
        let relaxed = recoil(volume);
        let ribs = 1.0 - clamp(s.abdomen, 0.14, 0.55);
        if self.ribs == 0.0 {
            self.volume = volume;
            self.brake = relaxed;
            self.ribs = ribs;
        } else if ribs != self.ribs {
            // Changing compliance must not teleport either wall.
            let old = self.ribs;
            follow(&mut self.ribs, ribs, 0.080, dt);
            self.shift += (old - self.ribs) * (self.volume - REST);
        }
        let flow = (volume - self.volume) / dt;
        self.volume = volume;
        follow(&mut self.slow_flow, flow, 0.021, dt);
        let inspiration = smoothstep(0.0, 0.21, self.slow_flow);
        follow(&mut self.brake, relaxed, 0.092 - 0.067 * inspiration, dt);
        let level = smoothstep(0.02, 0.8, gate);
        let effort = s.pressure * level;
        let brace = 0.46 * s.pressure * support * level - 1.8 * inspiration;
        follow(&mut self.brace, brace, 0.080, dt);
        self.check_leap(pitch, effort, dt);

        // Opposing muscle efforts: −a*brace on ribs, r*brace minus the
        // inspiratory check on the abdomen. Filter only after solving
        // the constraint using the actual volume change.
        // Extra abdominal activity raises the shared pressure via the
        // wall mechanics. Excitation rises faster than it subsides.
        // No prescribed flow, change to lung volume or audio envelope.
        let target = support * drive * smoothstep(135.0, 275.0, self.last_pitch);
        let tau = if target > self.recruitment { 0.010 } else { 0.040 };
        follow(&mut self.recruitment, target, tau, dt);
        let abdomen = s.pressure * self.recruitment / ABDOMEN;
        let wall = self.advance(flow, dt, self.brace - self.diaphragm + abdomen);
        let load = wall - (1.0 - self.ribs) * self.brace;
        follow(&mut self.load, load, 0.021, dt);

        // Calibrate incomplete support to the old full-breath headroom.
        let bound = MARGIN * s.pressure;
        let residual = js_min(1.0, bound / recoil(LUNG_FULL)) * (1.0 - support);
        let loss = relaxed - self.brake * (1.0 - residual);
        self.correction = clamp(loss + self.load, -bound, bound) * level;
        let available = 1.0 + self.correction / js_max(s.pressure, 1.0);
        let mix = clamp(s.natural, 0.0, 1.0) * clamp(s.lungs, 0.0, 1.0);
        simple + mix * (available - simple)
    }

    pub fn denormals(&self) -> usize {
        [
            self.shift,
            self.slow_flow,
            self.brake,
            self.brace,
            self.recruitment,
            self.diaphragm,
            self.load,
        ]
        .iter()
        .filter(|x| crate::airway::network::is_denormal(**x))
        .count() + self.body.as_ref().map_or(0, |b| b.denormals())
    }
}

#[cfg(test)]
mod tests {
    use super::super::human_voice::DEFAULT_SOURCE;
    use super::*;
    use crate::math::{TAU, sin};

    #[test]
    fn switching_coupling_during_an_exhalation_keeps_the_tracheal_reference() {
        use crate::voice::stage::Stage;
        // Allow the loads to settle after drawing the same amount of air.
        // Starting muted or bypassing the middle must not change the final pose.
        let dt = 0.002;
        let run = |muted_from: usize| {
            let mut w = ChestWall::new(1., dt);
            w.ribs = 0.65;
            w.volume = REST + 0.5;
            for j in 0..2200 {
                if j == muted_from { w.body.as_mut().unwrap().configure(Stage { motion: 0., ..Stage::default() }); }
                if j == 600 { w.body.as_mut().unwrap().configure(Stage::default()); }
                let flow = if j < 500 { -0.3 } else { 0. };
                w.volume += dt * flow;
                w.advance(flow, dt, 0.);
                if j >= muted_from && j < 600 { assert_eq!(w.body.as_ref().unwrap().readings(), [0.; 8]); }
            }
            let end = w.body.as_ref().unwrap().readings()[5];
            w.clear();
            w.ribs = 0.65;
            w.volume = REST + 0.2;
            w.advance(0., dt, 0.);
            assert!(w.body.as_ref().unwrap().readings()[5].abs() < 1e-5);
            end
        };
        let all = run(usize::MAX);
        assert!(all > 0.05);
        for start in [0, 250] {
            let reconnected = run(start);
            assert!((reconnected - all).abs() < 1e-8, "{reconnected} vs {all} cm");
        }
    }

    #[test]
    fn both_walls_see_one_pressure_and_account_for_the_work_once() {
        // Impose both directions of flow, then an isovolume manoeuvre.
        // Reconstruct pressure and work independently from the observed
        // volumes. Include the known backward Euler integration loss.
        let mut worst = 0.0_f64;
        for a in [0.14, ABDOMEN, 0.55] {
            let r = 1.0 - a;
            let (kr, ka) = (STIFFNESS / r, STIFFNESS / a);
            let (nr, na) = (0.105 * kr, 0.043 * ka);
            for hz in [250.0, 689.0625, 1500.0] {
                let dt = 1.0 / hz;
                let mut w = ChestWall {
                    ribs: r,
                    volume: REST,
                    ..ChestWall::default()
                };
                let (mut air, mut muscles, mut loss, mut numerical) = (0.0, 0.0, 0.0, 0.0);
                let joules = (CM_H2O * 0.1) * (LUNG_VC * 1e-6);
                for i in 1..=(4.0 * hz) as usize {
                    let t = i as f64 * dt;
                    let v = REST + 0.18 * (1.0 - sin(TAU * (js_min(t, 3.0) / 3.0 + 0.25)));
                    let dv = v - w.volume;
                    let [x, y, ..] = w.motion();
                    let pr = 6.0 + 2.1 * sin(5.0 * t);
                    let pa = 7.1 + 3.3 * sin(8.0 * t);
                    let p = w.advance(dv / dt, dt, pa - pr) + pr + STIFFNESS * (v - REST);
                    w.volume = v;
                    let [rx, ay, ..] = w.motion();
                    let (dr, da) = (rx - x, ay - y);
                    assert!((dr + da - dv).abs() < 1e-15);
                    assert!((p - (kr * rx + nr * dr / dt + pr)).abs() < 1e-9);
                    assert!((p - (ka * ay + na * da / dt + pa)).abs() < 1e-9);
                    air += joules * p * dv;
                    muscles += joules * (pr * dr + pa * da);
                    loss += joules * (nr * dr * dr + na * da * da) / dt;
                    numerical += 0.5 * joules * (kr * dr * dr + ka * da * da);
                    let stored = 0.5 * joules * (kr * rx * rx + ka * ay * ay);
                    worst = worst.max((air - muscles - loss - numerical - stored).abs());
                }
                assert!(loss > 0.0 && numerical > 0.0 && numerical < loss);
            }
        }
        eprintln!("Largest wall-work imbalance: {worst:.3e} J");
        assert!(worst < 1e-10);
    }

    #[test]
    fn equilibrium_and_recoil_have_the_right_units() {
        assert!(recoil(REST).abs() < 1e-12);
        let d = 1e-6;
        let slope = (recoil(REST + d) - recoil(REST - d)) / (2.0 * d);
        assert!((slope * 0.1 * CM_H2O - LUNG_VC).abs() < 1e-5);
        let mut w = ChestWall {
            ribs: 0.65,
            volume: REST,
            shift: 0.05,
            ..ChestWall::default()
        };
        for _ in 0..2000 {
            let x = w.shift;
            w.advance(0.0, 0.001, 0.0);
            assert!(w.shift >= 0.0 && w.shift <= x);
        }
        assert!(w.shift < 1e-11);
        assert_eq!(w.denormals(), 0);
    }

    #[test]
    fn the_check_is_directional_and_does_not_bridge_silence() {
        let mut w = ChestWall::default();
        for pitch in [150.0, 220.0, 329.0, 320.0, 342.0] {
            w.check_leap(Some(pitch), 8.0, 0.001);
            assert_eq!(w.diaphragm, 0.0);
        }
        w.check_leap(None, 8.0, 0.001);
        w.check_leap(Some(130.0), 8.0, 0.001);
        w.check_leap(Some(440.0), 0.0, 0.001);
        w.check_leap(Some(145.0), 8.0, 0.001);
        assert_eq!(w.diaphragm, 0.0);
        w.check_leap(Some(390.0), 8.0, 0.001);
        for _ in 0..500 {
            w.check_leap(Some(390.0), 8.0, 0.001);
        }
        for _ in 0..50 {
            w.check_leap(Some(220.0), 8.0, 0.001);
        }
        assert!(w.diaphragm > 0.8 && w.diaphragm <= 1.92);
        for _ in 0..1000 {
            w.check_leap(Some(220.0), 8.0, 0.001);
        }
        assert!(w.diaphragm < 1e-12);
    }

    #[test]
    fn pressure_meter_reads_the_mechanical_drive_before_blending() {
        let mut s = VoiceSource {
            tissue: 1.0,
            lungs: 1.0,
            natural: 1.0,
            pressure: 8.0,
            lung_support: 1.0,
            ..DEFAULT_SOURCE
        };
        let mut reference = ChestWall::default();
        for _ in 0..50 {
            reference.supply(&s, LUNG_FULL, 1.0, None, 0.0, 0.001);
        }
        let correction = reference.motion()[3];
        assert!(correction.abs() > 1e-5);
        for (natural, lungs) in [(1.0, 1.0), (0.5, 1.0), (0.5, 0.5)] {
            s.natural = natural;
            s.lungs = lungs;
            let mut w = ChestWall::default();
            let mut supply = 0.0;
            for _ in 0..50 {
                supply = w.supply(&s, LUNG_FULL, 1.0, None, 0.0, 0.001);
            }
            assert_eq!(w.motion()[3], correction);
            assert!(((supply - 1.0) * s.pressure - natural * lungs * correction).abs() < 1e-12);
        }
    }

    #[test]
    fn same_volume_different_compliance_and_no_sudden_change_on_edit() {
        let mut s = VoiceSource {
            tissue: 1.0,
            lungs: 1.0,
            natural: 1.0,
            lung_support: 1.0,
            abdomen: 0.14,
            ..DEFAULT_SOURCE
        };
        let mut w = ChestWall::default();
        let step = |w: &mut ChestWall, s: &VoiceSource| w.supply(s, LUNG_FULL, 1.0, None, 0.0, 0.001);
        for _ in 0..3000 {
            step(&mut w, &s);
        }
        assert!((step(&mut w, &s) - 1.0).abs() < 1e-10);
        let before = w.motion()[0];
        s.abdomen = 0.55;
        step(&mut w, &s);
        assert!((w.motion()[0] - before).abs() < 0.0002);
        for _ in 0..3000 {
            step(&mut w, &s);
            let [r, a, ..] = w.motion();
            assert!((r + a - (LUNG_FULL - REST)).abs() < 1e-14);
        }
        assert!((step(&mut w, &s) - 1.0).abs() < 1e-10);
        assert!(before - w.motion()[0] > 0.14);
        s.natural = 0.0;
        assert_eq!(step(&mut w, &s), 1.0);
        assert_eq!(w.motion(), [0.0; 4]);
    }
}
