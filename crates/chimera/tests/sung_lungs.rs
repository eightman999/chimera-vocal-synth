//! The lungs (`VoiceSource::lungs`, `lung_support`) and the catch breath
//! (`SongOptions::catch_breath`). Off by default, and then the plans and the sound are what they
//! were. With the lungs on a voice spends real air: a held note runs out (the pressure holds to the
//! knee, then the voice fades and stops once), a pause in the breath refills it, and a song with
//! catch breaths between its phrases is sustainable.
use chimera::anatomy::human::{ArticKey, ArticPatch, BODY_MALE, BodyName};
use chimera::control::score::ControlKey;
use chimera::engine::Engine;
use chimera::phonetics::beatbox::BeatStep;
use chimera::phonetics::sing::{CATCH_BREATH_GAP, SongOptions, SungNote, plan_song};
use chimera::phonetics::syllables::lyrics_to_syllables;
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, LUNG_FULL, LUNG_KNEE, LUNG_VC, SourcePatch, VoiceTelemetry};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const FS: f64 = 48000.0;
/// telemetry every 768 samples (16 ms), the live app's cadence
const HOP: usize = 768;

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

/// The CLI's sung voice (`render notes`): male, pressure 9, tension 0.55, with the limiter out of
/// the way (it is an AGC otherwise).
fn voice(f0: f64, lungs: Option<f64>, support: Option<f64>) -> HumanVoice {
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { f0: Some(f0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), lungs, lung_support: support, ..Default::default() });
    v.output_gain *= 0.125;
    v
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    t: f64,
    v: f64,
    p: f64,
    voicing: f64,
    rms: f64,
    gate: f64,
    flow: f64,
}

/// Render `seconds`, a telemetry frame every [`HOP`] samples (the state at its end, the RMS over the hop).
fn run(v: &mut HumanVoice, seconds: f64) -> (Vec<f32>, Vec<Frame>) {
    let n = (seconds * FS) as usize / HOP;
    let mut out = vec![0f32; n * HOP];
    let mut t = VoiceTelemetry::default();
    let mut frames = Vec::with_capacity(n);
    for (i, chunk) in out.chunks_mut(HOP).enumerate() {
        v.render(chunk);
        v.telemetry(&mut t);
        frames.push(Frame { t: ((i + 1) * HOP) as f64 / FS, v: t.lung_volume, p: t.p_lung, voicing: t.voicing, rms: t.out_rms, gate: t.gate, flow: t.flow[0] as f64 });
    }
    (out, frames)
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn la(phrase_end: bool) -> Syllable {
    Syllable { text: "la".into(), onset: vec![Segment::new("l")], nucleus: Segment::new("ɑ"), word_end: true, phrase_end, ..Default::default() }
}

/// さくら as `out/phase0/final-sakura-classical.json` sings it: 50 notes at 112 bpm, no rests,
/// seven phrases (ending at the commas).
fn sakura() -> Vec<SungNote> {
    const NOTES: [(f64, f64); 50] = [
        (57., 1.), (57., 1.), (59., 2.), (57., 1.), (57., 1.), (59., 2.), (57., 1.), (59., 1.), (60., 1.), (59., 1.), (57., 1.), (59., 0.5), (57., 0.5), (53., 2.),
        (52., 1.), (48., 1.), (52., 1.), (53., 1.), (52., 1.), (52., 0.5), (48., 0.5), (47., 2.), (57., 1.), (59., 1.), (60., 1.), (59., 1.), (57., 1.), (59., 0.5),
        (57., 0.5), (53., 2.), (52., 1.), (48., 1.), (52., 1.), (53., 1.), (52., 1.), (52., 0.5), (48., 0.5), (47., 2.), (57., 1.), (57., 1.), (59., 2.), (57., 1.),
        (57., 1.), (59., 2.), (52., 1.), (53., 1.), (59., 0.5), (57., 0.5), (53., 1.), (52., 2.),
    ];
    let none = |_: &str, _: bool| Vec::<Segment>::new();
    let syl = lyrics_to_syllables("さくら さくら、やよいの そらーわ、みわたす かぎーり、かすみか くもーか、においぞ いずーる、いざや いざや、みにゆー かん。", &none);
    assert_eq!(syl.len(), NOTES.len());
    NOTES.iter().zip(syl).map(|(&(midi, beats), syl)| SungNote { midi, beats, syl }).collect()
}

/// The CLI's options for the sakura renders (`render notes`, classical).
fn sakura_options(catch_breath: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 112.0, t0: 0.3, vibrato: 35.0, support: 1.0, openness: 1.0, meter: 4.0, accent: 0.5, style: "classical".into(), catch_breath, ..Default::default() }
}

