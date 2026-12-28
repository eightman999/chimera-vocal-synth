//! The vibrato's mechanism and the singing styles' vibrato (phase 4b):
//!  - `VoiceSource::vibrato_pulse`: the lung pressure and the folds' tension swing with the
//!    vibrato, and its extent and rate wander; 0 is the plain sine, exactly.
//!  - the `vibratoRate` score key: a multiplier on the voice's vibrato rate, ×1 without a gesture.
//!  - `SongOptions::vibrato_shape`: a held vowel's vibrato takes the style's depth, rate, growth and
//!    quickening (`sing::style_vibrato`), and differs a little from note to note.
//!  - the vibrato makes room for a kobushi turn and a fall's drop (fades out before them).
//!
//! Measured on the male voice, the CLI's sung source (pressure 9, tension 0.55), drift off, the
//! limiter out of the way, f0 from the telemetry every 32 samples at 48 kHz.
use chimera::anatomy::human::{BODY_MALE, BodyMix};
use chimera::control::score::{ControlKey, Gesture, GestureScore, Targets};
use chimera::control::singer::Singer;
use chimera::engine::Engine;
use chimera::phonetics::sing::{MelismaOptions, NoteOnOptions, STYLES, SongOptions, SungNote, VIBRATO_FADE, VibratoStyle, midi_to_hz, plan_melisma, plan_note_on, plan_song, shaped_vibrato_style, style_vibrato};
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const FS: f64 = 48000.0;
const HOP: usize = 32;
const A3: f64 = 57.0;

// ---- counting allocator (thread-local counts, so parallel tests don't disturb each other)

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
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn allocs() -> usize {
    ALLOCS.with(|n| n.get())
}

// ---- helpers

fn la(onset: &str, nucleus: &str, end: bool) -> Syllable {
    let onset = if onset.is_empty() { vec![] } else { vec![Segment::new(onset)] };
    Syllable { text: "la".into(), onset, nucleus: Segment::new(nucleus), word_end: true, phrase_end: end, ..Default::default() }
}

fn held_note(midi: f64, secs: f64) -> Vec<SungNote> {
    vec![SungNote { midi, beats: secs, syl: la("", "a", true) }]
}

fn opts(style: &str, vibrato: f64, shape: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, vibrato, openness: 1.0, style: style.into(), vibrato_shape: shape, ..Default::default() }
}

fn printed(p: &Plan) -> String {
    format!("{:?}", p.gestures)
}

fn voice(f0: f64, pulse: Option<f64>) -> HumanVoice {
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { f0: Some(f0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), drift: Some(0.0), vibrato_pulse: pulse, ..Default::default() });
    v.output_gain *= 0.125;
    v
}

struct Track {
    t: Vec<f64>,
    f0: Vec<f64>,
    p: Vec<f64>,
    /// output power per hop
    pow: Vec<f64>,
    out: Vec<f32>,
}

fn run(v: &mut HumanVoice, secs: f64) -> Track {
    let n = (secs * FS) as usize / HOP;
    let mut tr = Track { t: Vec::with_capacity(n), f0: Vec::with_capacity(n), p: Vec::with_capacity(n), pow: Vec::with_capacity(n), out: vec![0.0; n * HOP] };
    let mut tele = VoiceTelemetry::default();
    for (i, c) in tr.out.chunks_mut(HOP).enumerate() {
        v.render(c);
        v.telemetry(&mut tele);
        tr.t.push(((i + 1) * HOP) as f64 / FS);
        tr.f0.push(tele.f0);
        tr.p.push(tele.p_lung);
        tr.pow.push(c.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / HOP as f64);
    }
    tr
}

/// A held vowel sung through the planner, and the plan.
fn sing(notes: &[SungNote], o: &SongOptions, pulse: Option<f64>) -> (Plan, Track) {
    let p = plan_song(notes, o);
    let mut v = voice(midi_to_hz(notes[0].midi), pulse);
    v.schedule(&p.gestures);
    let tr = run(&mut v, p.end + 0.3);
    (p, tr)
}

fn cents(f: f64, hz: f64) -> f64 {
    1200.0 * (f / hz).log2()
}

