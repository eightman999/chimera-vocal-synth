//! Pressure-driven ventricular folds for the mechanical source.
//!
//! A symmetric pair, each side with a lower and upper margin. The
//! ventricle between this pair and the true folds has no storage here.
//! The airway solves the flow through both constrictions just once.

use super::glottis::GlottisParams;
use crate::airway::network::{PortLoad, is_denormal, tiny};
use crate::math::{clamp, js_max, js_min, smoothstep, sqrt};
use crate::physics::{CM_H2O, MU, RHO};

// One side in reference coordinates, CGS. Bailly et al. (2014), Table 5,
// give 0.05 g, 9.7 N/m and 0.0075 N s/m for each ventricular mass.
// Geometry, coupling, nonlinear springs and contact are approximations.
const MASS: f64 = 0.05;
const K: f64 = 9700.0;
const DAMPING: f64 = 7.5;
const COUPLING: f64 = 0.4 * K;
const LENGTH: f64 = 1.3;
const DEPTH: f64 = 0.24;
const TAPER: f64 = 0.001;
const LEAK: f64 = 0.012;

#[derive(Clone, Debug, Default)]
pub(super) struct VentricularFolds {
    adduction: f64,
    lower: f64,
    upper: f64,
    v_lower: f64,
    v_upper: f64,
    pub area: f64,
    inertance: f64,
    resistance: f64,
    head: f64,
}

/// The fraction of the pressure drop taken by the upper constriction
/// also partitions the flows displaced at the intermediate pressure.
pub(super) struct Load {
    pub drop: f64,
    share: f64,
    swept: f64,
}

impl Load {
    pub fn couple(self, wall_flow: &mut [f64; 2]) {
        // Transpose p_mid = share * p_sub + (1 - share) * p_supra.
        // A widening ventricular slit draws volume from p_mid.
        let transfer = self.share * (wall_flow[1] - self.swept);
        wall_flow[0] += transfer;
        wall_flow[1] -= transfer;
    }
}

impl VentricularFolds {
    /// Keep the true glottal area for the lower slit and the jet-noise
    /// calculation. Refer the upper slit to the same flow. Assume the
    /// same entrance coefficient and free expansion above the slit.
    #[inline]
    pub fn port_load(&self, glottal_area: f64, entrance: f64) -> PortLoad {
        PortLoad {
            inertance: self.inertance,
            resistance: self.resistance,
            entrance: entrance + (1.0 + entrance) * self.head * glottal_area * glottal_area,
        }
    }

    pub fn active(&self) -> bool {
        self.adduction > 0.0
    }

