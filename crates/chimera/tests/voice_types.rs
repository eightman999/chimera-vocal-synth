//! One person's build (`BodyTraits`), the voice's free colours (cheeks, falsetto, growl) and the
//! voice types made of them: each does what it says, and leaves the plain voice alone at rest.
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{BodyMix, BodyTraits, NEUTRAL};
use chimera::engine::{Engine, default_f0};
use chimera::phonetics::planner::vowel_artic;
use chimera::phonetics::sing::STYLES;
use chimera::voice::human_airway::HumanAirway;
use chimera::voice::human_voice::SourcePatch;
use chimera::voice::types::{voice_type, voice_types};

const T: BodyTraits = BodyMix::MALE.traits;

/// A held vowel at `fs`, in blocks of `block`: the second after the first half.
fn held(fs: f64, body: BodyMix, vowel: &str, p: &SourcePatch, block: usize) -> Vec<f64> {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_artic(&vowel_artic(vowel, body).unwrap(), None);
    e.set_source(p);
    e.set_gate(1.0);
    let mut out = vec![0.0f32; (1.5 * fs) as usize];
    for c in out.chunks_mut(block) {
        e.render(c);
    }
    assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: the voice went NaN");
    out[(0.5 * fs) as usize..].iter().map(|&x| x as f64).collect()
}

fn natural(f0: f64) -> SourcePatch {
    SourcePatch { f0: Some(f0), natural: Some(1.0), drift: Some(0.0), roughness: Some(0.0), ..Default::default() }
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

/// Level (dB) at `f`, over a Hann window.
fn level(x: &[f64], f: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    let n = x.len() as f64;
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        let a = std::f64::consts::TAU * f * i as f64 / 48000.0;
        re += w * v * a.cos();
        im += w * v * a.sin();
    }
    20.0 * (re.hypot(im) / n).log10()
}

/// The strongest level within 3 % of `f` (a voice's pitch wanders).
fn near(x: &[f64], f: f64) -> f64 {
    (-6..=6).map(|k| level(x, f * (1.0 + 0.005 * k as f64))).fold(f64::MIN, f64::max)
}