#[derive(Clone, Copy, Debug)]
struct Cycle {
    t: f64,
    rate: f64,
    /// half the peak-to-peak (cents)
    ext: f64,
    /// mean pitch over the cycle (cents)
    mean: f64,
    /// the level's swing over the cycle (dB, 20 ms windows)
    level: f64,
    /// the lung pressure's half peak-to-peak over its mean
    p: f64,
}

/// The vibrato's cycles between t0 and t1 (upward zero crossings of the pitch about `hz`).
fn cycles(tr: &Track, hz: f64, t0: f64, t1: f64) -> Vec<Cycle> {
    let c: Vec<f64> = tr.f0.iter().map(|f| cents(*f, hz)).collect();
    // level over 20 ms (30 hops), centred
    let h = 15usize;
    let level: Vec<f64> = (0..tr.pow.len())
        .map(|k| {
            let (a, b) = (k.saturating_sub(h), (k + h + 1).min(tr.pow.len()));
            10.0 * (tr.pow[a..b].iter().sum::<f64>() / (b - a) as f64).max(1e-20).log10()
        })
        .collect();
    let mut zc = Vec::new();
    for k in 1..c.len() {
        if tr.t[k] > t0 && tr.t[k] < t1 && c[k - 1] < 0.0 && c[k] >= 0.0 {
            zc.push((k, tr.t[k - 1] + (0.0 - c[k - 1]) / (c[k] - c[k - 1]) * (tr.t[k] - tr.t[k - 1])));
        }
    }
    zc.windows(2)
        .map(|w| {
            let (a, b) = (w[0].0, w[1].0);
            let span = a..b;
            let mx = c[span.clone()].iter().cloned().fold(f64::MIN, f64::max);
            let mn = c[span.clone()].iter().cloned().fold(f64::MAX, f64::min);
            let lmx = level[span.clone()].iter().cloned().fold(f64::MIN, f64::max);
            let lmn = level[span.clone()].iter().cloned().fold(f64::MAX, f64::min);
            let pmx = tr.p[span.clone()].iter().cloned().fold(f64::MIN, f64::max);
            let pmn = tr.p[span.clone()].iter().cloned().fold(f64::MAX, f64::min);
            let pm = tr.p[span.clone()].iter().sum::<f64>() / (b - a) as f64;
            Cycle { t: w[0].1, rate: 1.0 / (w[1].1 - w[0].1), ext: 0.5 * (mx - mn), mean: c[span].iter().sum::<f64>() / (b - a) as f64, level: lmx - lmn, p: 0.5 * (pmx - pmn) / pm }
        })
        .collect()
}

fn mean(x: impl Iterator<Item = f64>) -> f64 {
    let v: Vec<f64> = x.collect();
    v.iter().sum::<f64>() / v.len() as f64
}

fn corr(x: &[f64], y: &[f64]) -> f64 {
    let (mx, my) = (mean(x.iter().cloned()), mean(y.iter().cloned()));
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
    let sx: f64 = x.iter().map(|a| (a - mx).powi(2)).sum::<f64>().sqrt();
    let sy: f64 = y.iter().map(|b| (b - my).powi(2)).sum::<f64>().sqrt();
    sxy / (sx * sy)
}

/// The vowel's span in a plan.
fn vowel(p: &Plan, k: usize) -> (f64, f64) {
    let v: Vec<_> = p.segments.iter().filter(|s| matches!(s.ipa.as_str(), "a" | "ɑ")).collect();
    (v[k].t0, v[k].t1)
}

// ---- 1. defaults

