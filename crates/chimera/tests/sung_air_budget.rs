//! A light catch does not buy six more seconds of song on every breath.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, auto_breath_points, midi_to_hz, plan_song, singer_preset};
use chimera::voice::human_voice::{HumanVoice, LUNG_KNEE, SourcePatch};

fn solo() -> SongOptions {
    let s = singer_preset("solo");
    SongOptions {
        body: BodyMix::FEMALE, bpm: 120., t0: 0.3, vibrato: 35., style: "solo".into(), natural: s.natural,
        support: s.support, openness: s.openness, posture: Some(s.posture), meter: 4., accent: s.accent,
        register: s.register, pitch_adapt: s.pitch_adapt, catch_breath: s.catch_breath,
        lungs: s.lungs, vibrato_shape: s.vibrato_shape, ..Default::default()
    }
}

fn repeated() -> Vec<SungNote> {
    let mut syl = word_syllables("あ").remove(0);
    syl.word_end = true;
    vec![SungNote { midi: 64., beats: 1., syl }; 72]
}

#[test]
fn light_catches_sustain_a_long_run_on_the_beat() {
    let o = solo();
    let notes = repeated();
    let plan = plan_song(&notes, &o);
    assert_eq!(plan.segments.len(), notes.len());
    for (i, s) in plan.segments.iter().enumerate() {
        assert!((s.t0 - (o.t0 + 0.5 * i as f64)).abs() < 1e-7);
    }
    // The CLI defaults, female E4. At six-second intervals the voice spent almost
    // all its air, with mean voicing 0.13 over the last four full seconds.
    check_air(&plan, &o);
}

fn check_air(plan: &chimera::phonetics::Plan, o: &SongOptions) {
    let mut v = HumanVoice::new(48000., o.body.body(), 2);
    let s = singer_preset("solo");
    v.set_source(&SourcePatch {
        f0: Some(midi_to_hz(64.)), pressure: Some(9.), tension: Some(0.55), natural: Some(o.natural),
        lungs: Some(o.lungs), lung_support: Some(o.support), raw: Some(s.raw), strain: Some(s.strain),
        vibrato_pulse: Some(s.vibrato_pulse), ..Default::default()
    });
    v.schedule(&plan.gestures);
    let mut low = 1.0_f64;
    let mut tail = 0.;
    for i in 0..3600 {
        v.render(&mut [0.; 480]);
        low = low.min(v.lung_volume());
        if (3100..3500).contains(&i) {
            tail += v.glottis.voicing / 400.;
        }
    }
    assert!(low > LUNG_KNEE && tail > 0.75, "min lung volume {low}, end voicing {tail}");
}

#[test]
fn a_quick_catch_can_use_the_closure_before_a_voiceless_stop() {
    // A comma every six seconds forces catches before /k/. The pressure used
    // to rise before the closure and the last four seconds lost nearly 17 dB.
    let o = solo();
    let mut notes = repeated();
    for (i, n) in notes.iter_mut().enumerate() {
        if i % 2 == 0 {
            n.syl = word_syllables("か").remove(0);
            n.syl.word_end = true;
        }
        n.syl.phrase_end = (i + 1) % 12 == 0;
    }
    let plan = plan_song(&notes, &o);
    assert_eq!(plan.segments.len(), 108);
    for (i, segs) in plan.segments.chunks_exact(3).enumerate() {
        let beat = o.t0 + i as f64;
        assert_eq!(segs[0].ipa, "k");
        assert!((segs[0].t1 - (beat - 0.05)).abs() < 1e-7);
        assert!((segs[2].t0 - (beat + 0.5)).abs() < 1e-7);
    }
    check_air(&plan, &o);
}

#[test]
fn only_a_voiceless_stop_can_wait_to_build_pressure() {
    let o = solo();
    for (kana, delay) in [("か", true), ("た", true), ("ぱ", true), ("だ", false), ("さ", false), ("あ", false)] {
        let mut notes = repeated();
        for part in notes.chunks_mut(4) {
            part[0].syl = word_syllables(kana).remove(0);
            part[3].syl.phrase_end = true;
        }
        let no_limit = SongOptions { lungs: 0., ..o.clone() };
        let before = plan_song(&notes, &no_limit);
        let after = plan_song(&notes, &o);
        assert_eq!(before.segments, after.segments);
        // Absent targets are NaNs in memory. Compare the plans on the wire.
        let brief = |opts| serde_json::to_vec(&plan_song(&notes[..8], opts)).unwrap();
        assert!(brief(&o) == brief(&no_limit), "a short {kana} phrase changed");
        let first_drive = |p: &chimera::phonetics::Plan| {
            p.gestures.iter().find(|g| g.t0 > 2. && g.label_str() == "breath" && g.ramp_in == 0.04).unwrap().t0
        };
        let shift = first_drive(&after) - first_drive(&before);
        assert_eq!(shift > 0.0, delay, "{kana} shift {shift}");
        assert!(shift <= 0.040001);
        if delay {
            let stop = after.segments.iter().find(|s| s.t0 > 2.).unwrap();
            assert!(first_drive(&after) <= stop.t1 - 0.019999);
        }
    }
}