/// Where the BREATH key has no gesture at all (its weight is 0, so the voice's gate goal is 0):
/// the gaps between the unions of the breath gestures' spans, ramps included.
fn breath_gaps(p: &Plan) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = p.gestures.iter().filter(|g| g.targets.get(ControlKey::BREATH).is_some()).map(|g| (g.t0 - g.ramp_in, g.t1 + g.ramp_out)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut end = spans[0].1;
    for &(a, b) in &spans[1..] {
        if a > end {
            gaps.push((end, a));
        }
        end = end.max(b);
    }
    gaps
}

fn printed(p: &Plan) -> String {
    format!("{:?}{:?}{}", p.gestures, p.segments, p.end)
}

// ---- 1. off by default

/// Defaults change nothing: a plan with `catch_breath` 0 (or NaN, or negative) is the plan without
/// it, and a voice with `lungs` 0 sounds sample for sample like one never told about lungs, whatever
/// `lung_support` says, and reports full lungs. (The goldens, unblessed, check the rest.)
#[test]
fn defaults_leave_the_plan_and_the_sound_as_they_were() {
    let notes = sakura();
    let plain = plan_song(&notes, &sakura_options(0.0));
    for c in [f64::NAN, -1.0] {
        assert_eq!(printed(&plan_song(&notes, &sakura_options(c))), printed(&plain));
    }
    // a host that doesn't know the option (the wire without "catchBreath")
    let json = serde_json::json!({ "body": "male", "bpm": 112.0, "t0": 0.3, "vibrato": 35.0, "support": 1.0, "openness": 1.0, "meter": 4.0, "accent": 0.5, "style": "classical" });
    let wire: SongOptions = serde_json::from_value(json).unwrap();
    assert_eq!(wire.catch_breath, 0.0);
    // a voice: never told, told 0 with full support, told a NaN
    let short: Vec<SungNote> = notes[..6].to_vec();
    let p = plan_song(&short, &sakura_options(0.0));
    let render = |patch: Option<(f64, f64)>| {
        let mut v = voice(220.0, None, None);
        if let Some((lungs, support)) = patch {
            v.set_source(&SourcePatch { lungs: Some(lungs), lung_support: Some(support), ..Default::default() });
        }
        v.schedule(&p.gestures);
        run(&mut v, 4.5)
    };
    let (reference, frames) = render(None);
    assert!(frames.iter().all(|f| f.v == 1.0), "lung volume with the lungs off");
    for patch in [(0.0, 1.0), (f64::NAN, 0.0), (-1.0, 0.5)] {
        let (got, _) = render(Some(patch));
        assert!(got == reference, "lungs {patch:?} changed the sound");
    }
}

// ---- 2. a held note far longer than the air lasts