/// Every new setting at its default leaves the plans as they were (the goldens check the plans and
/// the audio of the existing songs; this checks the options themselves): vibrato_shape 0 is the
/// plan without it, no default plan has a vibratoRate key, and a vibrato pulse of 0 is the voice
/// without it, sample for sample.
#[test]
fn defaults_leave_the_plan_and_the_sound_as_they_were() {
    let notes = vec![SungNote { midi: 57.0, beats: 2.0, syl: la("l", "a", false) }, SungNote { midi: 59.0, beats: 1.0, syl: la("m", "a", false) }, SungNote { midi: 57.0, beats: 3.0, syl: la("l", "a", true) }];
    for style in STYLES.iter().chain(&["", "nonsense"]) {
        let base = opts(style, 35.0, 0.0);
        let p = plan_song(&notes, &base);
        assert_eq!(printed(&plan_song(&notes, &SongOptions { vibrato_shape: f64::NAN, ..base.clone() })), printed(&p), "{style}");
        assert_eq!(printed(&plan_song(&notes, &SongOptions { vibrato_shape: -1.0, ..base.clone() })), printed(&p), "{style}");
        assert!(p.gestures.iter().all(|g| !g.targets.has(ControlKey::VIBRATO_RATE)), "{style}: a vibratoRate key in a default plan");
        let on = plan_note_on(&notes[0].syl, 57.0, &NoteOnOptions { body: "male".into(), vibrato: 35.0, tag: 2.0, style: style.to_string(), ..Default::default() });
        assert!(on.iter().all(|g| !g.targets.has(ControlKey::VIBRATO_RATE)));
        let m = plan_melisma(59.0, &MelismaOptions { vibrato: 35.0, tag: 2.0, style: style.to_string(), ..Default::default() });
        assert!(m.iter().all(|g| !g.targets.has(ControlKey::VIBRATO_RATE)));
    }
    assert_eq!(shaped_vibrato_style("enka", 0.0), VibratoStyle::PLAIN);
    // the voice: pulse 0 (set) against unset, with a vibrato
    let p = plan_song(&held_note(A3, 2.0), &opts("classical", 50.0, 0.0));
    let render = |pulse: Option<f64>| {
        let mut v = voice(midi_to_hz(A3), pulse);
        v.schedule(&p.gestures);
        let mut out = vec![0.0f32; (2.5 * FS) as usize];
        v.render(&mut out);
        out
    };
    assert!(render(Some(0.0)) == render(None), "vibrato_pulse 0 changed the sound");
}

// ---- 2. the pulse

/// Pulse 1 against 0 on a held /a/, male A3, vibrato 50, 6 s. Measured (the cycles from 1 s to
/// 0.2 s before the vowel's end): the lung pressure ±4.96 % (pulse 0: none) in phase with f0
/// (r = +0.999); the level's swing per cycle 3.80 → 4.64 dB (+0.84); the mean pitch over whole
/// cycles +0.05 cents; the extent from cycle to cycle 45.2-55.3 cents about 49.6 (−9 %, +11 %; sd
/// 4.1 %; pulse 0: 49.4 every cycle); the mean rate 5.94 Hz (pulse 0: 5.96).
#[test]
fn the_pulse_moves_the_breath_and_the_level_with_the_pitch() {
    let notes = held_note(A3, 6.0);
    let o = opts("classical", 50.0, 0.0);
    let hz = midi_to_hz(A3);
    let (p, off) = sing(&notes, &o, None);
    let (_, on) = sing(&notes, &o, Some(1.0));
    let (a, b) = vowel(&p, 0);
    let (c0, c1) = (cycles(&off, hz, a + 1.0, b - 0.2), cycles(&on, hz, a + 1.0, b - 0.2));
    let lv = |c: &[Cycle]| mean(c.iter().map(|x| x.level));
    let ps = |c: &[Cycle]| mean(c.iter().map(|x| x.p));
    let exts: Vec<f64> = c1.iter().map(|x| x.ext).collect();
    let me = mean(exts.iter().cloned());
    let (emin, emax) = (exts.iter().cloned().fold(f64::MAX, f64::min), exts.iter().cloned().fold(f64::MIN, f64::max));
    let sd = (exts.iter().map(|e| (e - me).powi(2)).sum::<f64>() / exts.len() as f64).sqrt() / me;
    let mean_pitch = mean(c1.iter().map(|x| x.mean));
    let rate = mean(c1.iter().map(|x| x.rate));
    // the breath against the pitch, over the steady part
    let ks: Vec<usize> = (0..on.t.len()).filter(|k| on.t[*k] > a + 1.0 && on.t[*k] < b - 0.2).collect();
    let pc: Vec<f64> = ks.iter().map(|k| cents(on.f0[*k], hz)).collect();
    let pp: Vec<f64> = ks.iter().map(|k| on.p[*k]).collect();
    let r = corr(&pc, &pp);
    println!(
        "pulse 0: level ±{:.2} dB, pLung ±{:.2} %, extent {:.1} c, rate {:.2} Hz; pulse 1: level {:.2} dB, pLung ±{:.2} % (r {r:+.3}), extent {me:.1} c ({emin:.1}..{emax:.1}, sd {:.1} %), rate {rate:.2} Hz, mean pitch {mean_pitch:+.2} c",
        lv(&c0),
        100.0 * ps(&c0),
        mean(c0.iter().map(|x| x.ext)),
        mean(c0.iter().map(|x| x.rate)),
        lv(&c1),
        100.0 * ps(&c1),
        100.0 * sd
    );
    assert!(ps(&c0) < 1e-6, "the breath moved without the pulse");
    assert!((0.04..0.06).contains(&ps(&c1)), "pLung ±{:.2} %", 100.0 * ps(&c1));
    assert!(r > 0.9, "pLung against f0: r {r:.3}");
    let grow = lv(&c1) - lv(&c0);
    assert!((0.5..1.5).contains(&grow), "the level's swing grew by {grow:.2} dB");
    assert!(mean_pitch.abs() < 3.0, "mean pitch {mean_pitch:+.2} cents");
    assert!(emax / me - 1.0 > 0.06 && 1.0 - emin / me > 0.06 && emax / me < 1.14 && emin / me > 0.86, "extent {emin:.1}..{emax:.1} about {me:.1}");
    assert!((rate / 6.0 - 1.0).abs() < 0.02, "mean rate {rate:.2} Hz");
}

