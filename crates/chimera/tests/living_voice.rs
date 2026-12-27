//! A voice with an end to its breath and its notes: the comfortable range (`BodyTraits::low`, `high`), and what
//! `VoiceSource::strain`, `raw` and `inhale` do with it and with the lungs. The complaints were "are the lungs
//! endless?" and "there is no hoarseness, nothing alive" (hill-climb log, "Endless lungs, no strain").
use chimera::anatomy::human::{BodyMix, BodyTraits};
use chimera::control::score::{ControlKey, Gesture, Targets};
use chimera::engine::Engine;
use chimera::math::midi_to_hz;
use chimera::phonetics::planner::vowel_artic;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, passaggio, plan_song, singer_preset};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const FS: f64 = 48000.0;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const NONE: SourcePatch = SourcePatch::NONE;

/// Two [a]s of 1.2 s on `midi`, 0.9 s apart: the first from 0.1 s, the second from 2.2.
const NOTES: [(f64, f64); 2] = [(0.1, 1.3), (2.2, 3.4)];

fn voice(fs: f64, body: BodyMix, midi: f64, p: &SourcePatch) -> HumanVoice {
    let mut v = HumanVoice::new(fs, body.body(), 2);
    v.set_articulation(&vowel_artic("a", body).unwrap(), None);
    v.set_source(&SourcePatch { f0: Some(midi_to_hz(midi)), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), natural: Some(1.0), ..NONE });
    v.set_source(p);
    v.output_gain *= 0.125; // out of the limiter's way
    let notes = NOTES.map(|(a, b)| {
        let mut t = Targets::default();
        t.set(ControlKey::BREATH, 1.0).set(ControlKey::F0, midi_to_hz(midi));
        Gesture::new(a, b, 0.03, 0.05, 2.0, t)
    });
    v.schedule(&notes);
    v
}

fn sing_at(fs: f64, body: BodyMix, midi: f64, p: &SourcePatch, block: usize) -> Vec<f64> {
    let mut v = voice(fs, body, midi, p);
    let mut out = vec![0f32; (3.6 * fs) as usize];
    out.chunks_mut(block).for_each(|b| v.render(b));
    assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: the voice went NaN");
    out.into_iter().map(f64::from).collect()
}

fn sing(body: BodyMix, midi: f64, p: &SourcePatch) -> Vec<f64> {
    sing_at(FS, body, midi, p, 128)
}

/// Level (dB) between a and b (s)
fn level(x: &[f64], a: f64, b: f64) -> f64 {
    let s = &x[(a * FS) as usize..(b * FS) as usize];
    10.0 * (s.iter().map(|v| v * v).sum::<f64>() / s.len() as f64).max(1e-24).log10()
}