#[test]
fn finite_air_does_not_move_written_boundaries_or_interrupt_a_hold() {
    let mut o = solo();
    let mut notes = repeated();
    let old = vec![11, 23, 35, 47, 59];
    let finite = auto_breath_points(&notes, &o);
    assert!(finite.len() > old.len());
    assert_eq!(finite[0], 11);
    for field in ["natural", "lungs"] {
        let mut json = serde_json::to_value(&o).unwrap();
        json.as_object_mut().unwrap().remove(field);
        let legacy: SongOptions = serde_json::from_value(json).unwrap();
        assert_eq!(auto_breath_points(&notes, &legacy), old);
    }
    o.catch_breath = 0.;
    assert!(auto_breath_points(&notes, &o).is_empty());
    o.catch_breath = solo().catch_breath;
    for phrase in notes.chunks_mut(12) {
        phrase.last_mut().unwrap().syl.phrase_end = true;
    }
    assert!(auto_breath_points(&notes[..12], &o).is_empty());
    let written = plan_song(&notes, &SongOptions { lungs: 0., ..o.clone() });
    let planned = plan_song(&notes, &o);
    let added = auto_breath_points(&notes, &o);
    assert!(!added.is_empty() && added[0] >= 12);
    assert_eq!(planned.end, written.end);
    assert_eq!(planned.segments.len(), written.segments.len());
    for (k, (a, b)) in planned.segments.iter().zip(&written.segments).enumerate() {
        assert!((a.t0 - b.t0).abs() < 1e-8);
        if !added.contains(&k) || notes[k].syl.phrase_end {
            assert!((a.t1 - b.t1).abs() < 1e-8);
        }
    }
    for note in &mut notes {
        note.syl.phrase_end = false;
        note.beats = 0.25;
    }
    assert!(auto_breath_points(&vec![notes[0].clone(); 288], &o).is_empty());
    for note in &mut notes[1..] {
        note.syl.melisma = Some(true);
        note.beats = 1.;
    }
    assert!(auto_breath_points(&notes, &o).is_empty());
}

#[test]
fn a_bar_line_before_a_long_stop_can_be_a_bad_place_to_breathe() {
    // か on every downbeat left only ~30 ms to draw air after the reaction.
    let mut notes = repeated();
    for n in notes.iter_mut().step_by(2) {
        n.syl = word_syllables("か").remove(0);
        n.syl.word_end = true;
    }
    let points = auto_breath_points(&notes, &solo());
    assert_eq!(points[0], 10);
    assert!(points.iter().all(|&i| notes[i + 1].syl.onset.is_empty()), "{points:?}");
}

#[test]
fn a_short_budget_takes_the_first_available_word_end_even_between_bars() {
    let mut o = solo();
    o.bpm = 110.;
    let notes = repeated();
    let points = auto_breath_points(&notes, &o);
    assert!(points.len() > 8, "{points:?}");
    // Four beats is 2.18 s here, the first legal catch once the reserve is low.
    assert!(points.windows(2).rev().take(4).all(|p| p[1] - p[0] == 4), "{points:?}");
}

#[test]
fn long_songs_with_enough_air_between_phrases_need_no_extra_breaks() {
    let mut o = solo();
    let mut notes = repeated();
    // A one-second final vowel fits the entire 300 ms catch. Four seconds
    // of singing fit in the resulting refill, but not in a 120 ms catch.
    for (i, n) in notes.iter_mut().enumerate() {
        n.beats = 2.;
        n.syl.phrase_end = i % 4 == 3;
    }
    assert!(!auto_breath_points(&notes, &o).is_empty());
    o.catch_breath = 1.;
    assert!(auto_breath_points(&notes, &o).is_empty());
    // At the same Catch setting, eight half-second notes leave less room
    // at the end of each four-second phrase. The deficit builds up.
    for (i, n) in notes.iter_mut().enumerate() {
        n.beats = 1.;
        n.syl.phrase_end = i % 8 == 7;
    }
    assert!(!auto_breath_points(&notes, &o).is_empty());
}