/// Pulse 1 with no vibrato is no change at all: the breath, the folds and the pitch are those of
/// pulse 0, sample for sample.
#[test]
fn the_pulse_without_a_vibrato_changes_nothing() {
    let p = plan_song(&held_note(A3, 2.0), &opts("classical", 0.0, 0.0));
    let render = |pulse: Option<f64>| {
        let mut v = voice(midi_to_hz(A3), pulse);
        v.schedule(&p.gestures);
        let mut out = vec![0.0f32; (2.5 * FS) as usize];
        v.render(&mut out);
        out
    };
    assert!(render(Some(1.0)) == render(None), "pulse 1 without a vibrato changed the sound");
}

// ---- 3. the rate key

/// A vibratoRate gesture at ×0.85 from 1.5 to 3.5 s on a voice with a 50-cent, 6 Hz vibrato
/// (`VoiceSource::vibrato_depth`): measured 5.15 Hz under it (×0.853), 6.04 before and 5.98 after;
/// the largest step in f0 between 32-sample hops, 1.333 cents, is the sine's own slope at 6 Hz plus
/// the slow wobble (no jump of phase).
#[test]
fn the_rate_key_multiplies_the_rate_with_a_continuous_phase() {
    let hz = midi_to_hz(A3);
    let mut v = voice(hz, None);
    v.set_source(&SourcePatch { vibrato_depth: Some(50.0), vibrato_rate: Some(6.0), ..Default::default() });
    v.set_gate(1.0);
    v.schedule(&[Gesture::new(1.5, 3.5, 0.15, 0.15, 2.0, Targets::default().with(ControlKey::VIBRATO_RATE, 0.85)).label("vibrato rate")]);
    let tr = run(&mut v, 5.5);
    let rate = |a: f64, b: f64| mean(cycles(&tr, hz, a, b).iter().map(|c| c.rate));
    let (before, under, after) = (rate(0.5, 1.3), rate(1.8, 3.5), rate(3.9, 5.4));
    println!("rate before {before:.3} Hz, under the gesture {under:.3} (×{:.3}), after {after:.3}", under / before);
    assert!((before / 6.0 - 1.0).abs() < 0.02 && (after / 6.0 - 1.0).abs() < 0.02, "{before:.3} {after:.3}");
    assert!((under / (0.85 * 6.0) - 1.0).abs() < 0.02, "{under:.3} Hz under ×0.85");
    // the phase is continuous: no step in pitch steeper than the sine's own slope allows
    let c: Vec<f64> = tr.f0.iter().map(|f| cents(*f, hz)).collect();
    let slope = 2.0 * std::f64::consts::PI * 6.0 * 1.06 * 50.0 * HOP as f64 / FS;
    let worst = c.windows(2).skip((0.3 * FS) as usize / HOP).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    println!("largest step {worst:.3} cents per hop (the sine's slope {slope:.3})");
    assert!(worst <= 1.05 * slope, "a step of {worst:.3} cents");
}

