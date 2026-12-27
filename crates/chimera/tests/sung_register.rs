//! Register and pitch adaptation (`SongOptions::register`, `SongOptions::pitch_adapt`).
//!  - At 0 (both) the plans are what they were: no "register" key anywhere, no vowel moved.
//!  - `register` sings a note above the passaggio (`sing::passaggio`, male D4 ± 3.5 st) toward head
//!    voice: a register gesture per note, `register` × a smoothstep across the zone, its centre a
//!    semitone up after a chest note and down after a head one. The voice maps it onto the pulse
//!    (`glottis::register_shape`): the level and the 2-5 kHz band drop, the voice stays voiced and on
//!    pitch, and a sweep across the zone has no step a register-0 sweep doesn't have.
//!  - `pitch_adapt` keeps a vowel's F1 at or above f0 (the mouth opens as the pitch nears it) and,
//!    above the zone, takes the style's covered or open sound.
//! Numbers measured here are in the comments (adult male unless said; vibrato and drift off).
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, ArticPatch, BodyMix, NEUTRAL, rest_tip};
use chimera::control::score::{ControlKey, GestureScore};
use chimera::phonetics::planner::{PitchAdapt, sung_vowel_artic};
use chimera::phonetics::sing::{MelismaOptions, NoteOnOptions, SongOptions, SungNote, head_ness, midi_to_hz, passaggio, pitch_adapt, plan_melisma, plan_note_on, plan_song, style_posture};
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_airway::HumanAirway;
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry};

const FS: f64 = 48000.0;

fn syl(vowel: &str, melisma: bool, end: bool) -> Syllable {
    Syllable { text: vowel.into(), nucleus: Segment::new(vowel), melisma: melisma.then_some(true), word_end: true, phrase_end: end, ..Default::default() }
}

/// One legato phrase on `vowel` (a melisma, as "あーー"), a beat per note.
fn sweep(midis: &[f64], vowel: &str) -> Vec<SungNote> {
    midis.iter().enumerate().map(|(k, &m)| SungNote { midi: m, beats: 1.0, syl: syl(vowel, k > 0, k + 1 == midis.len()) }).collect()
}

fn printed(p: &Plan) -> String {
    // (unset targets are NaN, which never compares equal: compare the printed gestures)
    format!("{:?}", p.gestures)
}

const BPM: f64 = 110.0;
const T0: f64 = 0.3;

fn opts(body: &str, style: &str) -> SongOptions {
    SongOptions { body: body.into(), bpm: BPM, t0: T0, vibrato: 0.0, openness: 1.0, style: style.into(), ..Default::default() }
}

#[test]
fn zero_is_the_plan_as_it_was() {
    let notes = sweep(&[45.0, 52.0, 59.0, 62.0, 64.0, 67.0, 72.0], "a");
    for (body, style) in [("male", ""), ("female", "classical"), ("child", "pop")] {
        let plain = plan_song(&notes, &opts(body, style));
        for (r, a) in [(0.0, 0.0), (f64::NAN, f64::NAN), (-1.0, -0.5)] {
            let p = plan_song(&notes, &SongOptions { register: r, pitch_adapt: a, ..opts(body, style) });
            assert_eq!(printed(&p), printed(&plain), "{body} {style} register {r} pitchAdapt {a}");
        }
        assert!(plain.gestures.iter().all(|g| !g.targets.has(ControlKey::REGISTER)));
        // and on the wire: the options left out are 0
        let j = serde_json::json!({ "body": body, "bpm": BPM, "t0": T0, "vibrato": 0.0, "openness": 1.0, "style": style });
        let o: SongOptions = serde_json::from_value(j).unwrap();
        assert_eq!(printed(&plan_song(&notes, &o)), printed(&plain));
    }
    // a register with every note under the zone plans nothing either
    let low = sweep(&[45.0, 48.0, 52.0, 55.0], "a");
    assert_eq!(printed(&plan_song(&low, &SongOptions { register: 1.0, ..opts("male", "classical") })), printed(&plan_song(&low, &opts("male", "classical"))));
    // live
    let s = syl("a", false, false);
    let o = NoteOnOptions { body: "male".into(), vibrato: 30.0, tag: 2.0, openness: 1.0, ..Default::default() };
    for m in [50.0, 64.0, 72.0] {
        assert_eq!(format!("{:?}", plan_note_on(&s, m, &NoteOnOptions { register: 0.0, pitch_adapt: 0.0, ..o.clone() })), format!("{:?}", plan_note_on(&s, m, &o)));
    }
    let mel: MelismaOptions = serde_json::from_value(serde_json::json!({ "vibrato": 30.0, "tag": 2.0 })).unwrap();
    assert_eq!(plan_melisma(70.0, &mel).len(), 2);
}

