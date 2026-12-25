//! Contract checks for `VoiceSource::natural`: sample-rate stability (16-96 kHz), block-size
//! independence, and zero denormals after release.
use chimera::anatomy::human::BodyName;
use chimera::engine::Engine;
use chimera::voice::human_voice::SourcePatch;

fn held_rms(fs: f64, body: BodyName) -> f64 {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
    e.set_gate(1.0);
    let mut out = vec![0.0f32; 2 * fs as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    let tail = &out[fs as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{body:?} at {fs} Hz, natural 1: NaN");
    (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt()
}

#[test]
fn natural_voice_holds_at_any_device_rate() {
    for (body, lo, hi) in [(BodyName::Male, 0.5, 2.0), (BodyName::Female, 0.5, 2.0), (BodyName::Child, 0.67, 1.5)] {
        let reference = held_rms(48000.0, body);
        for fs in [16000.0, 22050.0, 24000.0, 32000.0, 44100.0, 96000.0] {
            let rms = held_rms(fs, body);
            assert!(rms > lo * reference && rms < hi * reference, "{body:?} at {fs} Hz, natural 1: RMS {rms:.4}, 48 kHz {reference:.4}");
        }
    }
}

#[test]
fn natural_voice_is_independent_of_block_size() {
    let render = |block: usize| {
        let mut e = Engine::new(48000.0);
        e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
        e.set_gate(1.0);
        let mut out = vec![0.0f32; 24000];
        for c in out.chunks_mut(block) {
            e.render(c);
        }
        out
    };
    assert_eq!(render(128), render(37));
}

#[test]
fn natural_voice_leaves_no_denormals_after_release() {
    let mut e = Engine::new(48000.0);
    e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
    e.set_gate(1.0);
    let mut buf = [0.0f32; 128];
    for _ in 0..(48000 / 128) {
        e.render(&mut buf);
    }
    e.set_gate(0.0);
    for second in 1..=15 {
        for _ in 0..(48000 / 128) {
            e.render(&mut buf);
        }
        assert_eq!(e.denormal_states(), 0, "natural 1: denormal states {second} s after release");
    }
}

/// A held sung vowel's 3.4-4 kHz band against its whole level (dB), over three pitches.
fn ring_band(vowel: &str, breathiness: f64, pressure: f64) -> f64 {
    use chimera::anatomy::human::{ArticKey, BodyMix, rest_tip};
    let mut sum = 0.0;
    for f0 in [262.0, 311.0, 392.0] {
        let mut a = chimera::phonetics::planner::sung_vowel_artic(vowel, BodyMix::FEMALE, 0.65).unwrap();
        chimera::phonetics::sing::style_posture("solo", 0.9, 0.0).unwrap().apply(&mut a, BodyMix::FEMALE);
        let tip = { let x = a.apply_to(&chimera::anatomy::human::NEUTRAL); rest_tip(x.jaw, x.tb_x, x.tb_y) };
        a.set(ArticKey::TtX, tip.x);
        a.set(ArticKey::TtY, tip.y);
        let mut e = Engine::new(48000.0);
        e.set_body(BodyName::Female);
        e.set_source(&SourcePatch { f0: Some(f0), natural: Some(1.0), breathiness: Some(breathiness), pressure: Some(pressure), ..Default::default() });
        e.set_artic(&a, None);
        e.set_gate(1.0);
        let mut out = vec![0.0f32; 72000];
        e.render(&mut out);
        // energy at each harmonic of the steady second half, by a windowed DFT
        let x = &out[48000 - 8192..];
        let (mut band, mut all) = (0.0, 0.0);
        for k in 1..=(7000.0 / f0) as usize {
            let mut best: f64 = 0.0;
            for d in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                let w = core::f64::consts::TAU * (k as f64 * f0 * (1.0 + 0.002 * d)) / 48000.0;
                let (mut re, mut im) = (0.0, 0.0);
                for (i, &s) in x[..8192].iter().enumerate() {
                    let h = 0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / 8192.0).cos();
                    re += s as f64 * h * (w * i as f64).cos();
                    im += s as f64 * h * (w * i as f64).sin();
                }
                best = best.max(re * re + im * im);
            }
            all += best;
            if (3400.0..4000.0).contains(&(k as f64 * f0)) {
                band += best;
            }
        }
        sum += 10.0 * (band / all).log10() / 3.0;
    }
    sum
}

#[test]
fn a_singers_closed_folds_let_the_ring_ring() {
    // The tube above the folds rings only while they are shut. A gap left open through the closed phase damped
    // it, and sung /u o/ were muffled (hill-climb log, "air through closed folds").
    for v in ["ɯ", "o"] {
        let (closed, leaky, quiet) = (ring_band(v, 0.15, 9.0), ring_band(v, 0.5, 9.0), ring_band(v, 0.15, 3.5));
        println!("/{v}/ 3.4-4 kHz: {closed:.1} dB, breathy {leaky:.1}, quiet {quiet:.1}");
        assert!(closed > leaky + 3.0 && closed > quiet + 3.0, "/{v}/: {closed:.1} dB, breathy {leaky:.1}, quiet {quiet:.1}");
    }
}