// ---- 4. the styles' vibrato

/// The blended vibrato depth and rate multiplier a plan asks for at time t.
fn asked(p: &Plan, t: f64) -> (f64, f64) {
    let mut s = GestureScore::new();
    s.add_all(&p.gestures);
    let d = s.blend(ControlKey::VIBRATO, t);
    let r = s.blend(ControlKey::VIBRATO_RATE, t);
    ((d.value * d.weight) / (0.05 + d.weight), if r.weight > 0.0 { 1.0 + (r.value - 1.0) * (r.weight / 2.0).min(1.0) } else { 1.0 })
}

/// vibrato_shape 1, a 4 s held /a/ (male A3, vibrato 50) per style. The plan's depth grows
/// monotonically from (1 − growth) to all of its target, ±10 % from the style's by the note's own
/// variety, and its rate is the style's, rising by the quickening over the last 0.4 s. Measured
/// (the first and last three cycles; drift off, so the rate is 6 Hz ±4 % by the slow wobble):
///
/// | style | depth asked (c) | extent first → last (c) | mean rate (Hz, want) | last cycle's quickening |
/// |---|---|---|---|---|
/// | classical | 70.3 | 56.7 → 69.9 | 5.79 (5.82) | +9.0 % |
/// | choral | 32.5 | 29.3 → 32.4 | 5.67 (5.70) | +3.3 % |
/// | pop | 43.3 | 30.8 → 42.9 | 5.49 (5.52) | |
/// | kayo | 54.1 | 35.4 → 50.2 | 5.37 (5.40) | |
/// | enka | 81.2 | 43.6 → 76.7 | 5.12 (5.10) | |
#[test]
fn each_style_shapes_its_vibrato_over_the_note() {
    let hz = midi_to_hz(A3);
    let notes = held_note(A3, 4.0);
    for style in ["classical", "choral", "pop", "kayo", "enka"] {
        let s = style_vibrato(style);
        let o = opts(style, 50.0, 1.0);
        let (p, tr) = sing(&notes, &o, None);
        let (a, b) = vowel(&p, 0);
        // the plan: monotone growth, the target within the note's variety
        let ts: Vec<f64> = (0..400).map(|i| a + (b - a) * i as f64 / 400.0).collect();
        let d: Vec<f64> = ts.iter().map(|t| asked(&p, *t).0).collect();
        let top = d.iter().cloned().fold(0.0, f64::max);
        let target = 50.0 * s.depth;
        assert!((top / target - 1.0).abs() < 0.11, "{style}: depth {top:.1} for {target:.1}");
        let bloom = ts.iter().zip(&d).position(|(_, x)| *x >= (1.0 - s.growth) * top * 0.97).unwrap();
        assert!(d[bloom..].windows(2).all(|w| w[1] >= w[0] - 1e-9), "{style}: the depth falls after the bloom");
        assert!((d[bloom] / top - (1.0 - s.growth)).abs() < 0.04, "{style}: starts at {:.2} of its depth", d[bloom] / top);
        // where the wave is fully there (the bloom's end: kayo and enka hold it back)
        let full = p.gestures.iter().filter(|g| g.targets.get(ControlKey::VIBRATO).is_some_and(|x| x > 0.0)).map(|g| g.t0).fold(f64::MAX, f64::min);
        let mid_rate = asked(&p, 0.5 * (full + b - 0.4)).1;
        let end_rate = asked(&p, b - 0.01).1;
        assert!((mid_rate - s.rate).abs() < 1e-9, "{style}: rate ×{mid_rate}");
        assert!((end_rate / mid_rate - (1.0 + s.quicken)).abs() < 0.01, "{style}: rate at the end ×{end_rate}");
        // the sound
        let c = cycles(&tr, hz, full, b - 0.02);
        let n = 3;
        let first = &c[..n];
        let last = &c[c.len() - n..];
        let (e0, e1) = (mean(first.iter().map(|x| x.ext)), mean(last.iter().map(|x| x.ext)));
        let (r0, r1) = (mean(first.iter().map(|x| x.rate)), mean(last.iter().map(|x| x.rate)));
        let rmid = mean(c.iter().filter(|x| x.t < b - 0.6).map(|x| x.rate));
        println!("{style}: extent {e0:.1} → {e1:.1} c (depth {top:.1}), rate {r0:.2} → {r1:.2} Hz (mean before the end {rmid:.2}, want {:.2})", 6.0 * s.rate);
        assert!((rmid / (6.0 * s.rate) - 1.0).abs() < 0.03, "{style}: rate {rmid:.2} Hz");
        assert!((e1 / top - 1.0).abs() < 0.12, "{style}: extent at the end {e1:.1} for {top:.1}");
        if s.growth > 0.0 {
            assert!(e0 < e1 * (1.0 - 0.5 * s.growth), "{style}: no growth ({e0:.1} → {e1:.1})");
        }
        if s.quicken > 0.0 {
            // against the same plan without the quickening (the same slow wobble of the rate, which
            // is ±4 % on its own): the last two cycles faster by about half of it
            let mut flat = p.clone();
            for g in flat.gestures.iter_mut().filter(|g| g.targets.has(ControlKey::VIBRATO_RATE)) {
                g.targets.set(ControlKey::VIBRATO_RATE, s.rate);
            }
            let mut v = voice(hz, None);
            v.schedule(&flat.gestures);
            let tf = run(&mut v, flat.end + 0.3);
            // the cycles up to the vowel's end (the wave fades over 0.06 s after it)
            let (cq, cf) = (cycles(&tr, hz, b - 1.0, b + 0.05), cycles(&tf, hz, b - 1.0, b + 0.05));
            let last = |c: &[Cycle]| c.last().unwrap().rate;
            let q = last(&cq) / last(&cf) - 1.0;
            println!("{style}: the last cycle {:.2} Hz at {:.2} s before the vowel's end, without the quickening {:.2} (+{:.1} %)", last(&cq), b - cq.last().unwrap().t, last(&cf), 100.0 * q);
            assert!(q > 0.4 * s.quicken && q < s.quicken, "{style}: quickened by {:.1} %", 100.0 * q);
        }
    }
}