/// A 40 s /ɑ/ on A3, male, lungs 1, full support, flat breath. Measured: the air goes at the rate
/// the flow says (1457 cm³ spent from 2 to 12 s, 1456 cm³ flowed); the pressure holds at 9.0 cmH₂O
/// to the knee at 20.1 s, then falls smoothly (never rises) and the level with it: −7 dB over the
/// next 5.5 s, then fast; the voice turns off once, at 30.2 s (voicing under 0.3; on is over 0.5),
/// and never comes back.
#[test]
fn a_note_held_past_the_air_fades_and_stops_once() {
    let mut v = voice(220.0, Some(1.0), Some(1.0));
    let held = SungNote { midi: 57.0, beats: 40.0, syl: Syllable { onset: vec![], ..la(true) } };
    let p = plan_song(&[held], &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.3, vibrato: 35.0, ..Default::default() });
    v.schedule(&p.gestures);
    let (_, f) = run(&mut v, 40.0);
    let at = |t: f64| f[((t * FS) as usize / HOP).min(f.len() - 1)];
    // the air goes as the flow says (the pharynx's mean flow is the lungs' while the folds vibrate)
    let (a, b) = (at(2.0), at(12.0));
    let spent = (a.v - b.v) * LUNG_VC;
    let flowed: f64 = f.iter().filter(|x| x.t > a.t && x.t <= b.t).map(|x| x.flow * HOP as f64 / FS).sum();
    println!("2-12 s: spent {spent:.0} cm³, flowed {flowed:.0} cm³");
    assert!((spent / flowed - 1.0).abs() < 0.03, "spent {spent:.0} cm³ but {flowed:.0} flowed");
    // the pressure holds to the knee ...
    let knee = f.iter().position(|x| x.v < LUNG_KNEE).expect("the air never ran short");
    println!("knee at {:.2} s", f[knee].t);
    assert!(f[knee].t > 15.0 && f[knee].t < 25.0, "knee at {:.2} s", f[knee].t);
    let onset = f.iter().position(|x| x.voicing > 0.5).unwrap();
    for x in &f[onset + 30..knee] {
        assert!((x.p - 9.0).abs() < 0.05, "pressure {:.2} at {:.2} s, before the knee", x.p, x.t);
    }
    // ... then falls, never rising
    for w in f[knee..].windows(2) {
        assert!(w[1].p <= w[0].p + 1e-9, "the pressure rose at {:.2} s: {:.4} → {:.4}", w[1].t, w[0].p, w[1].p);
    }
    // the voice turns off once, and stays off (voicing on above 0.5, off below 0.3)
    let mut on = false;
    let mut changes = Vec::new();
    for x in &f {
        if !on && x.voicing > 0.5 || on && x.voicing < 0.3 {
            on = !on;
            changes.push((x.t, on));
        }
    }
    println!("voicing changes {changes:?}");
    assert_eq!(changes.len(), 2, "voicing {changes:?}");
    let silent = changes[1].0;
    assert!(silent > f[knee].t + 3.0 && silent < 38.0, "silent at {silent:.2} s (knee {:.2})", f[knee].t);
    // the level falls with the pressure: in half-second windows from a second past the knee it
    // never rises by more than vibrato's ripple
    let win = (0.5 * FS) as usize / HOP;
    let level: Vec<f64> = f[knee + 60..].chunks(win).map(|c| db((c.iter().map(|x| x.rms * x.rms).sum::<f64>() / c.len() as f64).sqrt())).collect();
    println!("level after the knee (0.5 s windows, dB): {:?}", level.iter().map(|x| (x * 10.0).round() / 10.0).collect::<Vec<_>>());
    for w in level.windows(2) {
        assert!(w[1] < w[0] + 1.0, "the level rose after the knee: {level:?}");
    }
    let before = f[onset + 60..knee].iter().map(|x| x.rms * x.rms).sum::<f64>() / (knee - onset - 60) as f64;
    assert!(level.last().unwrap() < &(db(before.sqrt()) - 30.0), "not silent at the end");
}

// ---- 3. the rest before a phrase