/// The blended register (as the voice reads it: bounded, min(1, w/2) of the value) at time t.
fn register_at(s: &GestureScore, t: f64) -> f64 {
    let b = s.blend(ControlKey::REGISTER, t);
    if b.weight > 0.0 { b.value * (b.weight / 2.0).min(1.0) } else { 0.0 }
}

fn score(p: &Plan) -> GestureScore {
    let mut s = GestureScore::new();
    s.add_all(&p.gestures);
    s
}

/// Each note's window (s): 35-90 % of its beat, as the measuring script's.
fn windows(n: usize) -> Vec<(f64, f64)> {
    let beat = 60.0 / BPM;
    (0..n).map(|k| (T0 + (k as f64 + 0.35) * beat, T0 + (k as f64 + 0.9) * beat)).collect()
}

/// A3 up to A4 and back down to A3.
fn up_down() -> Vec<f64> {
    (57..=69).chain((57..69).rev()).map(f64::from).collect()
}

#[test]
fn the_register_follows_the_pitch_across_the_zone_with_hysteresis() {
    let midis = up_down();
    let p = plan_song(&sweep(&midis, "a"), &SongOptions { register: 1.0, ..opts("male", "classical") });
    let s = score(&p);
    let r: Vec<f64> = windows(midis.len()).iter().map(|&(a, b)| register_at(&s, 0.5 * (a + b))).collect();
    let top = 12;
    println!("register up   {:?}", r[..=top].iter().map(|x| format!("{x:.2}")).collect::<Vec<_>>());
    println!("register down {:?}", r[top..].iter().map(|x| format!("{x:.2}")).collect::<Vec<_>>());
    // (each note's value is held over its window: the cross-fades are at the note changes)
    for k in 1..=top {
        assert!(r[k] >= r[k - 1] - 1e-9, "up: {} -> {}: {:.3} -> {:.3}", midis[k - 1], midis[k], r[k - 1], r[k]);
    }
    for k in top + 1..r.len() {
        assert!(r[k] <= r[k - 1] + 1e-9, "down: {} -> {}: {:.3} -> {:.3}", midis[k - 1], midis[k], r[k - 1], r[k]);
    }
    assert_eq!(r[0], 0.0);
    assert!((r[top] - 1.0).abs() < 1e-9);
    // the same note going up and coming down: chest-ward going up, head-ward coming down, and
    // only inside the zone (D4 ± 3.5 st, its centre moved a semitone either way)
    let p_ = passaggio("male".into(), "classical");
    for (k, &m) in midis.iter().enumerate().take(top) {
        let d = midis.len() - 1 - k;
        assert_eq!(midis[d], m);
        let inside = (m - p_.centre).abs() < 0.5 * p_.width + 1.0;
        if inside && r[k] > 0.0 && r[k] < 1.0 {
            assert!(r[d] > r[k] + 0.02, "{m}: up {:.3}, down {:.3}", r[k], r[d]);
        }
        if !inside {
            assert!((r[d] - r[k]).abs() < 1e-9, "{m} outside the zone: up {:.3}, down {:.3}", r[k], r[d]);
        }
    }
    // the rule itself
    assert_eq!(head_ness(1.0, 70.0, p_, None), 1.0);
    assert_eq!(head_ness(1.0, 50.0, p_, None), 0.0);
    assert!(head_ness(1.0, 62.0, p_, Some(0.0)) < head_ness(1.0, 62.0, p_, None) && head_ness(1.0, 62.0, p_, None) < head_ness(1.0, 62.0, p_, Some(1.0)));
    assert_eq!(head_ness(0.5, 70.0, p_, None), 0.5);
    // and the register gestures drive nothing else
    for g in p.gestures.iter().filter(|g| g.targets.has(ControlKey::REGISTER)) {
        assert_eq!(g.targets.iter().count(), 1, "{g:?}");
    }
}