/// Consecutive long notes start their wave at different times and depths (shape 1), and shape 0 is
/// today's plan.
#[test]
fn consecutive_notes_differ_and_shape_zero_is_todays() {
    let notes: Vec<SungNote> = [57.0, 57.0, 59.0, 57.0].iter().enumerate().map(|(i, m)| SungNote { midi: *m, beats: 2.0, syl: la("l", "a", i == 3) }).collect();
    let p = plan_song(&notes, &opts("speech", 40.0, 1.0));
    let vib: Vec<&Gesture> = p.gestures.iter().filter(|g| g.targets.has(ControlKey::VIBRATO)).collect();
    assert_eq!(vib.len(), 4);
    let starts: Vec<f64> = vib.iter().zip(0..).map(|(g, k)| g.t0 - g.ramp_in - vowel(&p, k).0).collect();
    let depths: Vec<f64> = vib.iter().map(|g| g.targets.get(ControlKey::VIBRATO).unwrap()).collect();
    println!("onsets after the vowel {starts:?}, depths {depths:?}");
    for w in starts.windows(2) {
        assert!((w[0] - w[1]).abs() > 1e-3, "{starts:?}");
    }
    for w in depths.windows(2) {
        assert!((w[0] - w[1]).abs() > 1e-3, "{depths:?}");
    }
    assert!(depths.iter().all(|d| (d / 40.0 - 1.0).abs() <= 0.1 + 1e-9));
    assert!(starts.iter().all(|s| (s - (0.22 - 0.3)).abs() <= 0.022 + 1e-9));
    // the same notes at shape 0 are the plan as it was
    let o = opts("classical", 40.0, 0.0);
    assert_eq!(printed(&plan_song(&notes, &o)), printed(&plan_song(&notes, &SongOptions { vibrato_shape: 0.0, ..o.clone() })));
    // and live notes take the style's depth and rate (no growth, no quickening)
    let on = plan_note_on(&notes[0].syl, 57.0, &NoteOnOptions { body: "male".into(), vibrato: 40.0, tag: 2.0, style: "enka".into(), vibrato_shape: 1.0, ..Default::default() });
    let d = on.iter().find_map(|g| g.targets.get(ControlKey::VIBRATO)).unwrap();
    let r = on.iter().find_map(|g| g.targets.get(ControlKey::VIBRATO_RATE)).unwrap();
    assert!((d - 60.0).abs() < 1e-9 && (r - 0.85).abs() < 1e-9, "live enka: {d} cents, ×{r}");
}

