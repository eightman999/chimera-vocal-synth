//! Pitch ornaments for enka and kayōkyoku (`SongOptions::kobushi`, `shakuri`, `fall`,
//! `vibrato_late`, and the styles' own through `style_ornaments`): with none set and no style the
//! plan is what it was; each lands where it says, and the voice's own f0 (its telemetry) moves by
//! about the semitones it says, through the pitch blend and the source's glide.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::{ControlKey, Gesture};
use chimera::phonetics::sing::{FALL_ST, KOBUSHI_ST, Ornaments, SHAKURI_ST, STYLES, SongOptions, SungNote, midi_to_hz, plan_song, style_ornaments};
use chimera::phonetics::{Bend, Edge, Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry};

const FS: f64 = 48000.0;

fn syl(onset: &str, end: bool) -> Syllable {
    let onset = if onset.is_empty() { vec![] } else { vec![Segment::new(onset)] };
    Syllable { text: "la".into(), onset, nucleus: Segment::new("ɑ"), word_end: true, phrase_end: end, ..Default::default() }
}

fn note(midi: f64, beats: f64, end: bool) -> SungNote {
    SungNote { midi, beats, syl: syl("l", end) }
}

/// Two phrases at 60 bpm: the first's longest vowel (note 2) goes down to note 3, the second's
/// (note 5) up to note 6, and its 3-beat last note can fall.
fn tune() -> Vec<SungNote> {
    vec![note(57.0, 1.0, false), note(57.0, 2.0, false), note(55.0, 1.0, true), note(55.0, 1.0, false), note(55.0, 1.5, false), note(59.0, 1.0, false), note(57.0, 3.0, true)]
}

fn opts() -> SongOptions {
    SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, vibrato: 35.0, ..Default::default() }
}

fn printed(p: &Plan) -> String {
    // (unset targets are NaN, which never compares equal: compare the printed gestures)
    format!("{:?}", p.gestures)
}

fn labelled<'a>(gs: &'a [Gesture], l: &str) -> Vec<&'a Gesture> {
    gs.iter().filter(|g| g.label_str() == l).collect()
}

/// (start, end) of each sung vowel
fn vowels(p: &Plan) -> Vec<(f64, f64)> {
    p.segments.iter().filter(|s| s.ipa == "ɑ").map(|s| (s.t0, s.t1)).collect()
}

#[test]
fn nothing_set_is_the_plan_as_it_was() {
    let plain = printed(&plan_song(&tune(), &opts()));
    for o in [
        SongOptions { kobushi: Some(0.0), shakuri: Some(0.0), fall: Some(0.0), vibrato_late: Some(0.0), ..opts() },
        SongOptions { kobushi: Some(f64::NAN), shakuri: Some(-1.0), fall: Some(f64::NAN), vibrato_late: Some(-0.5), ..opts() },
        SongOptions { style: "speech".into(), ..opts() },
    ] {
        assert_eq!(printed(&plan_song(&tune(), &o)), plain);
    }
    // a style with ornaments but all of them off sings only its posture: the same as a style
    // without ornaments with the same posture ("kayo" is pop's old posture)
    let off = |style: &str| SongOptions { style: style.into(), kobushi: Some(0.0), shakuri: Some(0.0), fall: Some(0.0), vibrato_late: Some(0.0), ..opts() };
    assert_eq!(printed(&plan_song(&tune(), &off("kayo"))), printed(&plan_song(&tune(), &SongOptions { style: "kayo".into(), ..off("") })));
    for style in ["", "speech", "choral", "classical", "pop", "nonsense"] {
        assert_eq!(style_ornaments(style), Ornaments::default(), "{style}");
    }
}