/// Two identical 5 s phrases of "la" (60 bpm), planned apart as the CLI does at a rest, with a rest
/// of 0.15, 0.5 or 1.5 s between them. Measured (lungs 1): with lung_support 0 the second phrase
/// starts with v 0.68, 0.78, 0.85 and its onset pressure is 9.99, 10.40, 10.54 cmH₂O (+0.54 from
/// the short rest to the long, +0.85 dB); with lung_support 1 (v 0.70, 0.79, 0.85) it is 9.00
/// after any rest, the level within 0.14 dB.
#[test]
fn a_longer_rest_starts_the_next_phrase_fuller() {
    let phrase: Vec<SungNote> = vec![
        SungNote { midi: 57.0, beats: 1.0, syl: la(false) },
        SungNote { midi: 59.0, beats: 1.0, syl: la(false) },
        SungNote { midi: 60.0, beats: 1.0, syl: la(false) },
        SungNote { midi: 59.0, beats: 2.0, syl: la(true) },
    ];
    let opts = |t0: f64| SongOptions { body: "male".into(), bpm: 60.0, t0, vibrato: 35.0, ..Default::default() };
    // (v at the second phrase's breath, its pressure and level 0.3 s into its first vowel)
    let second = |rest: f64, support: f64| {
        let mut v = voice(220.0, Some(1.0), Some(support));
        let first = plan_song(&phrase, &opts(0.3));
        let t1 = 0.3 + 5.0 + rest;
        let next = plan_song(&phrase, &opts(t1));
        v.schedule(&first.gestures);
        v.schedule(&next.gestures);
        let (out, f) = run(&mut v, t1 + 1.0);
        let at = |t: f64| f[(t * FS) as usize / HOP - 1];
        let breath = t1 - 0.2;
        let s = (t1 * FS) as usize;
        (at(breath).v, at(t1 + 0.3).p, db(rms(&out[s + (0.1 * FS) as usize..s + (0.5 * FS) as usize])))
    };
    let mut loose = Vec::new();
    let mut held = Vec::new();
    for rest in [0.15, 0.5, 1.5] {
        loose.push(second(rest, 0.0));
        held.push(second(rest, 1.0));
    }
    println!("support 0 (v, p, dB): {loose:?}\nsupport 1: {held:?}");
    // fuller after a longer rest
    assert!(loose[0].0 + 0.02 < loose[1].0 && loose[1].0 + 0.02 < loose[2].0, "{loose:?}");
    assert!(loose[2].0 > LUNG_FULL - 0.02, "a 1.5 s rest should give a full breath back: {loose:?}");
    // unsupported, the fuller breath pushes harder and sounds louder ...
    assert!(loose[2].1 - loose[0].1 > 0.3, "{loose:?}");
    assert!(loose[2].2 - loose[0].2 > 0.5, "{loose:?}");
    // ... supported, the pressure is the one asked for
    assert!(held.iter().all(|h| (h.1 - 9.0).abs() < 0.01), "{held:?}");
    assert!((held[2].2 - held[0].2).abs() < 0.25, "{held:?}");
}

// ---- 4. the song

/// Sakura (the classical render's options) with catch breaths: each of the six phrase ends opens
/// a BREATH-free gap of 0.300 s (with catchBreath 0 the breaths overlap but at one boundary, for 15 ms), the next
/// phrase's first vowel starts where it did (0 ms), and with the lungs on the air stays above
/// the knee: measured v at the phrases' breaths 0.844, 0.779, 0.769, 0.731, 0.670, 0.676, 0.685
/// (the deeper breath under 0.6, `LUNG_INHALE_DEEP`, lifts the last three from 0.663-0.667), never
/// under 0.525. (Longer: tests/sung_breath_points.rs sings it four times through.)
#[test]
fn sakura_catches_its_breath_and_lasts() {
    let notes = sakura();
    let plain = plan_song(&notes, &sakura_options(0.0));
    let caught = plan_song(&notes, &sakura_options(1.0));
    // (without catch breaths the breath lets go only at 21.67 s, for 15 ms: no breath)
    assert!(breath_gaps(&plain).iter().all(|(a, b)| b - a < 0.02), "{:?}", breath_gaps(&plain));
    let gaps = breath_gaps(&caught);
    println!("gaps {:?}", gaps.iter().map(|(a, b)| ((a * 1e3).round() / 1e3, ((b - a) * 1e3).round())).collect::<Vec<_>>());
    assert_eq!(gaps.len(), 6, "{gaps:?}");
    assert!(gaps.iter().all(|(a, b)| (b - a - CATCH_BREATH_GAP).abs() < 0.01), "{gaps:?}");
    // the same segments, the phrases' first vowels where they were
    assert_eq!(plain.segments.len(), caught.segments.len());
    let vowel = |s: &&chimera::phonetics::PlannedSegment| s.kind == "vowel";
    for &(_, b) in &gaps {
        let first = |p: &Plan| p.segments.iter().filter(vowel).find(|s| s.t0 > b).unwrap().t0;
        let (x, y) = (first(&plain), first(&caught));
        println!("phrase after {b:.2} s: first vowel {x:.4} → {y:.4} s");
        assert!((x - y).abs() < 0.003, "the phrase after {b:.2} s starts at {y:.3} s, was {x:.3}");
    }
    // the gate really closes in the gaps, and the lungs refill there
    let mut v = voice(220.0, Some(1.0), Some(1.0));
    v.schedule(&caught.gestures);
    let (_, f) = run(&mut v, caught.end + 0.3);
    let at = |t: f64| f[((t * FS) as usize / HOP).min(f.len() - 1)];
    let mut starts = vec![at(0.25).v];
    for &(a, b) in &gaps {
        let closed = f.iter().filter(|x| x.t > a && x.t < b && x.gate < 0.02).count() as f64 * HOP as f64 / FS;
        assert!(closed > 0.2, "the gate closed only {closed:.3} s in the gap at {a:.2} s");
        assert!(at(b).v > at(a).v + 0.08, "no breath taken at {a:.2} s: v {:.3} → {:.3}", at(a).v, at(b).v);
        starts.push(at(b).v);
    }
    let low = f.iter().map(|x| x.v).fold(1.0, f64::min);
    println!("v at the phrases' breaths {starts:.3?}, lowest {low:.3}");
    assert!(low > LUNG_KNEE + 0.15, "v fell to {low:.3}");
    assert!(starts[6] > starts[0] - 0.25, "{starts:?}");
}