#[test]
fn a_live_melisma_crosses_the_break_in_the_direction_of_the_keys() {
    // A held vowel approaches the same D4 from A3 or A4. The neutral
    // plan is still useful to clients that do not know the previous key.
    let target = |from: Option<f64>| {
        let options: MelismaOptions = serde_json::from_value(serde_json::json!({
            "vibrato": 0., "tag": 2., "register": 1., "body": "male",
            "style": "solo", "fromMidi": from
        })).unwrap();
        let plan = plan_melisma(62., &options);
        let g = plan.iter().find(|g| g.targets.get(ControlKey::REGISTER).is_some()).unwrap();
        assert_eq!(g.tag, Some(3.0));
        g.targets.get(ControlKey::REGISTER).unwrap()
    };
    let (up, first, down) = (target(Some(57.)), target(None), target(Some(69.)));
    println!("live D4 from A3 / first / from A4: {up:.3} {first:.3} {down:.3}");
    assert!(up < first - 0.1 && first + 0.1 < down);
}

#[test]
fn legato_notes_cross_fade_without_a_dip() {
    // two head notes over a consonant and a melisma: the register never sags between them
    let notes = vec![
        SungNote { midi: 69.0, beats: 1.0, syl: Syllable { text: "la".into(), onset: vec![Segment::new("l")], nucleus: Segment::new("a"), word_end: true, ..Default::default() } },
        SungNote { midi: 71.0, beats: 1.0, syl: Syllable { text: "ma".into(), onset: vec![Segment::new("m")], nucleus: Segment::new("a"), word_end: true, ..Default::default() } },
        SungNote { midi: 72.0, beats: 1.0, syl: syl("a", true, true) },
    ];
    let p = plan_song(&notes, &SongOptions { register: 1.0, ..opts("male", "") });
    let s = score(&p);
    let (a, b) = (T0 + 0.1, T0 + 2.8 * 60.0 / BPM);
    let mut t = a;
    while t < b {
        assert!((register_at(&s, t) - 1.0).abs() < 1e-9, "{t:.3}: {:.3}", register_at(&s, t));
        t += 0.002;
    }
}

// ---- rendering and measuring

struct Note {
    f0: f64,
    cents: f64,
    voicing: f64,
    db: f64,
    tilt: f64,
    noise: f64,
}