#[test]
fn one_kobushi_per_phrase_on_its_longest_vowel_turning_away_from_the_next_note() {
    let p = plan_song(&tune(), &SongOptions { kobushi: Some(1.0), ..opts() });
    let k = labelled(&p.gestures, "kobushi");
    assert_eq!(k.len(), 2, "one per phrase");
    let v = vowels(&p);
    for (g, (n, dir)) in k.iter().zip([(1usize, 1.0), (4usize, -1.0)]) {
        let (a, b) = v[n];
        // a bump (t0 = t1) of 0.18 s, ending (as heard, through the glide) 0.05 s before the
        // vowel does: the gesture ends a little earlier
        assert_eq!(g.t0, g.t1);
        let end = g.t1 + g.ramp_out;
        assert!(end <= b - 0.05 && end > b - 0.1 && (g.ramp_in + g.ramp_out - 0.18).abs() < 1e-9, "note {}: {g:?} in {a}..{b}", n + 1);
        let hz = midi_to_hz(tune()[n].midi);
        let st = 12.0 * (g.targets.get(ControlKey::F0).unwrap() / hz).log2();
        assert!(st * dir > KOBUSHI_ST, "note {}: target {st:+.2} st", n + 1);
    }
    // ties go to the later note; a phrase whose vowels are all short (or whose only long one ends
    // it) gets none
    let even = vec![note(57.0, 1.0, false), note(57.0, 1.0, false), note(57.0, 1.0, true)];
    let p = plan_song(&even, &SongOptions { kobushi: Some(1.0), ..opts() });
    let (k, v) = (labelled(&p.gestures, "kobushi"), vowels(&p));
    assert_eq!(k.len(), 1);
    assert!(k[0].t1 > v[1].0 && k[0].t1 < v[1].1, "on the second of two equal notes");
    let short = vec![note(57.0, 0.25, false), note(57.0, 0.25, false), note(57.0, 4.0, true)];
    assert!(labelled(&plan_song(&short, &SongOptions { kobushi: Some(1.0), ..opts() }).gestures, "kobushi").is_empty());
}

/// The voice's f0 (Hz) every 128 samples from 0, and their times, with vibrato `vib` cents and
/// drift off (or on), started at the first note's pitch.
fn f0_track(notes: &[SungNote], o: &SongOptions, drift: bool) -> (Vec<f64>, Vec<f64>) {
    let (ts, fs, _) = f0_voicing(notes, o, drift);
    (ts, fs)
}

/// [`f0_track`] and the voicing 0..1.
fn f0_voicing(notes: &[SungNote], o: &SongOptions, drift: bool) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let p = plan_song(notes, o);
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { f0: Some(midi_to_hz(notes[0].midi)), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), drift: (!drift).then_some(0.0), ..Default::default() });
    v.output_gain *= 0.25;
    v.schedule(&p.gestures);
    let mut t = VoiceTelemetry::default();
    let mut buf = vec![0.0f32; 128];
    let (mut ts, mut fs, mut voicing) = (Vec::new(), Vec::new(), Vec::new());
    let n = ((p.end + 0.3) * FS / 128.0) as usize;
    for i in 0..n {
        v.render(&mut buf);
        assert!(buf.iter().all(|x| x.is_finite()), "NaN at {}", (i + 1) as f64 * 128.0 / FS);
        v.telemetry(&mut t);
        ts.push((i + 1) as f64 * 128.0 / FS);
        fs.push(t.f0);
        voicing.push(t.voicing);
    }
    (ts, fs, voicing)
}

fn st(f: f64, hz: f64) -> f64 {
    12.0 * (f / hz).log2()
}

/// The ornament alone, in semitones over time: the render with it against the render without
/// (same vibrato phase and drift, so they cancel).
fn excursion(notes: &[SungNote], with: &SongOptions, without: &SongOptions, drift: bool) -> (Vec<f64>, Vec<f64>) {
    let (ts, a) = f0_track(notes, with, drift);
    let (_, b) = f0_track(notes, without, drift);
    (ts, a.iter().zip(&b).map(|(x, y)| st(*x, *y)).collect())
}

fn peak(ts: &[f64], d: &[f64], lo: f64, hi: f64) -> (f64, f64) {
    ts.iter().zip(d).filter(|(t, _)| (lo..hi).contains(*t)).fold((0.0, 0.0), |m, (t, x)| if x.abs() > m.1.abs() { (*t, *x) } else { m })
}

