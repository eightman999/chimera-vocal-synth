//! Breath support: with `SongOptions::support` above 0 a phrase's flat breath becomes a chain of
//! crossfading BREATH knots (a phrase arch plus a pitch term). At 0 the plan is what it was; with
//! it the pressure never lets go inside the phrase, has no steps, and keeps the old onset and release.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::{ControlKey, Gesture, GestureScore};
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

const FS: f64 = 48000.0;

fn syl() -> Syllable {
    Syllable { text: "la".into(), onset: vec![Segment::new("l")], nucleus: Segment::new("ɑ"), word_end: true, ..Default::default() }
}

fn note(midi: f64, beats: f64, end: bool) -> SungNote {
    SungNote { midi, beats, syl: Syllable { phrase_end: end, ..syl() } }
}

/// ~4 s at 60 bpm: a leap of 7 semitones, a 2.5-beat note and a short one
fn phrase() -> Vec<SungNote> {
    vec![note(57.0, 0.5, false), note(64.0, 1.0, false), note(62.0, 2.5, true)]
}

fn plan(notes: &[SungNote], support: f64) -> Plan {
    plan_song(notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, support, ..Default::default() })
}

fn breaths(p: &Plan) -> Vec<&Gesture> {
    p.gestures.iter().filter(|g| g.label_str() == "breath").collect()
}

fn span(gs: &[&Gesture]) -> (f64, f64) {
    (gs.iter().map(|g| g.t0).fold(f64::MAX, f64::min), gs.iter().map(|g| g.t1).fold(f64::MIN, f64::max))
}

fn score(p: &Plan) -> GestureScore {
    let mut s = GestureScore::new();
    s.add_all(&p.gestures);
    s
}

fn value(s: &GestureScore, t: f64) -> f64 {
    s.blend(ControlKey::BREATH, t).value
}

#[test]
fn support_zero_leaves_the_plan_as_it_was() {
    let notes = phrase();
    let plain = plan_song(&notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, ..Default::default() });
    let zero = plan(&notes, 0.0);
    // (unset targets are NaN, which never compares equal: compare the printed gestures)
    assert_eq!(format!("{:?}", plain.gestures), format!("{:?}", zero.gestures));
    let b = breaths(&zero);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].targets.get(ControlKey::BREATH), Some(1.0));
    assert_eq!(format!("{:?}", plan(&notes, f64::NAN).gestures), format!("{:?}", plain.gestures));
}

#[test]
fn the_pressure_arches_without_letting_go_or_stepping() {
    let p = plan(&phrase(), 1.0);
    let b = breaths(&p);
    assert!(b.len() > 4);
    let (a, z) = span(&b);
    assert!(z - a > 3.0, "a phrase of about 4 s: {}", z - a);
    let s = score(&p);
    let (mut prev, mut biggest) = (value(&s, a), 0.0f64);
    let mut t = a;
    while t <= z {
        let w = s.blend(ControlKey::BREATH, t);
        assert!((w.weight - 1.0).abs() < 1e-9, "the breath lets go at {t}: weight {}", w.weight);
        assert!((0.75..=1.25).contains(&w.value), "value {} at {t}", w.value);
        biggest = biggest.max((w.value - prev).abs());
        prev = w.value;
        t += 0.002;
    }
    assert!(biggest < 0.005, "a step of {biggest}");
    let at = |u: f64| value(&s, a + u * (z - a));
    assert!(at(0.6) > at(0.0) && at(0.6) > at(1.0), "{} vs {} and {}", at(0.6), at(0.0), at(1.0));
}

#[test]
fn onset_and_release_keep_their_timing() {
    let notes = phrase();
    let old = plan(&notes, 0.0);
    let old = *breaths(&old)[0];
    let p = plan(&notes, 1.0);
    let b = breaths(&p);
    let first = b.iter().map(|g| g.t0 - g.ramp_in).fold(f64::MAX, f64::min);
    let last = b.iter().map(|g| g.end()).fold(f64::MIN, f64::max);
    assert!((first - (old.t0 - old.ramp_in)).abs() < 1e-9);
    assert!((last - old.end()).abs() < 1e-9);
}

