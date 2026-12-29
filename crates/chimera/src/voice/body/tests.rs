use super::*;
use crate::math::{TAU, sin};

#[test]
fn bilateral_links_close_the_mass_and_supported_force_budgets() {
    for col in 0..2 {
        let mass = LINKS.iter().map(|link| link[col][0]).sum::<f64>();
        assert!((mass - MASS).abs() < 1.0e-8);
        assert!(LINKS.iter().all(|link| link[col][3] > 0.));
        assert!(LOADS.iter().all(|p| p.kg[col] >= 0.));
        assert!(LOADS.iter().map(|p| p.kg[col]).sum::<f64>() < mass);
    }
    let mut cases = 0;
    for size in [0.55, 0.82, 1., 1.35] {
        for lean in [-20., 0., 9., 30.] {
            for knees in [0., 20., 45.] {
                for recline in [0., 20., 60., 90.] {
                    for toes in [0., 0.5, 1.] {
                        for atlas in [0., 0.5, 1.] {
                            let s = Stage { lean, knees, arms: 140. * atlas, pelvis: 15. - 30.*atlas,
                                mass: 0.6 + atlas, atlas, recline, toes, ..Stage::default() };
                            let b = Support::pose(s, size);
                            let [heel, ball, toe] = b.forces;
                            let vertical = heel + ball + toe;
                            assert!(heel >= 0. && ball >= 0. && toe >= 0.);
                            assert!((sqrt(vertical*vertical + b.back*b.back) - b.weight).abs() < 1.0e-8);
                            let moment = heel * (HEEL-ANKLE[0]) + ball * (BALL-ANKLE[0]) + toe * (TOE-ANKLE[0]);
                            assert!((moment * size - b.cop * vertical).abs() < 1.0e-8);
                            assert!((0.0..=1.).contains(&b.demand));
                            if toes == 0. { assert_eq!(toe, 0.); }
                            if recline == 90. {
                                assert_eq!(b.back, b.weight);
                                assert_eq!(b.forces, [0.; 3]);
                                assert_eq!(b.demand, 0.);
                                assert_eq!(b.assist, 0.);
                            }
                            cases += 1;
                        }
                    }
                }
            }
        }
    }
    eprintln!("Verified {cases} supported poses");
}

#[test]
fn forward_reach_recruits_the_foot_before_an_external_support() {
    let rest = Support::pose(Stage::default(), 1.);
    let reach = Stage { arms: 80., lean: 5., ..Stage::default() };
    let lifted = Support::pose(Stage { toes: 0., ..reach }, 1.);
    let grounded = Support::pose(reach, 1.);
    // Thirty degrees alone is still within the forefoot. Move the
    // pelvis, head and arms forward together with no toe contact.
    let free = Support::pose(Stage { lean: 30., ..reach }, 1.);
    let extreme = Support::pose(Stage { lean: 30., pelvis: 15., toes: 0., arms: 120., neck: -30., ..reach }, 1.);
    assert!(grounded.cop > rest.cop && grounded.forces[2] > rest.forces[2]);
    assert_eq!(lifted.forces[2], 0.);
    assert!((grounded.demand - lifted.demand).abs() > 1.0e-6);
    eprintln!("30° with toe {:.3} m, whole reach {:.3} m, support {:.2} Nm", free.cop, extreme.cop, extreme.assist);
    assert!(free.assist.abs() < 1.0e-8 && free.forces[0] > 0.);
    assert!(grounded.assist.abs() < 1.0e-8 && extreme.assist > 0.);
}

fn sample(dt: f64, flow: f64, volume: f64, shift: f64, delta: f64) -> Step {
    let r = 0.65;
    let (kr, ka) = (20. / r, 20. / (1.-r));
    let (nr, na) = (0.105*kr, 0.043*ka);
    Step { dt, flow, fraction: r, rib: r*volume+shift, abdomen: (1.-r)*volume-shift,
        drive: delta - (kr+ka)*shift + (na*(1.-r)-nr*r)*flow,
        impedance: nr+na+dt*(kr+ka), stiffness: kr+ka, rib_spring: kr, rib_damping: nr }
}