#[test]
fn the_kobushi_turns_by_what_it_says_and_is_back_before_the_note_changes() {
    let notes = tune();
    for (amount, vib, drift) in [(1.0, 0.0, false), (0.5, 0.0, false), (1.0, 35.0, true), (0.7, 35.0, true)] {
        // the turn alone, against the melody sung straight: with a vibrato too, since the vibrato
        // fades out before the turn begins (`VIBRATO_FADE`; it used to run through it, and this
        // test compared against the same vibrato without the turn)
        let base = SongOptions { vibrato: 0.0, ..opts() };
        let with = SongOptions { kobushi: Some(amount), vibrato: vib, ..opts() };
        let p = plan_song(&notes, &with);
        let v = vowels(&p);
        let (ts, d) = excursion(&notes, &with, &base, drift);
        for (n, dir) in [(1usize, 1.0), (4usize, -1.0)] {
            let (_, b) = v[n];
            let (at, top) = peak(&ts, &d, b - 0.3, b);
            let want = dir * KOBUSHI_ST * amount;
            // back at the note when the turn ends, before the next note's pitch comes in
            let back = d[ts.iter().position(|t| *t >= b - 0.05).unwrap()];
            println!("kobushi {amount} vib {vib} note {}: peak {top:+.3} st at {:.3} before the vowel's end (want {want:+.2}), {back:+.3} st 0.05 s before it", n + 1, b - at);
            assert!((top / want - 1.0).abs() < 0.1, "note {}: peak {top:+.3} st, want {want:+.2}", n + 1);
            assert!(back.abs() < 0.3, "note {}: {back:+.3} st 0.05 s before the vowel's end", n + 1);
        }
        // and the melody is as written outside the turns (with no vibrato to tell it apart)
        if vib > 0.0 {
            continue;
        }
        let (ts, d) = (&ts, &d);
        let worst = ts.iter().zip(d).filter(|(t, _)| !v.iter().enumerate().any(|(n, (_, b))| (n == 1 || n == 4) && **t > b - 0.3 && **t < b + 0.05)).fold(0.0f64, |m, (_, x)| m.max(x.abs()));
        assert!(worst < 0.05, "{worst} st off the melody outside the turns");
    }
    // the absolute f0 with vibrato and drift off: the peak against the note itself
    let with = SongOptions { kobushi: Some(1.0), vibrato: 0.0, ..opts() };
    let p = plan_song(&notes, &with);
    let (ts, f) = f0_track(&notes, &with, false);
    let (_, b) = vowels(&p)[1];
    let hz = midi_to_hz(57.0);
    let top = ts.iter().zip(&f).filter(|(t, _)| (b - 0.4..b).contains(*t)).map(|(_, x)| st(*x, hz)).fold(f64::MIN, f64::max);
    println!("kobushi absolute: peak {top:+.3} st over the note");
    assert!((top / KOBUSHI_ST - 1.0).abs() < 0.1);
}

#[test]
fn the_shakuri_starts_below_and_arrives() {
    let notes = tune();
    for (amount, vib) in [(1.0, 0.0), (0.5, 0.0)] {
        let base = SongOptions { vibrato: vib, ..opts() };
        let with = SongOptions { shakuri: Some(amount), ..base.clone() };
        let p = plan_song(&notes, &with);
        let s = labelled(&p.gestures, "shakuri");
        assert_eq!(s.len(), 4, "on each phrase's first note: the low start and the slide");
        let v = vowels(&p);
        let (ts, d) = excursion(&notes, &with, &base, false);
        let want = -SHAKURI_ST * amount;
        for n in [0usize, 3] {
            let (a, _) = v[n];
            let at = |t: f64| d[ts.iter().position(|x| *x >= t).unwrap()];
            let (start, arrived) = (at(a), at(a + 0.12 + 0.05));
            // the onset consonant already sings it low
            let onset = at(a - 0.04);
            println!("shakuri {amount} vib {vib} note {}: {onset:+.3} st in the onset, {start:+.3} st at the vowel (want {want:+.2}), {arrived:+.3} st 0.17 s in", n + 1);
            assert!((start / want - 1.0).abs() < 0.1, "note {}: {start:+.3} st at the vowel's start", n + 1);
            assert!((onset / want - 1.0).abs() < 0.15, "note {}: {onset:+.3} st in the onset", n + 1);
            assert!(arrived.abs() < 0.1 * want.abs(), "note {}: {arrived:+.3} st 0.17 s in", n + 1);
            // one smooth rise: from its lowest (no deeper than 10 % past the start) never back down
            let rise: Vec<f64> = ts.iter().zip(&d).filter(|(t, _)| (a..a + 0.17).contains(*t)).map(|(_, x)| *x).collect();
            let low = rise.iter().enumerate().fold((0, 0.0), |m, (i, x)| if *x < m.1 { (i, *x) } else { m });
            assert!(low.1 > 1.1 * want, "note {}: down to {:+.3} st", n + 1, low.1);
            assert!(rise[low.0..].windows(2).all(|w| w[1] >= w[0] - 1e-3), "note {}: {rise:?}", n + 1);
        }
    }
    // with a vibrato, the slide is the same until it has arrived: the vibrato waits for it (it
    // used to bloom from 0.08 s before the vowel, under the slide)
    let with = SongOptions { shakuri: Some(0.5), ..opts() };
    let p = plan_song(&notes, &with);
    let v = vowels(&p);
    let (ts, d) = excursion(&notes, &with, &SongOptions { vibrato: 0.0, ..with.clone() }, false);
    for n in [0usize, 3] {
        let (a, _) = v[n];
        let worst = ts.iter().zip(&d).filter(|(t, _)| (a - 0.04..a + 0.12).contains(*t)).fold(0.0f64, |m, (_, x)| m.max(x.abs()));
        println!("shakuri 0.5 vib 35 note {}: {worst:.4} st from the vibrato-off slide until it arrives", n + 1);
        assert!(worst < 0.005, "note {}: the vibrato is under the slide ({worst:.4} st)", n + 1);
    }
}