#[test]
fn each_phrase_gets_its_own_chain() {
    let mut notes = phrase();
    notes.extend([note(60.0, 1.0, false), note(65.0, 2.0, true)]);
    let zero = plan(&notes, 0.0);
    let p = plan(&notes, 1.0);
    let onsets = |p: &Plan| breaths(p).iter().filter(|g| g.ramp_in == 0.04).count();
    assert_eq!(onsets(&zero), 2);
    assert_eq!(onsets(&p), 2, "one onset per phrase");
    let (a, z) = span(&breaths(&zero));
    let (c, d) = span(&breaths(&p));
    assert!((a - c).abs() < 1e-9 && (z - d).abs() < 1e-9);
    // the second chain starts where the second old breath did
    let second = breaths(&zero)[1];
    assert!(breaths(&p).iter().any(|g| (g.t0 - second.t0).abs() < 1e-9));
}

fn two_halves(second: f64) -> Vec<SungNote> {
    vec![note(57.0, 2.0, false), note(second, 2.0, true)]
}

#[test]
fn a_higher_second_half_takes_more_pressure() {
    let level = |notes: &[SungNote]| {
        let p = plan(notes, 1.0);
        let (a, z) = span(&breaths(&p));
        value(&score(&p), a + 0.75 * (z - a))
    };
    let flat = level(&two_halves(57.0));
    let octave = level(&two_halves(69.0));
    assert!(octave > flat, "{octave} against {flat}");
}

#[test]
fn the_voice_holds_through_the_lowered_end_pressure() {
    let p = plan(&phrase(), 1.0);
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch::f0(220.0));
    v.schedule(&p.gestures);
    let mut x = vec![0.0f32; (FS * (p.end + 0.3)) as usize];
    for chunk in x.chunks_mut(128) {
        v.render(chunk);
    }
    assert!(x.iter().all(|s| s.is_finite()));
    // the middle of the last note's vowel: it starts at 0.5 + 1.5 s and lasts 2.5 s
    let (a, b) = ((3.0 * FS) as usize, (4.0 * FS) as usize);
    let rms = (x[a..b].iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / (b - a) as f64).sqrt();
    assert!(rms > 0.01, "the voice drops out: rms {rms}");
}

/// a held /ɑ/ of 4 s, with the output turned down so the limiter (which holds an open vowel at its
/// ceiling whatever the pressure) is out of the way
fn held(support: f64) -> Vec<f32> {
    let syl = Syllable { text: "a".into(), nucleus: Segment::new("ɑ"), word_end: true, phrase_end: true, ..Default::default() };
    let p = plan(&[SungNote { midi: 57.0, beats: 4.0, syl }], support);
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch::f0(220.0));
    v.output_gain *= 0.125;
    v.schedule(&p.gestures);
    let mut x = vec![0.0f32; (FS * (p.end + 0.3)) as usize];
    for chunk in x.chunks_mut(128) {
        v.render(chunk);
    }
    x
}

#[test]
fn the_level_follows_the_arch_when_the_limiter_is_out_of_the_way() {
    let (flat, arched) = (held(0.0), held(1.0));
    // level of `arched` over `flat` (dB) in the quarter second from t
    let over = |t: f64| {
        let (a, b) = ((t * FS) as usize, ((t + 0.25) * FS) as usize);
        let power = |x: &[f32]| x[a..b].iter().map(|s| (*s as f64).powi(2)).sum::<f64>();
        10.0 * (power(&arched) / power(&flat)).log10()
    };
    // the note sounds from 0.5 to about 4.4 s: quieter at its start, louder at the apex (60 % in),
    // quietest at its end. Measured: -0.6, +0.9 and -1.7 dB.
    let (start, apex, end) = (over(0.75), over(2.75), over(4.0));
    assert!(start < -0.3 && apex > 0.5 && end < -1.0, "start {start}, apex {apex}, end {end} dB");
}

// ---- metrical accent ----

fn plan_with(notes: &[SungNote], support: f64, meter: f64, bar_pos: f64, accent: f64) -> Plan {
    plan_song(notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, support, meter, bar_pos, accent, ..Default::default() })
}

/// `n` quarter notes "la" on one pitch at 60 bpm, the last ending the phrase
fn quarters(n: usize) -> Vec<SungNote> {
    (0..n).map(|k| note(57.0, 1.0, k + 1 == n)).collect()
}