/// Harmonics to noise (dB) between a and b: the median over 40 ms windows of the autocorrelation at the pitch's period.
fn hnr(x: &[f64], midi: f64, a: f64, b: f64) -> f64 {
    let period = FS / midi_to_hz(midi);
    let n = (0.04 * FS) as usize;
    let mut all: Vec<f64> = (0..).map(|k| ((a + 0.02 * k as f64) * FS) as usize).take_while(|i| ((i + 2 * n) as f64) < b * FS + n as f64).map(|i| {
        let r = ((0.94 * period) as usize..=(1.06 * period) as usize).map(|lag| {
            let (u, v) = (&x[i..i + n], &x[i + lag..i + lag + n]);
            let dot = |p: &[f64], q: &[f64]| p.iter().zip(q).map(|(a, b)| a * b).sum::<f64>();
            dot(u, v) / (dot(u, u) * dot(v, v)).sqrt()
        }).fold(0.0, f64::max).clamp(1e-3, 0.99999);
        10.0 * (r / (1.0 - r)).log10()
    }).collect();
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

fn build(low: f64, high: f64) -> BodyMix {
    BodyMix::MALE.with_traits(BodyTraits { low, high, ..Default::default() })
}

/// The range is the body's own until it is set, lower with longer folds, and a man's lies under a woman's. Moving both
/// ends takes the change to head voice along; widening it, as training does, leaves it.
#[test]
fn a_range_is_the_bodys_own_and_moves_the_register_when_it_moves() {
    let own = BodyMix::MALE.range();
    let (she, child) = (BodyMix::FEMALE.range(), BodyMix::CHILD.range());
    assert!(she.0 >= own.0 + 8.0 && she.1 >= own.1 + 8.0 && child.1 > she.1, "{own:?} {she:?} {child:?}");
    let long = BodyMix::MALE.with_traits(BodyTraits { folds: 1.3, ..Default::default() });
    assert!((long.range().0 - (own.0 + long.traits.folds_shift())).abs() < 1e-9 && long.range_shift() == 0.0);
    assert_eq!(build(40.0, 41.0).range(), (40.0, 45.0), "never narrower than a fourth");
    let centre = |b| passaggio(b, "pop").centre;
    assert_eq!(centre(build(own.0, own.1)), centre(BodyMix::MALE));
    assert_eq!(centre(build(own.0 - 4.0, own.1 + 5.0)), centre(BodyMix::MALE), "wider, not higher");
    assert!((centre(build(own.0 + 4.0, own.1 + 6.0)) - centre(BodyMix::MALE) - 4.0).abs() < 1e-9);
    assert!((centre(build(own.0 - 5.0, own.1 - 3.0)) - centre(BodyMix::MALE) + 3.0).abs() < 1e-9);
}

/// At 0 none of it changes a sample, and within the range `strain` doesn't either.
#[test]
fn a_voice_without_them_and_one_at_ease_are_unchanged() {
    for lungs in [0.0, 1.0] {
        let p = SourcePatch { lungs: Some(lungs), ..NONE };
        let plain = sing(BodyMix::MALE, 55.0, &p);
        assert!(plain == sing(BodyMix::MALE, 55.0, &SourcePatch { strain: Some(0.0), raw: Some(0.0), inhale: Some(0.0), ..p }), "lungs {lungs}: zeros changed the sound");
        // (the voice glides up from its first pitch, A2, so the range takes that in)
        assert!(plain == sing(build(42.0, 64.0), 55.0, &SourcePatch { strain: Some(1.0), ..p }), "lungs {lungs}: strain changed a note within the range");
        assert!(plain == sing(build(50.0, 54.0), 55.0, &p), "lungs {lungs}: the range changed a voice that doesn't strain");
    }
    // endless lungs are full: no breath to draw
    assert!(sing(BodyMix::MALE, 55.0, &NONE) == sing(BodyMix::MALE, 55.0, &SourcePatch { inhale: Some(1.0), ..NONE }));
}

/// The more `raw`, the more noise between the harmonics (a clean voice has some 24 dB, PJS's singer 21, a husky one under
/// 15), and it is not the same from one phrase to the next.
#[test]
fn a_raw_voice_is_hoarser() {
    for (body, midi) in [(BodyMix::MALE, 55.0), (BodyMix::FEMALE, 64.0)] {
        let at = |raw: f64| hnr(&sing(body, midi, &SourcePatch { raw: Some(raw), ..NONE }), midi, 0.4, 1.2);
        let (none, half, full) = (at(0.0), at(0.5), at(1.0));
        println!("{body:?}: {none:.1} {half:.1} {full:.1} dB");
        assert!(half < none - 1.0 && half > none - 9.0 && full < none - 5.0 && full > 5.0, "{none:.1} {half:.1} {full:.1} dB");
    }
}

/// Past the top of the range the voice pushes: louder, and rougher; the same note inside a higher range isn't. Under the
/// bottom it weakens.
#[test]
fn a_note_outside_the_range_strains() {
    let p = SourcePatch { strain: Some(1.0), raw: Some(0.3), ..NONE };
    let calm = SourcePatch { strain: Some(0.0), ..p };
    let (hard, easy) = (sing(build(40.0, 57.0), 65.0, &p), sing(build(40.0, 57.0), 65.0, &calm));
    let (l, h) = (level(&hard, 0.5, 1.2) - level(&easy, 0.5, 1.2), hnr(&hard, 65.0, 0.5, 1.2) - hnr(&easy, 65.0, 0.5, 1.2));
    println!("above: {l:+.1} dB, HNR {h:+.1} dB");
    assert!(l > 0.4 && h < -1.0, "above: {l:+.1} dB, HNR {h:+.1} dB");
    assert!(sing(build(40.0, 70.0), 65.0, &p) == sing(build(40.0, 70.0), 65.0, &calm), "the note lies inside this range");
    let (weak, plain) = (sing(build(55.0, 74.0), 46.0, &p), sing(build(55.0, 74.0), 46.0, &calm));
    let l = level(&weak, 0.5, 1.2) - level(&plain, 0.5, 1.2);
    println!("below: {l:+.1} dB");
    assert!(l < -1.0, "below: {l:+.1} dB");
}

/// The folds feel the pitch being sung, including a bend, at the speed of the glide.
#[test]
fn strain_follows_the_bent_note() {
    let mut v = voice(FS, build(47.0, 61.0), 55.0, &SourcePatch { strain: Some(1.0), ..NONE });
    let mut b = [0f32; 480]; // 10 ms
    for _ in 0..45 {
        v.render(&mut b);
    }
    v.bend = 2.0;
    v.render(&mut b);
    assert_eq!(v.glottis.params.press, 0.0, "still gliding within the range");
    for (bend, expected) in [(2.0, 0.8..=1.0), (0.5, -0.6..=-0.25), (1.0, 0.0..=0.0)] {
        v.bend = bend;
        for _ in 0..20 {
            v.render(&mut b);
        }
        let press = v.glottis.params.press;
        assert!(expected.contains(&press), "bend {bend}, press {press}");
    }
}

/// Leaving Sing turns the lungs off. Even halfway through an in-breath the folds must close again.
#[test]
fn an_interrupted_breath_releases_the_folds() {
    let mut v = voice(FS, BodyMix::MALE, 55.0, &SourcePatch { lungs: Some(1.0), inhale: Some(1.0), ..NONE });
    let mut t = VoiceTelemetry::default();
    let mut b = [0f32; 480];
    for _ in 0..197 {
        v.render(&mut b);
    }
    v.telemetry(&mut t);
    assert!(t.p_lung < -0.5, "expected an in-breath, got {} cmH₂O", t.p_lung);
    for off in ["lungs", "inhale", "score"] {
        let mut v = v.clone();
        match off {
            "lungs" => v.set_source(&SourcePatch { lungs: Some(0.0), ..NONE }),
            "inhale" => v.set_source(&SourcePatch { inhale: Some(0.0), ..NONE }),
            _ => v.cancel_score(),
        }
        for _ in 0..12 {
            v.render(&mut b);
        }
        v.telemetry(&mut t);
        assert!(t.p_lung.abs() < 0.01, "{off} off, still drawing {} cmH₂O", t.p_lung);
        v.set_gate(1.0);
        for _ in 0..30 {
            v.render(&mut b);
        }
        v.telemetry(&mut t);
        assert!(t.p_lung > 6.0 && t.voicing > 0.9 && t.out_rms > 1e-4, "{off} off, next note: {} cmH₂O, voicing {}, RMS {}", t.p_lung, t.voicing, t.out_rms);
    }
}

/// The breath is drawn just before the next entry, not when the last one ends, and heard. It fills the lungs, and it is
/// over before the voice comes in.
#[test]
fn a_breath_is_drawn_and_heard_before_the_next_entry() {
    for (body, midi) in [(BodyMix::MALE, 55.0), (BodyMix::FEMALE, 64.0)] {
        let at = |inhale: f64| {
            let x = sing(body, midi, &SourcePatch { lungs: Some(1.0), inhale: Some(inhale), ..NONE });
            let vowel = level(&x, 0.5, 1.2);
            // (the second entry is at 2.17 s: 2.2, less its rise)
            (level(&x, 1.55, 1.75) - vowel, level(&x, 1.98, 2.10) - vowel, level(&x, 2.155, 2.17) - vowel)
        };
        let (none, some, full) = (at(0.0), at(0.4), at(1.0));
        println!("{body:?}: {none:.1?} {some:.1?} {full:.1?}");
        assert!(none.1 < -80.0, "silent without: {:.1} dB", none.1);
        assert!((-34.0..-14.0).contains(&full.1) && some.1 < full.1 - 4.0 && some.1 > -55.0, "{some:?} {full:?}");
        assert!(full.0 < full.1 - 25.0, "drawn too early: {:.1} dB against {:.1}", full.0, full.1);
        assert!(full.2 < full.1 - 5.0, "still drawn as the voice comes in: {:.1} dB", full.2);
    }
    // nobody gasps after the last note, nor between two notes 0.15 s apart
    let p = SourcePatch { lungs: Some(1.0), inhale: Some(1.0), ..NONE };
    let mut v = voice(FS, BodyMix::MALE, 55.0, &p);
    let mut t = Targets::default();
    t.set(ControlKey::BREATH, 1.0).set(ControlKey::F0, midi_to_hz(55.0));
    v.schedule(&[Gesture::new(3.66, 4.0, 0.03, 0.05, 2.0, t)]);
    let mut out = vec![0f32; (5.2 * FS) as usize];
    out.chunks_mut(128).for_each(|b| v.render(b));
    let x: Vec<f64> = out.into_iter().map(f64::from).collect();
    let vowel = level(&x, 0.5, 1.2);
    let (between, after) = (level(&x, 3.58, 3.62) - vowel, level(&x, 4.3, 5.2) - vowel);
    println!("between short notes {between:.1} dB, after the last {after:.1}");
    assert!(between < -38.0 && after < -60.0, "between short notes {between:.1} dB, after the last {after:.1}");
    let mut v = voice(FS, BodyMix::MALE, 55.0, &SourcePatch { lungs: Some(1.0), inhale: Some(0.6), ..NONE });
    let mut t = VoiceTelemetry::default();
    let (mut low, mut full) = (1.0f64, 0.0f64);
    let mut b = [0f32; 480];
    for k in 0..220 {
        v.render(&mut b);
        v.telemetry(&mut t);
        if k == 135 {
            low = t.lung_volume;
        }
        full = t.lung_volume;
    }
    println!("lungs {low:.3} after the phrase, {full:.3} at the next");
    assert!(full > low + 0.02 && full <= 0.86, "lungs {low:.3} after the phrase, {full:.3} at the next");
}

/// "The breath is far too loud": in pop it stood 13-15 dB under the voice to the ear, where PJS's singer's stands 25 (10-90
/// %: 38-18). So it is silent until `inhale` is turned up, and at 0.25 still under his. It had been set by its level in dB, on gaps so short that their edges were what was measured.
#[test]
fn a_breath_turned_up_a_little_is_under_a_singers() {
    // the ear's weighting (BS.1770, 48 kHz)
    let weighted = |x: &[f64]| {
        let mut y = x.to_vec();
        for (b, a) in [([1.53512485958697, -2.69169618940638, 1.19839281085285], [-1.69065929318241, 0.73248077421585]), ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621])] {
            let (mut p, mut q) = (0.0, 0.0);
            for v in &mut y {
                let o = b[0] * *v + p;
                p = b[1] * *v - a[0] * o + q;
                q = b[2] * *v - a[1] * o;
                *v = o;
            }
        }
        y
    };
    for inhale in [0.0, 0.25] {
        for (body, midi) in [(BodyMix::MALE, 55.0), (BodyMix::FEMALE, 64.0)] {
            // a phrase as it is sung, from 0.6 s: the breath before it has 0.2 s to itself
            let s = singer_preset("pop");
            let notes: Vec<SungNote> = word_syllables("あるかな").into_iter().map(|syl| SungNote { midi, beats: 0.5, syl }).collect();
            let o = SongOptions {
                body, bpm: 60.0, t0: 0.6, style: "pop".into(), natural: s.natural, support: s.support, openness: s.openness, posture: Some(s.posture),
                accent: s.accent, meter: 4.0, pitch_adapt: s.pitch_adapt, register: s.register, ..Default::default()
            };
            let mut v = HumanVoice::new(FS, body.body(), 2);
            v.set_source(&SourcePatch { f0: Some(midi_to_hz(midi)), voiced: Some(true), natural: Some(s.natural), lungs: Some(s.lungs), strain: Some(s.strain), raw: Some(s.raw), inhale: Some(inhale), ..NONE });
            v.schedule(&plan_song(&notes, &o).gestures);
            let mut out = vec![0f32; (2.6 * FS) as usize];
            out.chunks_mut(128).for_each(|b| v.render(b));
            let x = weighted(&out.into_iter().map(f64::from).collect::<Vec<_>>());
            let breath = (0..40).map(|k| 0.05 + 0.01 * k as f64).map(|t| level(&x, t, t + 0.05)).fold(f64::MIN, f64::max) - level(&x, 0.65, 2.5);
            println!("inhale {inhale}, {midi}: {breath:.1} dB");
            let under = if inhale == 0.0 { f64::MIN..-60.0 } else { -45.0..-25.0 };
            assert!(under.contains(&breath), "inhale {inhale}, {midi}: the breath is {breath:.1} dB re the voice, a singer's -25");
        }
    }
}