// ---- 5. robustness with the lungs on

/// Fast enough to empty the lungs in a short test: a whisper, folds apart, at a high pressure.
fn emptying(e: &mut Engine) {
    e.set_source(&SourcePatch { lungs: Some(1.0), lung_support: Some(0.0), voiced: Some(false), breathiness: Some(1.0), pressure: Some(20.0), ..Default::default() });
    e.set_gate(1.0);
}

/// Commands at absolute sample positions, rendered in blocks of `block`: a voice that runs out of
/// air whispering, sings at the bottom of its lungs, holds a lip closure there, breathes in and
/// sings again.
fn session(block: usize, fs: f64) -> (Vec<f32>, Engine) {
    let mut e = Engine::new(fs);
    let s = |t: f64| (t * fs) as usize;
    let n = s(8.0);
    let mut out = vec![0.0f32; n];
    let lips = |x: f64| ArticPatch::default().with(ArticKey::LipAp, x);
    let events: Vec<(usize, Box<dyn Fn(&mut Engine)>)> = vec![
        (0, Box::new(emptying)),
        (s(3.0), Box::new(|e: &mut Engine| e.set_source(&SourcePatch { voiced: Some(true), breathiness: Some(0.15), pressure: Some(9.0), ..Default::default() }))),
        (s(4.0), Box::new(move |e: &mut Engine| e.set_artic(&lips(-0.1), Some(false)))),
        (s(5.0), Box::new(move |e: &mut Engine| e.set_artic(&lips(1.0), Some(false)))),
        (s(5.5), Box::new(|e: &mut Engine| e.set_gate(0.0))),
        (s(6.5), Box::new(|e: &mut Engine| e.set_gate(1.0))),
    ];
    let (mut i, mut ei) = (0, 0);
    while i < n {
        while ei < events.len() && events[ei].0 <= i {
            (events[ei].1)(&mut e);
            ei += 1;
        }
        let next = if ei < events.len() { events[ei].0 } else { n };
        let end = n.min(i + block).min(next.max(i + 1));
        e.render(&mut out[i..end]);
        i = end;
    }
    (out, e)
}

/// The whisper empties the lungs in 2.8 s; the block size doesn't matter, nothing is
/// denormal at the bottom of the lungs or after, and the breath at 5.5 s refills them.
#[test]
fn the_lungs_do_not_depend_on_the_block_size() {
    let (reference, e) = session(128, FS);
    assert!(reference.iter().all(|x| x.is_finite()));
    // (a second's breath from empty, faster while the lungs are low (`LUNG_INHALE_DEEP`), less what
    // the last 1.5 s sang: measured 0.696)
    println!("v at the end {:.3}", e.voice().lung_volume());
    assert!(e.voice().lung_volume() > 0.6, "no deep breath taken: v {:.3}", e.voice().lung_volume());
    for block in [1usize, 77, 4096] {
        let (got, _) = session(block, FS);
        assert!(got == reference, "block {block} changed the sound");
    }
}

