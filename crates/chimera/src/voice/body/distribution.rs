//! Optional mass edits. Fold the selected part rows into a fixed-size
//! distribution on the control thread. Only coefficients reach the solver.
use super::{LINKS, LOADS, MASS, N};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Distribution {
    pub links: [[[f64; 4]; 2]; LINKS.len()],
    pub total: [f64; 2],
    pub loads: [[f64; 2]; N],
}

impl Distribution {
    pub const REFERENCE: Self = Self {
        links: LINKS,
        total: [MASS; 2],
        loads: {
            let mut kg = [[0.; 2]; N];
            let mut i = 0;
            while i < N {
                kg[i] = LOADS[i].kg;
                i += 1;
            }
            kg
        },
    };

    /// A complete replacement. The rows come from the part table, in ID
    /// order. No partial update escapes if any row fails validation.
    pub fn from_rows(changes: impl Iterator<Item = [f64; 11]>) -> Result<Self, &'static str> {
        let mut profile = Self::REFERENCE;
        for row in changes {
            let [link, load, factor, m0, x0, z0, j0, m1, x1, z1, j1] = row;
            let i = link as usize;
            let j = load as usize;
            if i >= LINKS.len() || link != i as f64
                || (load != -1. && (j >= N || load != j as f64))
                || !(0.5..=1.5).contains(&factor) || !(m0 > 0. || m1 > 0.) {
                return Err("invalid body mass index or scale");
            }
            for (c, [m, x, z, gyration]) in [[m0, x0, z0, j0], [m1, x1, z1, j1]].into_iter().enumerate() {
                // Bounds on a reference part in SI units, before body scaling.
                if !(0.0..=2.).contains(&m) || !(-0.1..=0.3).contains(&x)
                    || !(-0.1..=1.7).contains(&z) || !(0.0..=0.06).contains(&gyration)
                    || (m == 0. && (x != 0. || z != 0. || gyration != 0.)) {
                    return Err("invalid reference part");
                }
                let delta = (factor - 1.) * m;
                if delta == 0. {
                    continue;
                }
                // Parallel-axis theorem, with signed added mass. A mobile
                // part contributes once to support and again only to its
                // motion *relative* to that support.
                let [old, px, pz, variance] = profile.links[i][c];
                let mass = old + delta;
                if !in_range(mass, LINKS[i][c][0]) {
                    return Err("body segment mass out of range");
                }
                let dx = x - px;
                let dz = z - pz;
                let t = delta / mass;
                let inertia = old * variance + delta * gyration + old * t * (dx * dx + dz * dz);
                if inertia <= 0. {
                    return Err("invalid body segment inertia");
                }
                profile.links[i][c] = [mass, px + t * dx, pz + t * dz, inertia / mass];
                profile.total[c] += delta;
                if load != -1. {
                    profile.loads[j][c] += delta;
                    if !in_range(profile.loads[j][c], LOADS[j].kg[c]) {
                        return Err("moving mass out of range");
                    }
                }
            }
        }
        Ok(profile)
    }
}

// atlas.rs rounds whole segments to 10 decimal places in kilograms.
fn in_range(mass: f64, base: f64) -> bool {
    base > 0. && mass > 0. && (0.5 * base - 1e-9..=1.5 * base + 1e-9).contains(&mass)
}