    pub fn advance(
        &mut self,
        p: &GlottisParams,
        dt: f64,
        dp: f64,
        flow: f64,
        engagement: f64,
        rest_area: f64,
    ) -> Option<Load> {
        if p.growl <= 0.0 && !self.active() {
            return None;
        }
        // Let a deliberate glottal opening release the upper constriction.
        // A posterior leak by itself does not signal a voiceless consonant.
        let inv_area = p.inverse_area_scale;
        let spread = js_max(0.0, p.abduction - p.posterior) * inv_area;
        let target = clamp(p.growl, 0.0, 1.0) * smoothstep(0.18, 0.04, spread);
        self.adduction += (target - self.adduction) * dt / (dt + 0.012);
        if target == 0.0 && self.adduction < 1e-8 {
            *self = Self::default();
            return None;
        }
        // At low effort leave more space for the true folds to keep sounding.
        let rest = 0.027 + 0.010 * smoothstep(0.68, 0.32, p.effort);
        let open = 1.0 - self.adduction;
        let gap = rest + (0.275 - rest) * open * open * open * open;
        let inlet = gap + TAPER + self.lower;
        let outlet = gap + self.upper;
        let aperture =
            |a: f64, b: f64| (2.0 * LENGTH * js_max(0.0, js_min(a, b)) + LEAK) / inv_area;

        // The tube already represents the stationary narrowing. Add only
        // the excess velocity head from moving inside it, never a gain.
        let baseline = inv_area / rest_area;
        let loss = |a: f64| self.adduction * js_max(0.0, 1.0 / (a * a) - baseline * baseline);
        // Estimate the ventricular pressure from the previous half-step's
        // forward flow. Reserve a little pressure for the true folds.
        // Fade the partition itself near zero: inertia can keep a jet
        // flowing while dp changes sign. A step in the partition would
        // abruptly swap the nodes receiving the displaced volume.
        let share = if flow > 0.0 && dp > 0.0 {
            let head = 0.5 * RHO * flow * flow * loss(aperture(inlet, outlet));
            smoothstep(0.0, 0.1 * CM_H2O, dp) * js_min(0.96, js_min(head, 35.0 * CM_H2O) / dp)
        } else {
            0.0
        };
        let pressure = share * dp;

        // The jet detaches at the narrowest section. Like the true pair,
        // only a converging slit loads the lower margin in this model.
        let exposed = if inlet > outlet && inlet > 0.0 {
            let ratio = js_max(0.0, outlet) / inlet;
            (1.0 - ratio * ratio) * js_min(1.0, 1000.0 * inlet)
        } else {
            0.0
        };
        let force = engagement * pressure * (LENGTH * DEPTH) * exposed;
        // Similar bodies scale force with area and mass with volume.
        // Velocities are unchanged in reference coordinates.
        let scale = 1.0 / sqrt(inv_area);
        let h = dt / scale;
        let spring = COUPLING * (self.lower - self.upper);
        let velocity = |x: f64, v: f64, slit: f64, load: f64| {
            let contact = js_min(0.0, slit);
            let stretch = x * (1.0 + 100.0 * x * x);
            let collision = 3.0 * contact * (1.0 + 500.0 * contact * contact);
            let damping = DAMPING + 600.0 * x * x + if slit < 0.0 { 6.0 } else { 0.0 };
            (MASS * v + h * (load - K * (stretch + collision))) / (MASS + h * damping)
        };
        self.v_lower = velocity(self.lower, self.v_lower, inlet, force - spring);
        self.v_upper = velocity(self.upper, self.v_upper, outlet, spring);
        self.lower += h * self.v_lower;
        self.upper += h * self.v_upper;
        self.area = aperture(gap + TAPER + self.lower, gap + self.upper);
        // A moving slit adds its own air mass and plane-Poiseuille
        // friction. Subtract the open section as for the velocity head.
        // Use physical lengths throughout, including both width factors.
        let inverse = 1.0 / self.area;
        self.head = loss(self.area);
        self.inertance = RHO * DEPTH * scale * self.adduction * js_max(0.0, inverse - baseline);
        self.resistance = 12.0
            * MU
            * DEPTH
            * LENGTH
            * LENGTH
            * scale
            * scale
            * scale
            * self.adduction
            * js_max(
                0.0,
                inverse * inverse * inverse - baseline * baseline * baseline,
            );
        let swept = 2.0 * LENGTH * DEPTH * self.v_lower * exposed * engagement / inv_area;
        Some(Load {
            drop: pressure,
            share,
            swept,
        })
    }

    pub fn flush_tiny(&mut self) {
        tiny(&mut self.adduction);
        tiny(&mut self.lower);
        tiny(&mut self.upper);
        tiny(&mut self.v_lower);
        tiny(&mut self.v_upper);
    }