fn vowel_starts(p: &Plan) -> Vec<f64> {
    p.segments.iter().filter(|s| s.ipa == "ɑ").map(|s| s.t0).collect()
}

#[test]
fn accent_needs_both_a_meter_and_an_amount() {
    let notes = phrase();
    let plain = format!("{:?}", plan(&notes, 0.0).gestures);
    assert_eq!(format!("{:?}", plan_with(&notes, 0.0, 0.0, 0.0, 1.0).gestures), plain);
    assert_eq!(format!("{:?}", plan_with(&notes, 0.0, 4.0, 0.0, 0.0).gestures), plain);
    assert_eq!(format!("{:?}", plan_with(&notes, 0.0, 4.0, 0.0, f64::NAN).gestures), plain);
    assert_eq!(format!("{:?}", plan_with(&notes, 1.0, 4.0, 0.0, 0.0).gestures), format!("{:?}", plan(&notes, 1.0).gestures));
}

/// BREATH at each note's vowel start, and 0.3 s after it, for a phrase of `n` quarter notes
fn accent_levels(n: usize, meter: f64, bar_pos: f64) -> (Vec<f64>, Vec<f64>, Plan) {
    let p = plan_with(&quarters(n), 0.0, meter, bar_pos, 1.0);
    let s = score(&p);
    let vs = vowel_starts(&p);
    assert_eq!(vs.len(), n);
    let at: Vec<f64> = vs.iter().map(|&t| value(&s, t)).collect();
    let after: Vec<f64> = vs.iter().map(|&t| value(&s, t + 0.3)).collect();
    (at, after, p)
}

/// the notes (1-based) whose level at the vowel start is near `level`
fn near(at: &[f64], level: f64) -> Vec<usize> {
    at.iter().enumerate().filter(|(_, v)| (**v - level).abs() < 0.01).map(|(k, _)| k + 1).collect()
}

#[test]
fn four_four_puts_the_accent_on_beats_one_and_three() {
    let (at, after, p) = accent_levels(8, 4.0, 0.0);
    assert_eq!(near(&at, 1.12), vec![1, 5], "{at:?}");
    assert_eq!(near(&at, 1.06), vec![3, 7], "{at:?}");
    assert_eq!(near(&at, 1.0), vec![2, 4, 6, 8], "{at:?}");
    for k in [0, 4] {
        assert!((after[k] - 1.0).abs() < 0.01, "0.3 s after note {}: {}", k + 1, after[k]);
    }
    let s = score(&p);
    let b = breaths(&p);
    let (a, z) = span(&b);
    let (mut prev, mut biggest, mut t) = (value(&s, a), 0.0f64, a);
    while t <= z {
        let w = s.blend(ControlKey::BREATH, t);
        assert!((w.weight - 1.0).abs() < 1e-9, "the breath lets go at {t}");
        biggest = biggest.max((w.value - prev).abs());
        prev = w.value;
        t += 0.002;
    }
    assert!(biggest < 0.012, "a step of {biggest}");
}

#[test]
fn the_bar_position_moves_the_strong_beats() {
    let (at, _, _) = accent_levels(8, 4.0, 1.0);
    assert_eq!(near(&at, 1.12), vec![4, 8], "{at:?}");
    assert_eq!(near(&at, 1.06), vec![2, 6], "{at:?}");
    assert!((at[0] - 1.0).abs() < 0.01, "note 1: {}", at[0]);
}

#[test]
fn three_four_has_only_the_downbeat() {
    let (at, _, _) = accent_levels(6, 3.0, 0.0);
    assert_eq!(near(&at, 1.12), vec![1, 4], "{at:?}");
    assert_eq!(near(&at, 1.0), vec![2, 3, 5, 6], "{at:?}");
}

#[test]
fn the_bar_carries_across_phrases_in_one_call() {
    let mut notes = vec![note(57.0, 1.0, false), note(57.0, 1.0, false), note(57.0, 1.0, true)];
    notes.extend((0..5).map(|k| note(57.0, 1.0, k == 4)));
    let p = plan_with(&notes, 0.0, 4.0, 0.0, 1.0);
    let s = score(&p);
    let at: Vec<f64> = vowel_starts(&p).iter().map(|&t| value(&s, t)).collect();
    assert_eq!(at.len(), 8);
    assert_eq!(near(&at, 1.12), vec![1, 5], "{at:?}");
    assert_eq!(near(&at, 1.06), vec![3, 7], "{at:?}");
}