// ---- 5. the ornaments make room

fn tune() -> Vec<SungNote> {
    // a long note turning down to the next (kobushi), and a long last note (fall)
    vec![SungNote { midi: 57.0, beats: 1.0, syl: la("l", "ɑ", false) }, SungNote { midi: 57.0, beats: 2.0, syl: la("l", "ɑ", false) }, SungNote { midi: 55.0, beats: 1.0, syl: la("l", "ɑ", false) }, SungNote { midi: 57.0, beats: 2.5, syl: la("l", "ɑ", true) }]
}

fn ornament_opts(vibrato: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, vibrato, kobushi: Some(1.0), fall: Some(1.0), ..Default::default() }
}

/// With a kobushi and a fall, the vibrato fades out before the turn and the drop begin: the f0
/// there is the vibrato-off render's within 1.2 cents (measured 0.48 from the turn's start, 0.00 from
/// the drop's; the vibrato used to add its ±35 cents), while earlier in the same vowels the wave is
/// there (34.6 cents off the vibrato-off render).
#[test]
fn the_vibrato_makes_room_for_the_kobushi_and_the_fall() {
    let notes = tune();
    let (p, with) = sing(&notes, &ornament_opts(35.0), None);
    let (_, without) = sing(&notes, &ornament_opts(0.0), None);
    let cut = |label: &str, k: usize| -> f64 {
        let g = p.gestures.iter().filter(|g| g.label_str() == label).find(|g| g.t1 >= vowel(&p, k).0 && g.t0 <= vowel(&p, k).1 + 0.01).unwrap();
        g.t0 - g.ramp_in
    };
    for (label, k) in [("kobushi", 1usize), ("fall", 3)] {
        let (a, b) = vowel(&p, k);
        let at = cut(label, k);
        let diff = |lo: f64, hi: f64| with.t.iter().zip(&with.f0).zip(&without.f0).filter(|((t, _), _)| (lo..hi).contains(*t)).map(|((_, x), y)| cents(*x, *y).abs()).fold(0.0, f64::max);
        let during = diff(at, b);
        let before = diff(a + 0.3, at - VIBRATO_FADE - 0.02);
        println!("{label}: begins {:.3} s before the vowel's end; f0 against vibrato off: {during:.2} c from there, {before:.1} c before the fade", b - at);
        assert!(during < 1.2, "{label}: the vibrato runs into it ({during:.2} c)");
        assert!(before > 25.0, "{label}: no vibrato before it ({before:.1} c)");
    }
}

/// A shakuri's slide has arrived before the vibrato begins, in a style that does not hold it back.
#[test]
fn the_vibrato_waits_for_the_shakuri() {
    let notes = tune();
    let p = plan_song(&notes, &SongOptions { shakuri: Some(1.0), ..opts("classical", 35.0, 0.0) });
    let slide = p.gestures.iter().filter(|g| g.label_str() == "shakuri").map(|g| g.t1 + g.ramp_out).fold(0.0, f64::max);
    let (a, b) = vowel(&p, 0);
    let first = p.gestures.iter().filter(|g| g.targets.has(ControlKey::VIBRATO) && g.t1 > a && g.t0 < b).map(|g| g.t0 - g.ramp_in).fold(f64::MAX, f64::min);
    assert!(first >= slide - 1e-9, "the vibrato starts at {first:.3}, the slide arrives at {slide:.3}");
}

// ---- 6. robustness