const ALL: SourcePatch = SourcePatch { strain: Some(1.0), raw: Some(1.0), inhale: Some(1.0), lungs: Some(1.0), ..NONE };

#[test]
fn a_living_voice_holds_at_any_block_size_and_device_rate() {
    let b = build(40.0, 57.0);
    assert!(sing(b, 63.0, &ALL) == sing_at(FS, b, 63.0, &ALL, 77), "the block size changed the sound");
    // (the engine runs a slow device's airway faster than the device)
    let at = |fs: f64| {
        let mut e = Engine::new(fs);
        e.set_body(b);
        e.set_artic(&vowel_artic("a", b).unwrap(), None);
        e.set_source(&SourcePatch { f0: Some(midi_to_hz(63.0)), natural: Some(1.0), ..ALL });
        let mut out = vec![0f32; (4.0 * fs) as usize];
        for (k, c) in out.chunks_mut((0.1 * fs) as usize).enumerate() {
            e.set_gate(if k % 20 < 14 { 1.0 } else { 0.0 });
            c.chunks_mut(128).for_each(|c| e.render(c));
        }
        assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: the voice went NaN");
        (out.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / out.len() as f64).sqrt()
    };
    let reference = at(FS);
    for fs in [8000.0, 16000.0, 32000.0, 96000.0] {
        let r = at(fs);
        assert!(r > 0.4 * reference && r < 2.5 * reference, "{fs} Hz: {r:.4}, 48 kHz {reference:.4}");
    }
}

#[test]
fn a_living_voice_allocates_nothing() {
    let mut v = voice(FS, build(40.0, 57.0), 63.0, &ALL);
    let mut b = [0f32; 128];
    v.render(&mut b);
    let before = ALLOCS.with(|n| n.get());
    for _ in 0..1300 {
        v.render(&mut b);
    }
    assert_eq!(ALLOCS.with(|n| n.get()), before);
}