#[test]
fn a_build_clamps_round_trips_and_is_nothing_by_default() {
    assert_eq!(BodyMix::MALE.with_traits(T), BodyMix::MALE);
    assert_eq!(serde_json::to_string(&BodyMix::FEMALE).unwrap(), r#"{"female":1.0,"child":0.0}"#, "a plain body's JSON is as it was");
    let b = BodyMix::new(0.3, 0.1).with_traits(BodyTraits { size: 1.1, throat: 0.9, folds: 1.3, sinuses: 0.5, low: 41.0, high: 60.0, thickness: 0.9, tube: 1.1, fossa: 0.85, take: 9.0 });
    assert_eq!(serde_json::from_str::<BodyMix>(&serde_json::to_string(&b).unwrap()).unwrap(), b);
    let wild = BodyMix::MALE.with_traits(BodyTraits { size: 9.0, throat: f64::NAN, folds: 0.0, sinuses: -1.0, low: 3.0, high: f64::NAN, thickness: 22.0, tube: -1.0, fossa: f64::NAN, take: 2.6 });
    assert_eq!(wild.traits, BodyTraits { size: 1.2, throat: 1.0, folds: 0.6, sinuses: 0.0, low: 28.0, high: 0.0, thickness: 1.3, tube: 0.85, fossa: 1.0, take: 3.0 });
    assert!((default_f0(BodyMix::MALE.with_traits(BodyTraits { folds: 1.25, ..T })) - 88.0).abs() < 1e-9);
}

/// The tract's response (dB) and its first three formants, at the vowel and the velum given.
fn response(body: BodyMix, vowel: &str, velum: Option<f64>) -> (Vec<f64>, Vec<f64>) {
    let mut a = vowel_artic(vowel, body).unwrap().apply_to(&NEUTRAL);
    if let Some(v) = velum {
        a.velum = v;
    }
    let mut w = HumanAirway::new(96000.0, body.body());
    w.apply(&a, 0.0);
    let freqs: Vec<f64> = (0..1201).map(|i| 200.0 + 5.0 * i as f64).collect();
    let h = transfer_function(&w.net.linear_elements(), w.pharynx.first_node(), &freqs, &[w.glottis_port]);
    let formants = find_peaks(&freqs, &h.mag, 150.0).iter().map(|p| p.freq).take(3).collect();
    (h.pressure_db, formants)
}

#[test]
fn a_bigger_head_and_a_longer_throat_lower_the_formants() {
    let f = |t: BodyTraits| response(BodyMix::MALE.with_traits(t), "ə", None).1;
    let (small, plain, big, long) = (f(BodyTraits { size: 0.8, ..T }), f(T), f(BodyTraits { size: 1.2, ..T }), f(BodyTraits { throat: 1.25, ..T }));
    for k in 0..3 {
        assert!(small[k] > plain[k] && plain[k] > big[k], "F{}: {small:?} {plain:?} {big:?}", k + 1);
    }
    assert!(long[0] < plain[0], "{long:?} {plain:?}");
}

#[test]
fn the_lower_tract_has_its_own_resonances() {
    for vowel in ["ɑ", "i", "u"] {
        let at = |tube, fossa| response(BodyMix::MALE.with_traits(BodyTraits { tube, fossa, ..T }), vowel, None);
        let trough = |fossa| {
            let db = at(1.0, fossa).0;
            let notch = (560..1160).min_by(|&i, &j| db[i].total_cmp(&db[j])).unwrap();
            200 + 5 * notch
        };
        let short = trough(0.8);
        let long = trough(1.2);
        // A deeper blind branch lowers its quarter-wave antiresonance.
        assert!((4800..5600).contains(&short) && (3200..3800).contains(&long), "{vowel}: {short} {long}");
        let a = at(0.85, 1.0).0;
        let b = at(1.15, 1.0).0;
        let change = (460..1160).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
        assert!(change > 3.0, "{vowel}: changing the laryngeal tube moved the upper band by only {change} dB");
    }
}

#[test]
fn every_build_holds_at_every_device_rate() {
    for (k, body) in [BodyMix::MALE, BodyMix::CHILD].into_iter().enumerate() {
        for size in [0.8, 1.2] {
            for throat in [0.8, 1.25] {
                let b = body.with_traits(BodyTraits { size, throat, folds: if size < 1.0 { 0.6 } else { 1.5 }, sinuses: 1.0, ..T });
                let p = SourcePatch { cheeks: Some(1.0), growl: Some(1.0), falsetto: Some(0.5), strain: Some(1.0), raw: Some(1.0), lungs: Some(1.0), inhale: Some(1.0), ..natural(default_f0(b).min(500.0)) };
                let reference = rms(&held(48000.0, b, "ɑ", &p, 128));
                assert!(reference > 1e-3, "{b:?} is silent");
                for fs in [8000.0, 16000.0, 32000.0] {
                    let r = rms(&held(fs, b, "ɑ", &p, 128));
                    assert!(r > 0.4 * reference && r < 2.5 * reference, "body {k} {:?} at {fs} Hz: {r:.4}, 48 kHz {reference:.4}", b.traits);
                }
            }
        }
    }
}

#[test]
fn the_shortest_fossa_and_the_longest_tube_hold_at_device_rates() {
    // At a low device rate a short piriform branch needs fewer cells
    // to keep the time step within the Courant limit.
    for (mix, size, throat, thickness, tube, fossa) in [
        (BodyMix::CHILD, 0.8, 0.8, 0.7, 0.85, 0.8),
        (BodyMix::CHILD, 0.8, 1.25, 1.3, 1.15, 0.8),
        (BodyMix::MALE, 1.2, 1.25, 1.3, 1.15, 1.2),
    ] {
        let b = mix.with_traits(BodyTraits { size, throat, thickness, tube, fossa, take: 1.0, ..T });
        let p = natural(default_f0(b));
        let reference = rms(&held(48000.0, b, "ɑ", &p, 128));
        assert!(reference > 1e-3);
        for fs in [16000.0, 44100.0, 96000.0] {
            let r = rms(&held(fs, b, "ɑ", &p, 77));
            assert!((0.4..2.5).contains(&(r / reference)), "{b:?} {fs} Hz: {r:.4}, reference {reference:.4}");
        }
    }
}

#[test]
fn a_growl_adds_the_octave_below_and_only_then() {
    let at = |g: f64| {
        let x = held(48000.0, BodyMix::MALE, "ɑ", &SourcePatch { growl: Some(g), ..natural(150.0) }, 128);
        near(&x, 225.0) - near(&x, 150.0)
    };
    let (none, half, full) = (at(0.0), at(0.5), at(1.0));
    assert!(none < -25.0 && half > none + 10.0 && full > half, "{none:.1} {half:.1} {full:.1} dB");
}

#[test]
fn falsetto_thins_the_upper_partials() {
    let at = |f: f64| {
        let x = held(48000.0, BodyMix::MALE, "ɑ", &SourcePatch { falsetto: Some(f), ..natural(330.0) }, 128);
        (6..12).map(|k| near(&x, 330.0 * k as f64)).fold(f64::MIN, f64::max) - near(&x, 330.0)
    };
    let (chest, head) = (at(0.0), at(1.0));
    assert!(head < chest - 4.0, "chest {chest:.1}, falsetto {head:.1} dB");
}

#[test]
fn cheeks_and_sinuses_are_heard() {
    let differ = |a: &[f64], b: &[f64]| rms(&a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>()) / rms(a);
    let plain = held(48000.0, BodyMix::MALE, "i", &natural(120.0), 128);
    let slack = held(48000.0, BodyMix::MALE, "i", &SourcePatch { cheeks: Some(1.0), ..natural(120.0) }, 128);
    assert!(differ(&plain, &slack) > 0.03, "{}", differ(&plain, &slack));
    // the sinuses hang on the nose: behind a shut velum they are silent, behind an open one they shape /ĩ/
    let nose = |sinuses: f64| response(BodyMix::MALE.with_traits(BodyTraits { sinuses, ..T }), "i", Some(0.8)).0;
    let d = nose(0.0).iter().zip(nose(1.0)).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(d > 3.0, "{d:.1} dB");
}

#[test]
fn the_colours_do_not_depend_on_the_block_size() {
    let t = voice_type("enka").unwrap();
    let p = SourcePatch { f0: Some(180.0), natural: Some(1.0), ..t.source };
    assert_eq!(held(48000.0, t.body, "a", &p, 128), held(48000.0, t.body, "a", &p, 77));
}

#[test]
fn every_voice_type_is_a_whole_person() {
    let mut pitches = vec![];
    for t in voice_types() {
        assert!(STYLES.contains(&t.style), "{}: no style {}", t.id, t.style);
        assert_eq!(t.body, t.body.clamped(), "{}: a build out of range", t.id);
        assert_eq!(voice_type(t.id).unwrap().name, t.name);
        let mut p = t.source;
        p.f0 = Some(default_f0(t.body));
        p.natural = Some(1.0);
        let r = rms(&held(48000.0, t.body, "a", &p, 128));
        assert!(r > 3e-3 && r < 0.7, "{}: RMS {r:.4}", t.id);
        pitches.push((t.id, default_f0(t.body)));
    }
    let f = |id: &str| pitches.iter().find(|x| x.0 == id).unwrap().1;
    assert!(f("bass") < f("baritone") && f("baritone") < f("tenor") && f("tenor") < f("mezzo") && f("mezzo") < f("soprano"));
    assert!(voice_type("nobody").is_none());
}
