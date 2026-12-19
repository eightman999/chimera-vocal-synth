//! The depth at the folds, including the voice's resting weight, must follow the
//! planned bloom. A single depth target with a rising weight is almost a step.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::ControlKey;
use chimera::phonetics::Plan;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::voice::human_voice::HumanVoice;

fn options() -> SongOptions {
    SongOptions {
        body: "male".into(),
        bpm: 60.0,
        t0: 0.5,
        vibrato: 40.0,
        style: "classical".into(),
        vibrato_shape: 1.0,
        ..Default::default()
    }
}

fn notes(text: &str, beats: f64) -> Vec<SungNote> {
    word_syllables(text).into_iter().map(|syl| SungNote { midi: 57.0, beats, syl }).collect()
}

fn depth_at(v: &mut HumanVoice, t: f64) -> f64 {
    while v.clock < t {
        v.render(&mut [0.0; 32]);
    }
    v.glottis.params.vibrato_depth
}

#[test]
fn shaped_vibrato_reaches_half_depth_halfway_through_the_bloom() {
    for late in [0.0, 0.6] {
        let o = SongOptions { vibrato_late: Some(late), ..options() };
        let p = plan_song(&notes("あ", 2.0), &o);
        let g = p.gestures.iter().find(|g| g.targets.get(ControlKey::VIBRATO).is_some_and(|d| d > 0.0)).unwrap();
        let mut v = HumanVoice::new(48000.0, BODY_MALE, 2);
        v.schedule(&p.gestures);
        let onset = depth_at(&mut v, o.t0);
        let mid = depth_at(&mut v, g.t0 - g.ramp_in * 0.5);
        let full = depth_at(&mut v, g.t0);
        println!("late {late}: onset {onset:.2}, midpoint {mid:.2}, full {full:.2} cents");
        assert!(full > 30.0);
        assert!(onset < 0.3 * full);
        assert!((mid / full - 0.5).abs() < 0.02);
    }
}

#[test]
fn only_a_tied_pitch_continues_the_shaped_bloom() {
    let o = options();
    let mut tied = notes("あー", 0.25);
    let sings = |p: Plan| p.gestures.iter().any(|g| g.targets.get(ControlKey::VIBRATO).is_some_and(|d| d > 0.0));
    assert!(sings(plan_song(&tied, &o)));
    assert!(!sings(plan_song(&tied, &SongOptions { vibrato_shape: 0.0, ..options() })));
    assert!(!sings(plan_song(&notes("あか", 0.25), &o)));
    tied[1].midi += 1.0;
    assert!(!sings(plan_song(&tied, &o)));
}

#[test]
fn a_turn_on_the_first_note_still_interrupts_a_tied_bloom() {
    let o = SongOptions { kobushi: Some(1.0), fall: Some(1.0), ..options() };
    let p = plan_song(&notes("あー", 1.0), &o);
    let mut v = HumanVoice::new(48000.0, BODY_MALE, 2);
    v.schedule(&p.gestures);
    for label in ["kobushi", "fall"] {
        let at = p.gestures.iter().find(|g| g.label_str() == label).unwrap().t0;
        assert!(depth_at(&mut v, at - 0.4) > 25.0);
        assert!(depth_at(&mut v, at) < 0.1);
    }
}

#[test]
fn a_new_bloom_does_not_step_on_the_previous_vowel() {
    let p = plan_song(&notes("あい", 1.0), &options());
    let mut v = HumanVoice::new(48000.0, BODY_MALE, 2);
    v.schedule(&p.gestures);
    let mut prev = depth_at(&mut v, 1.3);
    while v.clock < 1.5 {
        v.render(&mut [0.0; 32]);
        let d = v.glottis.params.vibrato_depth;
        assert!((d - prev).abs() < 3.0, "stepped from {prev} to {d} cents at {}", v.clock);
        prev = d;
    }
}