#[test]
fn the_fall_drops_as_the_voice_ends_and_stays_down() {
    let notes = tune();
    let base = SongOptions { vibrato: 0.0, ..opts() };
    let with = SongOptions { fall: Some(1.0), ..base.clone() };
    let p = plan_song(&notes, &with);
    let f = labelled(&p.gestures, "fall");
    assert_eq!(f.len(), 4, "on each phrase's last note: the drop and the hold");
    let v = vowels(&p);
    let (ts, d) = excursion(&notes, &with, &base, false);
    let (_, _, voicing) = f0_voicing(&notes, &with, false);
    for n in [2usize, 6] {
        let (a, b) = v[n];
        let at = |t: f64| d[ts.iter().position(|x| *x >= t).unwrap()];
        // lowest while the voice still sounds (the first phrase's last note runs on into the
        // second phrase's onset, which takes the pitch back up to its note)
        let lowest = ts.iter().zip(&d).zip(&voicing).filter(|((t, _), v)| (a..b + 0.06).contains(*t) && **v > 0.1).map(|((_, x), _)| *x).fold(f64::MAX, f64::min);
        println!("fall note {}: {:+.3} st 0.2 s before the vowel ends, {:+.3} at its end, {:+.3} 0.05 s after, lowest voiced {lowest:+.3} (want {:+.2})", n + 1, at(b - 0.2), at(b), at(b + 0.05), -FALL_ST);
        assert!(at(b - 0.2).abs() < 0.1, "note {}: the fall starts early", n + 1);
        assert!((lowest / -FALL_ST - 1.0).abs() < 0.1, "note {}: lowest {lowest:+.3}", n + 1);
    }
    // the call's last phrase: down until the voice is gone (the voicing below 0.05)
    let (_, b) = v[6];
    let gone = ts.iter().zip(&voicing).position(|(t, x)| *t > b && *x < 0.05).unwrap();
    let held = ts.iter().zip(&d).zip(&voicing).filter(|((t, _), _)| **t >= b).take_while(|((t, _), _)| **t <= ts[gone]).all(|((_, x), _)| *x < 0.85 * -FALL_ST);
    assert!(held, "the last fall comes back up before the voice is gone ({:.3} s)", ts[gone]);
}

#[test]
fn late_vibrato_holds_the_wave_back_and_zero_is_todays() {
    let notes = tune();
    let plain = plan_song(&notes, &opts());
    assert_eq!(printed(&plan_song(&notes, &SongOptions { vibrato_late: Some(0.0), ..opts() })), printed(&plain));
    let late = plan_song(&notes, &SongOptions { vibrato_late: Some(1.0), ..opts() });
    let v = vowels(&late);
    let (old, new) = (labelled(&plain.gestures, "vibrato"), labelled(&late.gestures, "vibrato"));
    assert_eq!(old.len(), new.len());
    // the 3-beat last note: straight for 3/4 of it, then the wave over at most 0.3 s
    let (a, b) = v[6];
    let g = new.iter().find(|g| (g.t1 - b).abs() < 1e-9).unwrap();
    let start = g.t0 - g.ramp_in;
    assert!((start - (a + 0.75 * (b - a))).abs() < 1e-9, "starts at {start}, vowel {a}..{b}");
    assert!(g.ramp_in <= 0.3 + 1e-12 && g.ramp_in <= 0.5 * (b - start) + 1e-12);
    // a note too short to hold back starts as before, 0.22 s in
    let (a, b) = v[1];
    let g = new.iter().find(|g| (g.t1 - b).abs() < 1e-9).unwrap();
    assert!(g.t0 - g.ramp_in >= a + 0.22 - 1e-9);
}