#[test]
fn condensed_step_balances_every_mass_and_all_three_generalized_forces() {
    // Independently substitute the displacements into the original
    // mass-spring equations, including the reaction on both chest walls.
    let (mut worst, mut count) = (0.0f64, 0);
    for fs in [8000., 16000., 44100., 48000., 192000.] {
        let dt = 64. / fs;
        let mut b = Body::new(1., dt);
        let mut volume = 0.5;
        let mut shift = 0.;
        for j in 0..600 {
            let time = dt * j as f64;
            let flow = -0.09 + 0.23 * sin(TAU * 1.3 * time);
            let w = sample(dt, flow, volume, shift, 3. + 2. * sin(TAU * time));
            let (u, h, particles) = (b.tilt, b.height, b.particles);
            let (drive, impedance) = (w.drive, w.impedance);
            let (rate, pr) = b.step(w);
            let previous = volume;
            volume += dt * flow;
            shift += dt * rate;
            if j == 0 { continue; }
            let [_, rib, front, rear, ..] = b.motion;
            let mean = 0.5 * (front + rear);
            assert!((rib*RIB_AREA - mean*DOME_AREA - volume*VC).abs() < 1.0e-14);
            let mut f = [0.; 4];
            for (i, p) in b.particles.iter().enumerate() {
                let spring = b.springs[i];
                let a = [spring.rib, spring.dome, spring.tilt, spring.throat];
                let base = a[0]*rib + a[1]*mean + a[2]*b.tilt + a[3]*b.height;
                let vbase = a[0]*VC/RIB_AREA*(0.65*flow+rate)
                    + a[1]*VC/DOME_AREA*(-0.35*flow+rate)
                    + (a[2]*(b.tilt-u) + a[3]*(b.height-h)) / dt;
                let omega = sqrt(spring.kdt/dt);
                let reaction = spring.kg * (particles[i].velocity - p.velocity) / dt;
                let spring_force = spring.kg * (omega*omega*(p.z-base) + 1.6*omega*(p.velocity-vbase));
                worst = worst.max((reaction-spring_force).abs());
                for n in 0..4 { f[n] += reaction * a[n]; }
                count += 1;
            }
            let fill = (previous / (LUNG_FULL - REST)).clamp(0., 1.);
            let rest = 0.006 * 4. * fill * (1. - fill);
            let ku = 0.48 * 1.0e6 * DOME_AREA * DOME_AREA;
            let fu = ku * (rest - b.tilt - 0.042*(b.tilt-u)/dt);
            let fh = 240. * (0.04*(mean-b.reference.unwrap()) - b.height - 0.056*((b.height-h)/dt-0.04*VC/DOME_AREA*(-0.35*flow+rate)));
            worst = worst.max((fu+f[2]).abs()).max((fh+f[3]).abs());
            let pa = (f[1] - 0.04 * fh) / (DOME_AREA * PASCAL) + b.effort;
            worst = worst.max((pr + f[0] / (RIB_AREA * PASCAL)).abs());
            worst = worst.max((rate*impedance - drive - (pa-pr)).abs());
        }
    }
    eprintln!("{count} load equations, maximum residual {worst:.3e} (N or cm of water)");
    assert!(worst < 1.0e-8);
}

#[test]
fn moving_the_piston_faster_pulls_the_loads_then_they_settle() {
    for hz in [125., 250., 750., 3000.] {
        let dt = 1. / hz;
        let mut body = Body::new(0.85, dt);
        let mut x = 0.;
        let mut v = 0.5;
        let mut started = 0.;
        for j in 0..(4. * hz) as usize {
            let flow = if (j as f64) < hz { -0.35 } else { 0. };
            let (rate, _) = body.step(sample(dt, flow, v, x, 0.));
            v += flow * dt;
            x += rate * dt;
            if j == 0 { started = body.readings()[4]; }
            assert!(body.readings().iter().all(|x| x.is_finite()));
            if j == (0.55*hz) as usize {
                let [_, _, front, back, viscera, ..] = body.readings();
                assert!(back > front && viscera > started);
            }
        }
        assert!(body.loads().all(|p| p.velocity_m_s.abs() < 1.0e-7));
        assert_eq!(body.denormals(), 0);
        body.reset();
        assert_eq!(body.readings(), [0.; 8]);
        assert!(body.loads().all(|p| p.velocity_m_s == 0. && p.displacement_m == 0.));
    }
}

