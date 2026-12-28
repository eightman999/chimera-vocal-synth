//! Real-time factor of the voices (single core): `cargo run --release -p chimera --example bench`.
//! Keep the same score and compare `-- --natural`, `-- --tissue` or `-- --asymmetric`.
//! `--breath` also enables supported lungs. Add `--unloaded` to isolate the
//! body solve's cost, or `--mic` to time the two capsules and their filters.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::Gesture;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};
use chimera::voice::stage::Stage;
use std::time::Instant;

fn main() {
    let asymmetric = std::env::args().any(|a| a == "--asymmetric");
    let mic = std::env::args().any(|a| a == "--mic");
    let unloaded = std::env::args().any(|a| a == "--unloaded");
    let breath = unloaded || std::env::args().any(|a| a == "--breath");
    let tissue = breath || asymmetric || std::env::args().any(|a| a == "--tissue");
    let natural = tissue || std::env::args().any(|a| a == "--natural");
    let root = concat!(env!("CARGO_MANIFEST_DIR"));
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{root}/tests/golden/voice.json")).unwrap()).unwrap();
    let s = v.as_array().unwrap().iter().find(|s| s["name"] == "speech-male").unwrap();
    let gs: Vec<Gesture> = serde_json::from_value(s["ops"][0]["gestures"].clone()).unwrap();
    for os in [2usize, 1] {
        let fs = 48000.0;
        let mut voice = HumanVoice::new(fs, BODY_MALE, os);
        let mut source = SourcePatch::f0(110.0);
        if natural {
            source.natural = Some(1.0);
            source.tissue = Some(if tissue { 1.0 } else { 0.0 });
            source.fold_asymmetry = Some(if asymmetric { 0.08 } else { 0.0 });
        }
        if breath {
            source.lungs = Some(1.0);
            source.lung_support = Some(0.85);
        }
        voice.set_source(&source);
        if mic || unloaded {
            voice.set_stage(Stage { mic, mic_x: 0.18, motion: if unloaded { 0.0 } else { 1.0 }, ..Stage::default() });
        }
        let mut g2 = gs.clone();
        for g in g2.iter_mut() {
            g.t0 += 0.03;
            g.t1 += 0.03;
        }
        voice.schedule(&g2);
        voice.set_gate(1.0);
        let secs = 4.0;
        let n = (fs * secs) as usize;
        let mut out = vec![0.0f32; 128];
        let mut right = [0.0; 128];
        let t0 = Instant::now();
        for _ in 0..n / 128 {
            if mic {
                voice.render_stereo(&mut out, &mut right);
            } else {
                voice.render(&mut out);
            }
        }
        let dt = t0.elapsed().as_secs_f64();
        if mic { print!("stereo "); }
        if breath {
            print!("{} ", if unloaded { "unloaded" } else { "supported" });
            assert_eq!(voice.stage_motion() != [0.; 8], !unloaded);
        }
        if natural {
            let state = voice.glottis.tissue_state();
            assert_eq!(state.steps as usize, if tissue { os * n } else { 0 });
            assert_eq!(state.cycles > 0, tissue);
            assert_eq!(state.asymmetry > 0.0, asymmetric);
            print!("{} ", if asymmetric { "asymmetric" } else if tissue { "tissue" } else { "natural" });
        }
        println!("human male os={os}: {:.1}% of one core in real time ({:.2} ms per 128-sample block)", 100.0 * dt / secs, 1000.0 * dt / (n / 128) as f64);
    }
}
