//! Mechanical growl couples through flow. Measure each slit separately
//! from the radiated audio, which can have a different fundamental.
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera::phonetics::planner::vowel_artic;
use chimera::voice::human_voice::SourcePatch;

fn vowel(fs: f64, body: BodyMix, vowel: &str, hz: f64, pressure: f64, growl: f64) -> Engine {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_artic(&vowel_artic(vowel, body).unwrap(), None);
    e.set_source(&SourcePatch {
        f0: Some(hz),
        natural: Some(1.0),
        tissue: Some(1.0),
        growl: Some(growl),
        pressure: Some(pressure),
        drift: Some(0.0),
        roughness: Some(0.0),
        vibrato_depth: Some(0.0),
        ..SourcePatch::NONE
    });
    e.set_gate(1.0);
    e
}

/// Count true-fold closures and record both the upper opening and sound.
fn held(body: BodyMix, vowel_name: &str, f0: f64, amount: f64) -> (Vec<f64>, Vec<f64>) {
    let mut e = vowel(48000.0, body, vowel_name, f0, 9.0, amount);
    e.render(&mut vec![0.0; 24000]);
    let start = e.voice().glottis.tissue_state().cycles;
    let mut x = Vec::new();
    let mut area = Vec::new();
    for _ in 0..24000 {
        let mut sample = [0.0];
        e.render(&mut sample);
        x.push(sample[0] as f64);
        let opening = e.voice().glottis.ventricular_area();
        assert_eq!(opening.is_some(), amount > 0.0);
        area.push(opening.unwrap_or_default());
    }
    let rate = (e.voice().glottis.tissue_state().cycles - start) as f64 * 2.0;
    assert!((rate - f0).abs() <= 2.0, "{rate} Hz");
    (x, area)
}

fn component(x: &[f64], hz: f64) -> f64 {
    let mut z = [0.0; 2];
    for (i, &y) in x.iter().enumerate() {
        let a = std::f64::consts::TAU * i as f64;
        let w = 1.0 - (a / x.len() as f64).cos();
        let (s, c) = (a * hz / 48000.0).sin_cos();
        z[0] += y * w * c;
        z[1] += y * w * s;
    }
    2.0 * z[0].hypot(z[1]) / x.len() as f64
}

#[test]
fn the_upper_slit_can_lock_to_every_other_cycle_but_has_its_own_rate() {
    let (plain, _) = held(BodyMix::MALE, "ɑ", 150.0, 0.0);
    let (rough, opening) = held(BodyMix::MALE, "ɑ", 150.0, 1.0);
    assert!(component(&opening, 75.0) > 0.015);
    assert!(component(&rough, 225.0) > 8.0 * component(&plain, 225.0));
    assert!(component(&rough, 75.0) > 0.06 * component(&rough, 150.0));

    // At another load the dominant motion is around 90 Hz, neither
    // the half nor the third a prescribed pulse divider would impose.
    let (_, opening) = held(BodyMix::FEMALE, "u", 300.0, 1.0);
    let motion = component(&opening, 90.0);
    assert!(motion > 0.008);
    assert!(motion > 2.0 * component(&opening, 100.0).max(component(&opening, 150.0)));
}

#[test]
fn the_lower_slit_keeps_oscillating_against_the_load() {
    // Omitting friction in the upper slit stalled weak and high voices.
    for (fs, body, name, pitch, pressure) in [
        (16000, BodyMix::MALE, "ɑ", 150.0, 9.0),
        (44100, BodyMix::FEMALE, "u", 180.0, 6.5),
        (48000, BodyMix::FEMALE, "e", 180.0, 6.5),
        (96000, BodyMix::FEMALE, "o", 180.0, 6.5),
        (16000, BodyMix::CHILD, "i", 250.0, 9.0),
    ] {
        let mut e = vowel(fs as f64, body, name, pitch, pressure, 1.0);
        let mut x = vec![0.0; fs / 2];
        e.render(&mut x);
        let start = e.voice().glottis.tissue_state().cycles;
        e.render(&mut x);
        let measured = (e.voice().glottis.tissue_state().cycles - start) as f64 * 2.0;
        assert!((measured - pitch).abs() <= 3.0, "{fs}, {name}: {measured}");
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        assert!(x.iter().any(|v| v.abs() > 0.001));
        assert_eq!(e.denormal_states(), 0);
    }
}

fn play(rate: usize, block: usize) -> Vec<f32> {
    let mut e = vowel(rate as f64, BodyMix::MALE, "ɑ", 150.0, 9.0, 0.0);
    let mut audio = Vec::new();
    for (tissue, amount, duration_ms, active) in [
        (1.0, 0.0, 160, false),
        (1.0, 0.5, 70, true),
        (1.0, 1.0, 220, true),
        (1.0, 0.0, 6, true),
        (1.0, 0.0, 260, false),
        (1.0, 1.0, 80, true),
        (0.0, 1.0, 95, false),
        (1.0, 1.0, 220, true),
    ] {
        let patch = SourcePatch {
            tissue: Some(tissue),
            growl: Some(amount),
            ..SourcePatch::NONE
        };
        e.set_source(&patch);
        let mut buf = vec![0.0; rate * duration_ms / 1000];
        for piece in buf.chunks_mut(block) {
            e.render(piece);
        }
        assert!(buf.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        audio.extend(buf);
        let area = e.voice().glottis.ventricular_area();
        assert_eq!(area.is_some(), active);
        // Hosts can resend a patch. It must not restart the oscillator.
        e.set_source(&patch);
        assert_eq!(e.voice().glottis.ventricular_area(), area);
    }
    e.voice_mut().glottis.reset();
    assert_eq!(e.voice().glottis.ventricular_area(), None);
    audio
}

#[test]
fn live_changes_and_release_do_not_depend_on_render_block_size() {
    for rate in [16000, 48000] {
        let big = play(rate, 16384);
        assert!(play(rate, 73) == big);
        assert!(play(rate, 1) == big);
    }
}