#[test]
fn the_reclining_dome_displaces_the_ribs_without_creating_air() {
    let dt = 0.001;
    for s in [0.55, 1., 1.35] {
        let mut body = Body::new(s, dt);
        let mut shift = 0.;
        let mut v = 0.38;
        for j in 0..2800 {
            if j == 0 { body.configure(Stage { recline: 90., ..Stage::default() }); }
            if j == 800 { body.configure(Stage::default()); }
            let flow = if j < 900 { -0.18 } else { 0. };
            let (rate, _) = body.step(sample(dt, flow, v, shift, 0.));
            shift += dt * rate;
            v += dt * flow;
            let [_, rib, front, rear, ..] = body.readings();
            let air = (rib*RIB_AREA - 0.5*(front+rear)*DOME_AREA) * s*s;
            assert!((air-v*VC*s*s*s).abs() < 1e-14, "volume error {} mL", (air-v*VC*s*s*s)*1e6);
        }
    }
}

fn part_rows(scale: f64) -> impl Iterator<Item = [f64; 11]> {
    include_str!("../../../../../tools/anatomy/parts.tsv").lines().skip(1).map(move |line| {
        let mut values = line.split('\t').skip(4);
        core::array::from_fn(|i| if i == 2 { scale } else { values.next().unwrap().parse().unwrap() })
    })
}

#[test]
fn reweighting_all_parts_closes_the_same_mass_moment_and_inertia_budgets() {
    assert_eq!(part_rows(1.).count(), 2134);
    for factor in [0.5, 1., 1.5] {
        let p = Distribution::from_rows(part_rows(factor)).unwrap();
        let stock = Distribution::REFERENCE;
        if factor == 1. {
            assert_eq!(p, stock);
        }
        for col in 0..2 {
            assert!((p.total[col] - MASS * factor).abs() < 1e-8);
            for (observed, expected) in p.links.iter().zip(&LINKS) {
                for k in 0..4 {
                    let value = expected[col][k] * if k == 0 { factor } else { 1. };
                    assert!((observed[col][k] - value).abs() < 1e-8);
                }
            }
            for (observed, expected) in p.loads.iter().zip(&LOADS) {
                assert!((observed[col] - expected.kg[col] * factor).abs() < 1e-8);
            }
        }
        // A global mass change and rescaling all the parts represent the
        // same reference inertia, down to rounded entries in atlas.rs.
        let mut edited = Body::new(0.94, 0.001);
        edited.set_masses(part_rows(factor)).unwrap();
        for atlas in [0., 0.3, 1.] {
            let s = Stage { atlas, lean: 9., arms: 90., recline: 25., ..Stage::default() };
            edited.configure(s);
            let other = Support::pose(Stage { mass: factor, ..s }, 0.94);
            assert!((edited.pose.weight - other.weight).abs() < 1e-7);
            assert!((edited.pose.cop - other.cop).abs() < 1e-8);
            assert!((edited.pose.tau - other.tau).abs() < 1e-8);
            for (i, load) in LOADS.iter().enumerate() {
                let reference = Spring::new(load, load.kg, 0.94, 0.001, Stage { mass: factor, ..s });
                let same = edited.springs[i];
                assert!((same.kg - reference.kg).abs() < 1e-8);
                assert!((same.drag - reference.drag).abs() < 1e-7);
            }
        }
    }
}

#[test]
fn eccentric_load_changes_inertia_and_bad_rows_do_not_partially_replace_the_body() {
    let mut b = Body::new(1., 0.001);
    let row = part_rows(1.3).next().unwrap();
    let [m, x, z, j] = LINKS[row[0] as usize][0];
    let dm = 0.3 * row[3];
    // Second moment about a separate origin, computed without translating
    // the intermediate result to the new centre of mass.
    let moment = m * (j + x*x + z*z) + dm * (row[6] + row[4]*row[4] + row[5]*row[5]);
    b.set_masses([row].into_iter()).unwrap();
    let applied = b.distribution;
    let [m2, x2, z2, j2] = applied.links[row[0] as usize][0];
    assert!((m2 * (j2 + x2*x2 + z2*z2) - moment).abs() < 1e-12);
    assert_ne!(j2, j);
    assert_eq!(applied.loads, Distribution::REFERENCE.loads);
    for (i, invalid) in [(0, 1.5), (0, -1.), (1, 42.), (1, f64::NAN), (2, 2.), (3, -0.5), (4, 8.), (6, -0.1), (10, f64::NAN)] {
        let mut bad = row;
        bad[i] = invalid;
        assert!(b.set_masses([row, bad].into_iter()).is_err());
        assert_eq!(b.distribution, applied);
    }
    b.set_masses(core::iter::empty()).unwrap();
    assert_eq!(b.distribution, Distribution::REFERENCE);
}
