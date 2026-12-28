//! Follow the path from a changed support to the wall load and radiated sound.
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera::voice::{human_voice::{LUNG_RECOIL_REST, SourcePatch}, stage::Stage};

fn instrument(fs: f64, stage: Stage, tissue: f64) -> Engine {
    let mut e = Engine::new(fs);
    e.set_source(&SourcePatch { pressure: Some(8.), f0: Some(168.),
        tissue: Some(tissue), natural: Some(1.), lungs: Some(1.), lung_support: Some(0.7),
        ..SourcePatch::NONE });
    e.set_stage(stage);
    e.set_gate(1.);
    e
}

fn held(stage: Stage) -> (Engine, Vec<f32>) {
    let mut e = instrument(48000., stage, 1.);
    let mut x = vec![0.; 21120];
    e.render(&mut x);
    (e, x)
}

#[test]
fn posture_does_not_supply_a_second_pitch_clock() {
    let pose = Stage { neck: 21., brace: 1., lean: 14., knees: 35., recline: 50., ..Stage::default() };
    for (tissue, motion) in [(0., 1.), (1., 0.)] {
        let mut a = instrument(44100., Stage { motion, ..pose }, tissue);
        let mut b = instrument(44100., Stage { motion, ..Stage::default() }, tissue);
        let mut x = vec![0.; 12361];
        let mut y = x.clone();
        a.render(&mut x);
        b.render(&mut y);
        assert!(x == y);
        assert_eq!(a.voice().stage_motion(), [0.; 8]);
    }
}

#[test]
fn every_posture_control_reaches_the_mechanical_singer() {
    let rest = Stage::default();
    let (a, x) = held(rest);
    let normal = a.voice().stage_motion();
    let reach = Stage { arms: 90., lean: 6., ..rest };
    for (name, stage) in [
        ("lean", Stage { lean: 12., ..rest }),
        ("neck", Stage { neck: 20., ..rest }),
        ("pelvis", Stage { pelvis: -12., ..rest }),
        ("knees", Stage { knees: 35., ..rest }),
        ("arms", reach),
        ("brace", Stage { brace: 1., ..rest }),
        ("recline", Stage { recline: 90., ..rest }),
        ("mass", Stage { mass: 1.4, ..rest }),
        ("atlas", Stage { atlas: 1., ..rest }),
    ] {
        let (changed, other) = held(stage);
        let motion = changed.voice().stage_motion();
        eprintln!("{name}: pressure difference {:.5} cm H₂O, larynx difference {:.3} mm, foot {:.1} N",
            motion[6]-normal[6], 10.*(motion[5]-normal[5]), motion[7]);
        assert!(other != x && motion != normal, "{name}");
        assert!(other.iter().all(|v| v.is_finite() && v.abs() <= 1.));
        assert_eq!(changed.voice().source.f0, a.voice().source.f0);
        if name == "neck" { assert!(motion[5] > normal[5] + 0.05); }
        if name == "recline" {
            assert!(motion[2]+motion[3] > normal[2]+normal[3] + 0.005);
            assert!(motion[7] < 1.0e-8);
        }
        if name == "brace" { assert!(motion[6] > normal[6]); }
    }
    let (grounded, g) = held(reach);
    let (raised, r) = held(Stage { toes: 0., ..reach });
    let toe = grounded.voice().stage_motion();
    let no_toe = raised.voice().stage_motion();
    eprintln!("removed hallux: {:.4} N, pressure difference {:.6} cm H₂O", toe[7], no_toe[6]-toe[6]);
    assert!(toe[7] > 0. && no_toe[7] == 0.);
    assert!((toe[6]-no_toe[6]).abs() > 1.0e-6 && g != r);
}

#[test]
fn a_lung_volume_has_exactly_two_contributions_across_live_edits() {
    for fs in [8000., 16000., 44100., 48000., 96000., 192000.] {
        let mut e = instrument(fs, Stage::default(), 1.);
        e.set_body(BodyMix::new(0.25, 0.6));
        let mut buffer = [0.; 137];
        let mut moving = 0.;
        for j in 0..(0.55 * fs / 137.) as usize {
            let t = j as f64 * 137. / fs;
            if j % 9 == 0 {
                let f = if j % 2 == 0 { 0. } else { 1. };
                e.set_stage(Stage { motion: 0.1 + f*0.9, mass: 0.6+f, atlas: 1.-f,
                    knees: 45.*f, recline: 90.*f, arms: 150.*f, lean: 50.*f-20.,
                    neck: 60.*f-30., brace: f, toes: f, ..Stage::default() });
                e.set_source(&SourcePatch { abdomen: Some(0.14 + 0.41*f), ..SourcePatch::NONE });
            }
            if t > 0.38 { e.set_gate(0.); }
            e.render(&mut buffer);
            let v = e.voice();
            let [r, a, ..] = v.breath_motion();
            assert!((r+a+LUNG_RECOIL_REST-v.lung_volume()).abs() < 1.0e-14);
            assert!(v.stage_motion().iter().all(|x| x.is_finite()));
            assert_eq!(v.body_loads().count(), 42);
            for load in v.body_loads() {
                assert!(!load.name.is_empty() && load.mass_kg >= 0.);
                assert!(load.displacement_m.abs() < 0.1 && load.velocity_m_s.abs() < 5., "{load:?}");
            }
            for x in buffer {
                assert!(x.is_finite() && x.abs() <= 1.);
                moving += x*x;
            }
        }
        assert!(moving > 1.0e-5, "{fs}");
        e.set_source(&SourcePatch { lungs: Some(0.), ..SourcePatch::NONE });
        e.render(&mut buffer);
        assert_eq!(e.voice().stage_motion(), [0.; 8]);
        assert!(e.voice().body_loads().all(|p| p.velocity_m_s == 0.));
    }
}