/// Render a plan on a male voice, the limiter out of the way, and measure each note over its
/// window: mean f0, voicing and noise (the voice's telemetry), level (dB re full scale), and the
/// tilt, the 2-5 kHz harmonics' power against those under 1 kHz (dB).
fn measure(p: &Plan, midis: &[f64], body: BodyMix) -> Vec<Note> {
    let mut v = HumanVoice::new(FS, body.body(), 2);
    v.set_source(&SourcePatch { f0: Some(midi_to_hz(midis[0])), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), drift: Some(0.0), ..Default::default() });
    v.output_gain *= 0.125;
    v.schedule(&p.gestures);
    let n = ((p.end + 0.3) * FS / 128.0) as usize;
    let mut x = vec![0.0f32; n * 128];
    let mut tele = VoiceTelemetry::default();
    let mut rows = Vec::with_capacity(n);
    for (i, chunk) in x.chunks_mut(128).enumerate() {
        v.render(chunk);
        v.telemetry(&mut tele);
        rows.push(((i + 1) as f64 * 128.0 / FS, tele.f0, tele.voicing, tele.noise_level));
    }
    assert!(x.iter().all(|s| s.is_finite()));
    windows(midis.len())
        .iter()
        .zip(midis)
        .map(|(&(a, b), &m)| {
            let r: Vec<_> = rows.iter().filter(|r| r.0 >= a && r.0 <= b).collect();
            let mean = |f: &dyn Fn(&(f64, f64, f64, f64)) -> f64| r.iter().map(|x| f(x)).sum::<f64>() / r.len() as f64;
            let (f0, voicing, noise) = (mean(&|x| x.1), mean(&|x| x.2), mean(&|x| x.3));
            let (i0, i1) = ((a * FS) as usize, (b * FS) as usize);
            let seg = &x[i0..i1];
            let db = 10.0 * (seg.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / seg.len() as f64).log10();
            // windowed DFT at each harmonic (the strongest of three points ±1/3 of a bin around it)
            let len = seg.len() as f64;
            let w: Vec<f64> = (0..seg.len()).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len).cos()).collect();
            let power = |f: f64| {
                let mut best = 0.0f64;
                for d in [-1.0, 0.0, 1.0] {
                    let ff = f + d * FS / len / 3.0;
                    let (mut re, mut im) = (0.0, 0.0);
                    let step = 2.0 * std::f64::consts::PI * ff / FS;
                    for (i, s) in seg.iter().enumerate() {
                        let ph = step * i as f64;
                        re += w[i] * *s as f64 * ph.cos();
                        im -= w[i] * *s as f64 * ph.sin();
                    }
                    best = best.max(re * re + im * im);
                }
                best
            };
            let nh = (5000.0 / f0) as usize;
            let (mut low, mut high) = (0.0, 0.0);
            for k in 1..=nh {
                let f = k as f64 * f0;
                if f < 1000.0 {
                    low += power(f);
                } else if (2000.0..5000.0).contains(&f) {
                    high += power(f);
                }
            }
            Note { f0, cents: 1200.0 * (f0 / midi_to_hz(m)).log2(), voicing, db, tilt: 10.0 * (high / low).log10(), noise }
        })
        .collect()
}

fn table(name: &str, midis: &[f64], ns: &[Note]) {
    println!("== {name}\nmidi    f0   cents voic  level   tilt   noise");
    for (m, n) in midis.iter().zip(ns) {
        println!("{m:4} {:7.1} {:+5.1} {:4.2} {:6.1} {:6.1} {:7.4}", n.f0, n.cents, n.voicing, n.db, n.tilt, n.noise);
    }
}

#[test]
fn head_voice_on_one_note_is_softer_and_darker_and_still_voiced() {
    // E4 /a/, held: register 1 against chest. The plan's E4 is 0.88 of the way through the zone:
    // here every register gesture is set to 1, to measure the mapping itself.
    let midis = [64.0; 3];
    let notes = sweep(&midis, "a");
    let chest = plan_song(&notes, &opts("male", "classical"));
    let mut head = plan_song(&notes, &SongOptions { register: 1.0, ..opts("male", "classical") });
    for g in head.gestures.iter_mut().filter(|g| g.targets.has(ControlKey::REGISTER)) {
        g.targets.set(ControlKey::REGISTER, 1.0);
    }
    let (c, h) = (measure(&chest, &midis, BodyMix::MALE), measure(&head, &midis, BodyMix::MALE));
    table("E4 /a/ chest", &midis, &c);
    table("E4 /a/ head", &midis, &h);
    let (c, h) = (&c[1], &h[1]);
    let (dl, dt) = (h.db - c.db, h.tilt - c.tilt);
    println!("head - chest: level {dl:+.1} dB, tilt {dt:+.1} dB, noise {:.4} -> {:.4}", c.noise, h.noise);
    assert!((-9.0..=-4.0).contains(&dl), "level {dl:+.1} dB");
    assert!(dt <= -4.0, "tilt {dt:+.1} dB");
    assert!(h.voicing >= 0.95 && h.cents.abs() <= 15.0, "voicing {:.2}, {:+.1} cents", h.voicing, h.cents);
    assert!(h.noise <= 2.0 * c.noise + 1e-3, "noise {:.4} -> {:.4}", c.noise, h.noise);
}