fn session(block: usize) -> Vec<f32> {
    let notes = tune();
    let p = plan_song(&notes, &SongOptions { style: "enka".into(), vibrato_shape: 1.0, ..ornament_opts(50.0) });
    let mut v = voice(midi_to_hz(57.0), Some(1.0));
    v.schedule(&p.gestures);
    let mut out = vec![0.0f32; ((p.end + 0.3) * FS) as usize];
    for c in out.chunks_mut(block) {
        v.render(c);
    }
    out
}

#[test]
fn the_pulse_does_not_depend_on_the_block_size() {
    let reference = session(128);
    assert!(reference.iter().all(|x| x.is_finite()));
    for block in [1usize, 77, 4096] {
        assert!(session(block) == reference, "block {block} changed the sound");
    }
}

#[test]
fn the_pulse_leaves_no_denormals_and_does_not_allocate() {
    let mut e = Engine::new(FS);
    e.set_source(&SourcePatch { vibrato_pulse: Some(1.0), ..Default::default() });
    let mut s = Singer::new();
    s.body = BodyMix::MALE;
    s.vibrato = 50.0 * 1.5;
    s.vibrato_rate = 0.85;
    let mut buf = vec![0.0f32; 512];
    let mut t = VoiceTelemetry::default();
    e.render(&mut buf);
    e.telemetry(&mut t);
    let before = allocs();
    for k in 0..8u8 {
        s.note_on(&mut e, 50 + k, 96.0);
        for _ in 0..60 {
            e.render(&mut buf);
        }
        e.telemetry(&mut t);
        s.note_on(&mut e, 52 + k, 96.0);
        for _ in 0..30 {
            e.render(&mut buf);
        }
        s.note_off(&mut e, 50 + k);
        s.note_off(&mut e, 52 + k);
        for _ in 0..20 {
            e.render(&mut buf);
        }
    }
    assert_eq!(allocs() - before, 0, "singing with the pulse and a rate allocated");
    // silence after it: nothing left denormal
    for _ in 0..(4.0 * FS / 512.0) as usize {
        e.render(&mut buf);
    }
    assert_eq!(e.denormal_states(), 0);
}

#[test]
fn a_scored_bass_note_feels_the_vibrato_pulse_only_through_the_air() {
    // At 110 Hz and 16 cm H2O, turning the pulse into another pitch
    // command used to add about 18 cents to the intended vibrato.
    let bass = |pulse| {
        let mut v = HumanVoice::new(FS, BODY_MALE, 2);
        v.set_articulation(&chimera::phonetics::planner::vowel_artic("a", BodyMix::MALE).unwrap(), None);
        v.set_source(&SourcePatch {
            f0: Some(110.0),
            pressure: Some(16.0),
            natural: Some(1.0),
            tissue: Some(1.0),
            vibrato_pulse: Some(pulse),
            vibrato_rate: Some(5.5),
            drift: Some(0.0),
            roughness: Some(0.0),
            ..SourcePatch::NONE
        });
        v.set_gate(1.0);
        let targets = Targets::default().with(ControlKey::VIBRATO, 40.0).with(ControlKey::F0, 110.0);
        v.schedule(&[Gesture::new(0.0, 1.56, 0.0, 0.02, 4.0, targets)]);
        v
    };
    let (mut plain, mut pulsed) = (bass(0.0), bass(1.0));
    let (mut a, mut b) = (VoiceTelemetry::default(), VoiceTelemetry::default());
    let (mut air, mut motor, mut observed) = (0.0_f64, 0.0_f64, 0.0_f64);
    for i in 0..(1.5 * FS) as usize / HOP {
        plain.render(&mut [0.0; HOP]);
        pulsed.render(&mut [0.0; HOP]);
        if i * HOP >= (0.35 * FS) as usize {
            plain.telemetry(&mut a);
            pulsed.telemetry(&mut b);
            assert!((96.0..124.0).contains(&a.f0) && (96.0..124.0).contains(&b.f0));
            air = air.max((a.p_lung - b.p_lung).abs());
            observed = observed.max((a.f0 - b.f0).abs());
            motor = motor.max((plain.glottis.params.f0 - pulsed.glottis.params.f0).abs());
        }
    }
    assert!(air > 0.4 && observed > 0.1, "pressure {air} cm H2O, observed {observed} Hz");
    assert!(motor < 1e-9, "the pressure pulse leaked {motor} Hz into the motor target");
}
