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
        chimera::phonetics::sing::style_posture("solo", 0.9, 0.0).unwrap().apply(&mut a);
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

/// The power spectrum (dB, by a windowed DFT) of a held Solo vowel at each of `hz`.
fn held_spectrum(body: chimera::anatomy::human::BodyMix, name: BodyName, vowel: &str, f0: f64, hz: &[f64]) -> Vec<f64> {
    use chimera::anatomy::human::{ArticKey, NEUTRAL, rest_tip};
    let mut a = chimera::phonetics::planner::sung_vowel_artic(vowel, body, 0.65).unwrap();
    chimera::phonetics::sing::style_posture("solo", 0.9, 0.0).unwrap().apply(&mut a);
    let x = a.apply_to(&NEUTRAL);
    let tip = rest_tip(x.jaw, x.tb_x, x.tb_y);
    a.set(ArticKey::TtX, tip.x);
    a.set(ArticKey::TtY, tip.y);
    let mut e = Engine::new(48000.0);
    e.set_body(name);
    e.set_source(&SourcePatch { f0: Some(f0), natural: Some(1.0), ..Default::default() });
    e.set_artic(&a, None);
    e.set_gate(1.0);
    let mut out = vec![0.0f32; 62000];
    e.render(&mut out);
    const N: usize = 4096;
    let mut p = vec![0.0; hz.len()];
    for start in [40000, 45000, 50000, 55000] {
        for (p, f) in p.iter_mut().zip(hz) {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &s) in out[start..start + N].iter().enumerate() {
                let (h, w) = (0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / N as f64).cos(), core::f64::consts::TAU * f / 48000.0 * i as f64);
                re += s as f64 * h * w.cos();
                im += s as f64 * h * w.sin();
            }
            *p += re * re + im * im;
        }
    }
    p.iter().map(|x| 10.0 * x.log10()).collect()
}

#[test]
fn a_mans_ring_is_below_three_and_a_half_kilohertz() {
    // Eleven men's 2.4-3.2 kHz is on average 13-22 dB over their 3.5-4.3, by vowel and pitch (VocalSet; one man in ten
    // is under 5). Ours had the two level: a spoken larynx
    // tube, and folds that shut as softly as a woman's (hill-climb log, "twenty singers").
    for v in ["i", "e", "a", "o"] {
        let mut d = 0.0;
        for f0 in [123.0, 165.0, 208.0] {
            let band = |lo: f64, hi: f64| {
                let hz: Vec<f64> = (1..60).map(|k| k as f64 * f0).filter(|f| (lo..hi).contains(f)).collect();
                let p = held_spectrum(chimera::anatomy::human::BodyMix::MALE, BodyName::Male, v, f0, &hz);
                10.0 * (p.iter().map(|x| 10f64.powf(x / 10.0)).sum::<f64>() / p.len() as f64).log10()
            };
            d += (band(2400.0, 3200.0) - band(3500.0, 4300.0)) / 3.0;
        }
        println!("male /{v}/: 2.4-3.2 kHz over 3.5-4.3: {d:+.1} dB");
        assert!(d > 6.0, "male /{v}/: {d:+.1} dB");
    }
}

#[test]
fn a_singers_voice_is_not_hoarse() {
    // Between the harmonics ours had 8-13 dB more than twenty singers' straight tones: too much breath noise,
    // jitter and shimmer (hill-climb log, "twenty singers"). Each harmonic from 0.5 to 3 kHz, found within 1.5 %
    // of its place (the pitch wanders), against the points midway to the next.
    use chimera::anatomy::human::BodyMix;
    let old = [[36.0, 36.0], [20.0, 20.0]];
    for ((body, name, f0), old) in [(BodyMix::FEMALE, BodyName::Female, 330.0), (BodyMix::MALE, BodyName::Male, 165.0)].into_iter().zip(old) {
        for (v, old) in ["a", "i"].into_iter().zip(old) {
            let at: Vec<f64> = (1..60).map(|k| k as f64 * f0).filter(|f| (500.0..3000.0).contains(f)).collect();
            let near: Vec<f64> = at.iter().flat_map(|f| (-5..=5).map(move |d| f * (1.0 + 0.003 * d as f64))).collect();
            let on: Vec<f64> = held_spectrum(body, name, v, f0, &near).chunks(11).map(|c| c.iter().cloned().fold(f64::MIN, f64::max)).collect();
            let off = held_spectrum(body, name, v, f0, &at.iter().map(|f| f + 0.5 * f0).collect::<Vec<_>>());
            let mean = |p: &[f64]| p.iter().sum::<f64>() / p.len() as f64;
            let d = mean(&on) - mean(&off);
            println!("{name:?} /{v}/: harmonics over the noise between them {d:.1} dB");
            assert!(d > old, "{name:?} /{v}/: {d:.1} dB");
        }
    }
}