#[test]
fn a_sweep_across_the_zone_has_no_break() {
    let midis = up_down();
    let notes = sweep(&midis, "a");
    let chest = measure(&plan_song(&notes, &opts("male", "classical")), &midis, BodyMix::MALE);
    let head = measure(&plan_song(&notes, &SongOptions { register: 1.0, ..opts("male", "classical") }), &midis, BodyMix::MALE);
    table("A3-A4-A3 /a/ classical, register 0", &midis, &chest);
    table("A3-A4-A3 /a/ classical, register 1", &midis, &head);
    for n in &head {
        assert!(n.voicing >= 0.95 && n.cents.abs() <= 15.0, "f0 {:.1}: voicing {:.2}, {:+.1} cents", n.f0, n.voicing, n.cents);
    }
    // each semitone step's change in level and tilt against the chest sweep's same step
    let (mut dl, mut dt) = (0.0f64, 0.0f64);
    for k in 1..midis.len() {
        let l = (head[k].db - head[k - 1].db) - (chest[k].db - chest[k - 1].db);
        let t = (head[k].tilt - head[k - 1].tilt) - (chest[k].tilt - chest[k - 1].tilt);
        println!("{} -> {}: extra level {l:+.2}, tilt {t:+.2}", midis[k - 1], midis[k]);
        dl = dl.max(l.abs());
        dt = dt.max(t.abs());
    }
    // the chest sweep's own largest steps, for scale
    let own = |f: &dyn Fn(&Note) -> f64| (1..midis.len()).map(|k| (f(&chest[k]) - f(&chest[k - 1])).abs()).fold(0.0, f64::max);
    println!("the chest sweep's own largest step: level {:.2} dB, tilt {:.2} dB", own(&|n| n.db), own(&|n| n.tilt));
    println!("largest extra step: level {dl:.2} dB, tilt {dt:.2} dB");
    assert!(dl <= STEP_LEVEL && dt <= STEP_TILT, "level {dl:.2} dB, tilt {dt:.2} dB");
    // and none as large as the plain sweep's own (its harmonics crossing the formants)
    assert!(dl < own(&|n| n.db) && dt < own(&|n| n.tilt), "level {dl:.2} dB, tilt {dt:.2} dB");
}

/// The largest extra change a semitone step of a register-1 sweep may have over the same step
/// sung in chest voice (dB). Measured: see `a_sweep_across_the_zone_has_no_break`.
const STEP_LEVEL: f64 = 2.5;
const STEP_TILT: f64 = 7.5;

// ---- pitch adaptation

fn formants(body: BodyMix, patch: &ArticPatch) -> (f64, f64) {
    let mut air = HumanAirway::new(96000.0, body.body());
    let freqs: Vec<f64> = (0..900).map(|i| 50.0 + 10.0 * i as f64).collect();
    let mut p = patch.clone();
    if p.get(ArticKey::TtX).is_none() {
        let g = |k: ArticKey| patch.get(k).unwrap_or(NEUTRAL.get(k));
        let tip = rest_tip(g(ArticKey::Jaw), g(ArticKey::TbX), g(ArticKey::TbY));
        p.set(ArticKey::TtX, tip.x);
        p.set(ArticKey::TtY, tip.y);
    }
    air.apply(&p.apply_to(&NEUTRAL), 0.0);
    let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    let pk = find_peaks(&freqs, &tf.mag, 150.0);
    (pk[0].freq, pk[1].freq)
}

/// A vowel as sung (openness 1, the style's posture) and adapted to `hz`.
fn adapted(v: &str, body: &str, style: &str, amount: f64, hz: f64) -> ArticPatch {
    let b: BodyMix = body.into();
    let mut a = sung_vowel_artic(v, b, 1.0).unwrap();
    if let Some(p) = style_posture(style, 1.0, 0.0) {
        p.apply(&mut a);
    }
    if let Some(p) = pitch_adapt(amount, b, style) {
        p.apply(&mut a, v, b, 1.0, hz);
    }
    a
}