    pub fn denormals(&self) -> usize {
        [
            self.adduction,
            self.lower,
            self.upper,
            self.v_lower,
            self.v_upper,
        ]
        .iter()
        .filter(|x| is_denormal(**x))
        .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::glottis::DEFAULT_GLOTTIS;

    const DRIVE: GlottisParams = GlottisParams {
        growl: 1.0,
        effort: 0.75,
        ..DEFAULT_GLOTTIS
    };
    const DT: f64 = 1.0 / 96000.0;

    fn adducted() -> VentricularFolds {
        VentricularFolds {
            adduction: 1.0,
            ..Default::default()
        }
    }

    #[test]
    fn a_steady_jet_drives_the_pair_and_removing_it_lets_both_margins_decay() {
        let mut folds = adducted();
        let dp = 9.0 * CM_H2O;
        for (pressure, flow) in [(dp, 0.0), (-dp, 250.0), (dp, -250.0)] {
            for _ in 0..240 {
                let load = folds
                    .advance(&DRIVE, DT, pressure, flow, 1.0, 0.95)
                    .unwrap();
                assert_eq!(load.drop, 0.0);
                assert_eq!([folds.lower, folds.upper], [0.0; 2]);
            }
        }

        // No pulse clock or starting kick. Count openings of the lower
        // margin during the last half second under constant boundary data.
        let mut openings = 0;
        let mut swing: f64 = 0.0;
        for n in 0..96000 {
            let before = folds.lower;
            let load = folds.advance(&DRIVE, DT, dp, 300.0, 1.0, 0.95).unwrap();
            assert!((0.0..=0.96 * dp).contains(&load.drop));
            if n >= 48000 {
                openings += usize::from(before < 0.0 && folds.lower >= 0.0);
                swing = swing.max(folds.v_upper.abs());
            }
        }
        assert!(
            (20..80).contains(&openings) && swing > 1.0,
            "{openings}, {swing}"
        );
        for _ in 0..48000 {
            let load = folds.advance(&DRIVE, DT, dp, 0.0, 1.0, 0.95).unwrap();
            assert_eq!(load.drop, 0.0);
        }
        assert!(
            [folds.lower, folds.upper, folds.v_lower, folds.v_upper]
                .iter()
                .all(|v| v.abs() < 1e-9)
        );
    }

    #[test]
    fn pressure_work_is_paid_once_and_volume_is_conserved() {
        let dp = 8.0 * CM_H2O;
        let supra = -300.0;
        for scale in [0.64, 1.0, 1.15] {
            let p = GlottisParams {
                inverse_area_scale: 1.0 / (scale * scale),
                ..DRIVE
            };
            for v in [-4.0, 5.0] {
                let mut folds = VentricularFolds {
                    lower: 0.003,
                    upper: -0.002,
                    v_lower: v,
                    ..adducted()
                };
                let x = folds.lower;
                let recoil = COUPLING * (x - folds.upper) + K * x * (1.0 + 100.0 * x * x);
                let drag = DAMPING + 600.0 * x * x;
                let load = folds
                    .advance(&p, DT, dp, 165.0 * scale * scale, 0.8, 0.95)
                    .unwrap();
                // Recover the air force from the change of momentum.
                let speed = folds.v_lower;
                let force = MASS * (speed - v) * scale / DT + recoil + drag * speed;
                let power = 2.0 * scale * scale * force * speed;
                assert!(power.abs() > 1.0);
                let mut flow = [-2.0, 1.5];
                let sub = supra + dp;
                let before = sub * flow[0] + (supra + load.drop) * flow[1];
                load.couple(&mut flow);
                let after = sub * flow[0] + supra * flow[1];
                assert!((flow[0] + flow[1] + 0.5).abs() < 1e-12);
                assert!(
                    (after + power - before).abs() < 1e-8,
                    "{after} + {power} != {before}"
                );
            }
        }
    }

    #[test]
    fn only_excess_narrowing_loads_the_port() {
        // Already a tighter stationary constriction than the moving one.
        let mut folds = adducted();
        let load = folds.advance(&DRIVE, DT, 9000.0, 300.0, 1.0, 0.07).unwrap();
        let base = folds.port_load(0.15, 0.37);
        assert_eq!(
            [load.drop, base.inertance, base.resistance, base.entrance],
            [0.0, 0.0, 0.0, 0.37]
        );

        // Geometrically similar folds at half size, quarter volume flow.
        let mut small = folds.clone();
        let p = GlottisParams {
            inverse_area_scale: 4.0,
            ..DRIVE
        };
        let a = folds.advance(&DRIVE, DT, 9000.0, 120.0, 1.0, 0.95).unwrap();
        let b = small
            .advance(&p, 0.5 * DT, 9000.0, 30.0, 1.0, 0.95)
            .unwrap();
        assert_eq!(a.drop, b.drop);
        assert_eq!(a.swept, b.swept * 4.0);
        let big = folds.port_load(0.10, 0.37);
        let little = small.port_load(0.025, 0.37);
        assert!(big.inertance > 0.0 && big.resistance > 0.0 && big.entrance > 0.37);
        assert_eq!(little.inertance, 2.0 * big.inertance);
        assert_eq!(little.resistance, 8.0 * big.resistance);
        assert_eq!(little.entrance, big.entrance);
    }

    #[test]
    fn deliberate_spreading_releases_the_pair_but_a_posterior_gap_does_not() {
        let mut folds = adducted();
        let mut p = GlottisParams {
            posterior: 0.20,
            abduction: 0.20,
            ..DRIVE
        };
        let step = |f: &mut VentricularFolds, p: &GlottisParams| {
            f.advance(p, DT, 8000.0, 100.0, 1.0, 0.95)
        };
        step(&mut folds, &p).unwrap();
        assert_eq!(folds.adduction, 1.0);
        p.posterior = 0.0;
        for _ in 0..24000 {
            let _ = step(&mut folds, &p);
        }
        assert!(!folds.active());
        assert_eq!(folds.port_load(0.1, 0.37).entrance, 0.37);
        assert_eq!([folds.lower, folds.upper, folds.area], [0.0; 3]);
    }

    #[test]
    fn residual_flow_cannot_switch_wall_motion_between_nodes_at_zero_pressure() {
        // The jet's inertia carries it through the zero of the pressure
        // gradient. A hard switch here remaps the entire displaced flow.
        for dp in [-1e-6, 0.0, 1e-6] {
            let mut flow = [0.0, 1.0];
            let load = adducted()
                .advance(&DRIVE, DT, dp, 100.0, 1.0, 0.95)
                .unwrap();
            load.couple(&mut flow);
            assert!(
                flow[0].abs() < 1e-8 && (flow[1] - 1.0).abs() < 1e-8,
                "{dp}: {flow:?}"
            );
        }
    }
}