#[test]
fn a_strong_beat_is_louder_when_the_limiter_is_out_of_the_way() {
    let render = |accent: f64| {
        let p = plan_with(&quarters(8), 0.0, 4.0, 0.0, accent);
        let mut v = HumanVoice::new(FS, BODY_MALE, 2);
        v.set_source(&SourcePatch::f0(220.0));
        v.output_gain *= 0.125;
        v.schedule(&p.gestures);
        let mut x = vec![0.0f32; (FS * (p.end + 0.3)) as usize];
        for chunk in x.chunks_mut(128) {
            v.render(chunk);
        }
        (x, vowel_starts(&p))
    };
    let (flat, vs) = render(0.0);
    let (accented, _) = render(1.0);
    let over = |t: f64| {
        let (a, b) = ((t * FS) as usize, ((t + 0.15) * FS) as usize);
        let power = |x: &[f32]| x[a..b].iter().map(|s| (*s as f64).powi(2)).sum::<f64>();
        10.0 * (power(&accented) / power(&flat)).log10()
    };
    let mean = |ks: &[usize]| ks.iter().map(|&k| over(vs[k - 1])).sum::<f64>() / ks.len() as f64;
    let (strong, medium, light) = (mean(&[1, 5]), mean(&[3, 7]), mean(&[2, 4, 6, 8]));
    // Measured (accent 1 over 0, 0.15 s after each vowel start): strong +1.01 dB, medium +0.56 dB, unaccented 0.00 dB.
    println!("accent 1 over 0: strong {strong:.2} dB, medium {medium:.2} dB, unaccented {light:.2} dB");
    assert!(strong - light >= 0.4, "strong {strong}, unaccented {light} dB");
}

#[test]
fn a_woman_gets_louder_up_the_scale_as_singers_do() {
    // nine women sing the top of a slow scale 14-17 dB louder than an octave below, eleven men 9-10.5 (VocalSet);
    // Solo's was 10 and is 14. This bare voice, with no preset, rises more: 15.7 with the man's pressure, 19.6 with hers
    use chimera::anatomy::human::BODY_FEMALE;
    let rise = |name: &str, body, root: f64| {
        let tune = [0.0, 4.0, 7.0, 12.0, 7.0, 4.0, 0.0];
        let notes: Vec<SungNote> = tune.iter().enumerate().map(|(i, st)| {
            let syl = Syllable { text: "e".into(), nucleus: Segment::new("e"), melisma: (i > 0).then_some(true), phrase_end: i + 1 == tune.len(), ..Default::default() };
            SungNote { midi: root + st, beats: 0.8, syl }
        }).collect();
        let p = plan_song(&notes, &SongOptions { body: name.into(), bpm: 60.0, t0: 0.5, support: 0.85, natural: 1.0, ..Default::default() });
        let mut voice = HumanVoice::new(FS, body, 2);
        voice.set_source(&SourcePatch { natural: Some(1.0), ..SourcePatch::f0(220.0) });
        voice.schedule(&p.gestures);
        let mut out = vec![0f32; ((p.end + 0.3) * FS) as usize];
        out.chunks_mut(128).for_each(|b| voice.render(b));
        // the middle of the first note against the middle of the top one
        let level = |k: f64| {
            let i = ((0.5 + (k + 0.3) * 0.8) * FS) as usize;
            let w = &out[i..i + (0.4 * FS) as usize];
            10.0 * (w.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / w.len() as f64).log10()
        };
        level(3.0) - level(0.0)
    };
    let (her, him) = (rise("female", BODY_FEMALE, 60.0), rise("male", BODY_MALE, 48.0));
    println!("an octave up: her {her:+.1} dB, him {him:+.1}");
    assert!((17.5..22.0).contains(&her), "her {her:+.1} dB");
    assert!((4.0..16.0).contains(&him), "him {him:+.1} dB");
}