#[test]
fn f1_keeps_above_f0_on_high_close_vowels() {
    let f: BodyMix = "female".into();
    for v in ["i", "u"] {
        for hz in [500.0, 600.0, 700.0] {
            let (f1_0, f2_0) = formants(f, &adapted(v, "female", "", 0.0, hz));
            let (f1, f2) = formants(f, &adapted(v, "female", "", 1.0, hz));
            println!("female /{v}/ at {hz}: F1 {f1_0:.0} -> {f1:.0} ({:.2} f0), F2 {f2_0:.0} -> {f2:.0}", f1 / hz);
            assert!(f1 >= 0.95 * hz || f1 >= REACH[(v == "u") as usize], "/{v}/ at {hz}: F1 {f1:.0}");
        }
    }
    // every body, and a covered style (its larynx lowered), as far as the tract goes
    for (body, hzs) in [("child", [600.0, 700.0, 800.0]), ("female", [500.0, 600.0, 700.0])] {
        let b: BodyMix = body.into();
        for style in ["", "classical", "pop"] {
            for v in ["i", "u"] {
                for hz in hzs {
                    let (f1_0, _) = formants(b, &adapted(v, body, style, 0.0, hz));
                    let (f1, f2) = formants(b, &adapted(v, body, style, 1.0, hz));
                    println!("{body} {style:?} /{v}/ at {hz}: F1 {f1_0:.0} -> {f1:.0} ({:.2} f0), F2 {f2:.0}", f1 / hz);
                }
            }
        }
    }
    // the estimate the rule works from, against the transfer function (openness 1)
    for body in ["male", "female", "child"] {
        let b: BodyMix = body.into();
        for v in ["i", "u", "e", "o", "a", "y", "ɯ"] {
            let a = sung_vowel_artic(v, b, 1.0).unwrap();
            let (est, real) = (PitchAdapt::estimated_f1(v, b, 1.0, &a).unwrap(), formants(b, &a).0);
            println!("{body} /{v}/ F1 est {est:.0}, real {real:.0}");
            assert!((est - real).abs() < 0.12 * real, "{body} /{v}/ F1 est {est:.0}, real {real:.0}");
        }
    }
}

/// How far the female tract can take F1 (Hz), /i/ and /u/: at 700 Hz the rule opens it all the
/// way. Measured: see `f1_keeps_above_f0_on_high_close_vowels`.
const REACH: [f64; 2] = [630.0, 650.0];

#[test]
fn a_male_voice_below_the_top_is_untouched_by_the_f1_rule() {
    for v in ["i", "u", "e", "o", "a", "ɯ", "y", "ɨ"] {
        for hz in [110.0, 220.0, 330.0] {
            let (a, b) = (adapted(v, "male", "", 0.0, hz), adapted(v, "male", "", 1.0, hz));
            if v == "a" && hz > 300.0 {
                // in the passaggio an open vowel's mouth goes on toward three fingers, whatever its F1
                assert!(b.get(ArticKey::Jaw) > a.get(ArticKey::Jaw) && b.get(ArticKey::LipAp) > a.get(ArticKey::LipAp), "/{v}/ at {hz}");
                continue;
            }
            assert_eq!(format!("{a:?}"), format!("{b:?}"), "/{v}/ at {hz}");
        }
    }
}

#[test]
fn a_cover_lowers_open_vowels_f1_above_the_zone_and_an_open_sound_does_not() {
    let m: BodyMix = "male".into();
    // at the top of the zone (G4) and above
    for hz in [midi_to_hz(66.0), midi_to_hz(69.0)] {
        let (c0, c1) = (formants(m, &adapted("a", "male", "classical", 0.0, hz)).0, formants(m, &adapted("a", "male", "classical", 1.0, hz)).0);
        let (p0, p1) = (formants(m, &adapted("a", "male", "pop", 0.0, hz)).0, formants(m, &adapted("a", "male", "pop", 1.0, hz)).0);
        let (dc, dp) = (c1 / c0 - 1.0, p1 / p0 - 1.0);
        println!("/a/ at {hz:.0}: classical F1 {c0:.0} -> {c1:.0} ({:+.1} %), pop {p0:.0} -> {p1:.0} ({:+.1} %)", 100.0 * dc, 100.0 * dp);
        assert!((-0.08..=-0.03).contains(&dc), "classical {:+.1} %", 100.0 * dc);
        assert!(dp >= 0.0, "pop {:+.1} %", 100.0 * dp);
    }
    // below the zone, nothing
    let low = midi_to_hz(55.0);
    assert_eq!(format!("{:?}", adapted("a", "male", "classical", 0.0, low)), format!("{:?}", adapted("a", "male", "classical", 1.0, low)));
}