#[test]
fn a_style_brings_its_ornaments_and_an_option_overrides_them() {
    let notes = tune();
    let enka = SongOptions { style: "enka".into(), ..opts() };
    let p = plan_song(&notes, &enka);
    assert_eq!(labelled(&p.gestures, "kobushi").len(), 2);
    assert_eq!(labelled(&p.gestures, "shakuri").len(), 4);
    assert!(labelled(&p.gestures, "fall").is_empty());
    // the style's amount is the same as setting it
    let set = SongOptions { kobushi: Some(0.7), shakuri: Some(0.5), fall: Some(0.0), vibrato_late: Some(0.4), ..enka.clone() };
    assert_eq!(printed(&plan_song(&notes, &set)), printed(&p));
    // Some(0) turns one off, others stay
    let p = plan_song(&notes, &SongOptions { kobushi: Some(0.0), ..enka.clone() });
    assert!(labelled(&p.gestures, "kobushi").is_empty());
    assert_eq!(labelled(&p.gestures, "shakuri").len(), 4);
    let p = plan_song(&notes, &SongOptions { style: "kayo".into(), fall: Some(1.0), ..opts() });
    assert_eq!(labelled(&p.gestures, "fall").len(), 4);
    assert_eq!(labelled(&p.gestures, "kobushi").len(), 2);
    // the catalog's list
    assert_eq!(STYLES, ["speech", "choral", "classical", "pop", "kayo", "enka", "opera", "sacred", "solo", "anime"]);
    assert_eq!(style_ornaments("kayo"), Ornaments { kobushi: 0.25, shakuri: 0.4, fall: 0.0, vibrato_late: 0.75 });
}

#[test]
fn a_syllables_own_bend_keeps_its_edge() {
    let mut notes = tune();
    // the first phrase's first note bends at its start, its longest note (2) at its end
    notes[0].syl.pitch = vec![Bend { at: Edge::Start, len: 0.3, max: 0.15, st: -2.0 }];
    notes[1].syl.pitch = vec![Bend { at: Edge::End, len: 0.3, max: 0.15, st: -1.0 }];
    // and the second phrase's last note at its end
    notes[6].syl.pitch = vec![Bend { at: Edge::End, len: 0.3, max: 0.15, st: 2.0 }];
    let p = plan_song(&notes, &SongOptions { kobushi: Some(1.0), shakuri: Some(1.0), fall: Some(1.0), ..opts() });
    let v = vowels(&p);
    assert_eq!(labelled(&p.gestures, "bend").len(), 3);
    let s = labelled(&p.gestures, "shakuri");
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|g| (g.t1 - v[3].0).abs() < 1e-9), "only the second phrase's");
    let f = labelled(&p.gestures, "fall");
    assert_eq!(f.len(), 2);
    assert!(f.iter().all(|g| (g.t0 - v[2].1).abs() < 1e-9), "only the first phrase's");
    // the first phrase's kobushi moves to its next longest eligible vowel (note 1, 1 beat)
    let k = labelled(&p.gestures, "kobushi");
    assert_eq!(k.len(), 2);
    assert!(k[0].t1 > v[0].0 && k[0].t1 < v[0].1, "{:?} in {:?}", k[0], v[0]);
}

#[test]
fn the_voice_holds_with_every_ornament() {
    for style in ["enka", "kayo"] {
        let o = SongOptions { style: style.into(), fall: Some(1.0), openness: 1.0, support: 1.0, meter: 4.0, accent: 0.5, ..opts() };
        let (_, f) = f0_track(&tune(), &o, true);
        assert!(f.iter().all(|x| x.is_finite() && *x > 50.0 && *x < 400.0), "{style}");
    }
}