#[test]
fn the_lungs_leave_no_denormals() {
    let mut e = Engine::new(FS);
    emptying(&mut e);
    let mut buf = [0.0f32; 128];
    let mut empty_at = None;
    for i in 0..(6.0 * FS / 128.0) as usize {
        e.render(&mut buf);
        if empty_at.is_none() && e.voice().lung_volume() == 0.0 {
            empty_at = Some(i as f64 * 128.0 / FS);
        }
    }
    println!("empty at {empty_at:?} s");
    assert!(empty_at.is_some(), "the whisper never emptied the lungs: v {:.4}", e.voice().lung_volume());
    assert_eq!(e.denormal_states(), 0, "denormals with the lungs empty and the breath held");
    // let go: a breath in, then silence
    e.set_gate(0.0);
    for _ in 0..(4.0 * FS / 128.0) as usize {
        e.render(&mut buf);
    }
    assert!(e.voice().lung_volume() > LUNG_FULL - 0.01);
    assert_eq!(e.denormal_states(), 0, "denormals after the breath");
}

#[test]
fn the_lungs_do_not_allocate_while_rendering() {
    let mut e = Engine::new(FS);
    let mut buf = [0.0f32; 128];
    let mut t = VoiceTelemetry::default();
    e.render(&mut buf);
    e.telemetry(&mut t);
    e.telemetry(&mut t);
    let before = allocs();
    emptying(&mut e);
    for i in 0..(4.0 * FS / 128.0) as usize {
        if i == 1000 {
            e.set_gate(0.0);
        }
        if i == 1200 {
            e.set_gate(1.0);
        }
        e.render(&mut buf);
        if i % 6 == 0 {
            e.telemetry(&mut t);
        }
    }
    assert_eq!(allocs() - before, 0, "rendering with the lungs on allocated");
}

/// At a Bluetooth headset's 16 kHz (and 8 and 24) the session (out of air, a closure at the bottom
/// of the lungs, a breath) stays finite, and a sung note with the lungs on is as loud as at 48 kHz.
#[test]
fn the_voice_holds_with_lungs_at_low_device_rates() {
    let held = |fs: f64| {
        let mut e = Engine::new(fs);
        e.set_body(BodyName::Male);
        e.set_source(&SourcePatch { lungs: Some(1.0), lung_support: Some(0.5), ..Default::default() });
        e.set_gate(1.0);
        let mut out = vec![0.0f32; 2 * fs as usize];
        for chunk in out.chunks_mut(128) {
            e.render(chunk);
        }
        assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: NaN");
        rms(&out[fs as usize..])
    };
    let reference = held(48000.0);
    for fs in [8000.0, 16000.0, 24000.0] {
        let r = held(fs);
        assert!(r > 0.5 * reference && r < 2.0 * reference, "{fs} Hz: RMS {r:.3}, 48 kHz {reference:.3}");
        let (out, e) = session(128, fs);
        assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: the session went NaN");
        assert!(e.voice().lung_volume() > 0.3, "{fs} Hz: no breath taken: v {:.3}", e.voice().lung_volume());
    }
}

// ---- 6. beatbox

/// An inward snare draws air in: with the lungs on, v rises past a full breath.
#[test]
fn an_ingressive_hit_fills_the_lungs() {
    let mut e = Engine::new(FS);
    e.set_source(&SourcePatch { lungs: Some(1.0), ..Default::default() });
    let mut buf = [0.0f32; 128];
    for _ in 0..40 {
        e.render(&mut buf);
    }
    let before = e.voice().lung_volume();
    e.beat_hit(&BeatStep::new("^K"));
    for _ in 0..(0.5 * FS / 128.0) as usize {
        e.render(&mut buf);
    }
    let after = e.voice().lung_volume();
    println!("inward snare: v {before:.4} → {after:.4} ({:.0} cm³)", (after - before) * LUNG_VC);
    assert_eq!(before, LUNG_FULL);
    assert!(after > before + 0.002, "v {before:.4} → {after:.4}");
}