#[test]
fn vowels_stay_distinct_at_the_top() {
    let f: BodyMix = "female".into();
    for style in ["", "classical", "pop"] {
        let f: Vec<(f64, f64)> = ["i", "u", "a"].iter().map(|v| formants(f, &adapted(v, "female", style, 1.0, 700.0))).collect();
        println!("female at 700 Hz, {style:?}: F1/F2 /i/ {:.0}/{:.0}, /u/ {:.0}/{:.0}, /a/ {:.0}/{:.0}", f[0].0, f[0].1, f[1].0, f[1].1, f[2].0, f[2].1);
        let (i, u, a) = (f[0], f[1], f[2]);
        assert!(i.1 > u.1 + 400.0 && i.1 > a.1 + 250.0, "{style}: {f:?}");
        // /u/ and /a/: apart in F2, or in F1 where the cover brings /a/'s F2 down toward /u/'s
        assert!(a.1 - u.1 > 150.0 || (a.1 - u.1 > 50.0 && a.0 - u.0 > 80.0), "{style}: {f:?}");
    }
}

#[test]
fn opening_for_a_high_note_makes_it_louder() {
    // female /i/ at D5 (587 Hz), held, pitchAdapt 1 against 0
    let midis = [74.0; 3];
    let notes = sweep(&midis, "i");
    let o = opts("female", "");
    let plain = measure(&plan_song(&notes, &o), &midis, BodyMix::FEMALE);
    let open = measure(&plan_song(&notes, &SongOptions { pitch_adapt: 1.0, ..o }), &midis, BodyMix::FEMALE);
    table("female D5 /i/, pitchAdapt 0", &midis, &plain);
    table("female D5 /i/, pitchAdapt 1", &midis, &open);
    let gain = open[1].db - plain[1].db;
    println!("level {gain:+.1} dB");
    assert!(gain > 1.5, "level {gain:+.1} dB");
}

#[test]
fn a_bigger_tract_needs_to_open_at_a_lower_pitch() {
    use chimera::anatomy::human::BodyTraits;
    let sizes = [0.82, 1.0, 1.18];
    for ipa in ["i", "u", "a"] {
        let results = sizes.map(|size| {
            let body = BodyMix::MALE.with_traits(BodyTraits { size, ..Default::default() });
            let patch = sung_vowel_artic(ipa, body, 1.0).unwrap();
            let est = PitchAdapt::estimated_f1(ipa, body, 1.0, &patch).unwrap();
            let real = formants(body, &patch).0;
            println!("size {size:.2} /{ipa}/ F1 est {est:.0}, real {real:.0}");
            (est, real)
        });
        assert!(results.windows(2).all(|w| w[0].0 > w[1].0 && w[0].1 > w[1].1));
        assert!(results.iter().all(|(est, real)| (est - real).abs() < 0.16 * real));
    }
}

#[test]
fn a_covered_close_vowel_raises_the_tongue_as_the_jaw_opens() {
    for body in ["female", "male"] {
        for ipa in ["i", "u"] {
            let at = |amount| formants(body.into(), &adapted(ipa, body, "solo", amount, 261.63));
            let before = at(0.);
            let after = at(1.);
            println!("{body} /{ipa}/ at C4: {before:.1?} -> {after:.1?}");
            assert!(after.0 > 261.63 && after.0 < before.0 - 10.);
            assert!((after.1 / before.1 - 1.).abs() < 0.12);
        }
    }
}
