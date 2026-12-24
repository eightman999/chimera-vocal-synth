//! #168: depth changes reach a held note. #15: a straight attack stays straight during an edit.
use chimera::control::singer::Singer;
use chimera::engine::Engine;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::phonetics::{Segment, Syllable};

/// The spread (cents, max − min) of the pitch over the next second.
fn pitch_spread(e: &mut Engine) -> f64 {
    let mut buf = vec![0f32; 48000];
    for block in buf.chunks_mut(128) {
        e.render(block);
    }
    let hz: Vec<f64> = buf
        .windows(1536)
        .step_by(480)
        .map(|w| {
            let frame: Vec<f64> = w.iter().map(|&x| x as f64).collect();
            chimera::analysis::pitch::yin_pitch(&frame, 48000.0, Default::default()).f0
        })
        .collect();
    // an unvoiced frame reads as 0 Hz, which would make the spread infinite
    let voiced: Vec<f64> = hz.iter().copied().filter(|&f| f > 0.0).collect();
    assert!(voiced.len() * 10 >= hz.len() * 9, "only {} of {} frames voiced", voiced.len(), hz.len());
    let (lo, hi) = voiced.iter().fold((f64::MAX, 0f64), |(l, h), &f| (l.min(f), h.max(f)));
    let cents = 1200.0 * (hi / lo).log2();
    assert!(cents.is_finite(), "spread {cents}");
    cents
}

#[test]
fn a_held_note_takes_a_new_vibrato_depth() {
    let mut e = Engine::new(48000.0);
    let mut singer = Singer::new();
    singer.vibrato = 0.0;
    singer.note_on(&mut e, 57, 96.0);
    pitch_spread(&mut e);
    let straight = pitch_spread(&mut e);
    e.set_sung_vibrato(100.0);
    pitch_spread(&mut e);
    let wavering = pitch_spread(&mut e);
    assert!(wavering > straight + 80.0, "spread {straight:.0} cents, then {wavering:.0}");
}

/// The sung vowel starts straight even if the performer turns the depth up from zero.
#[test]
fn a_planned_vowel_can_bloom_after_its_attack() {
    let syl = Syllable { nucleus: Segment::new("ɑ"), ..Default::default() };
    let note = SungNote { midi: 57.0, beats: 2.0, syl };
    let o: SongOptions = serde_json::from_str(r#"{"body":"male","bpm":60,"t0":0.3,"vibrato":0,"vibratoBloom":true}"#).unwrap();
    let mut e = Engine::new(48000.0);
    e.schedule(&plan_song(&[note], &o).gestures, 0.0, true);
    let render_to = |e: &mut Engine, vowel_ms: usize| {
        let frame = (e.voice().clock * 48000.0).round() as usize;
        e.render(&mut vec![0.0; (300 + vowel_ms) * 48 - frame]);
        e.voice().glottis.params.vibrato_depth
    };
    render_to(&mut e, 50);
    e.set_sung_vibrato(60.0);
    let early = render_to(&mut e, 150);
    assert!(early.abs() < 0.01, "early depth {early} cents");
    let middle = render_to(&mut e, 370); // halfway through the rise
    assert!((28.0..32.0).contains(&middle), "middle depth {middle} cents");
    let full = render_to(&mut e, 600);
    assert!((59.0..60.0).contains(&full), "full depth {full} cents");
}

#[test]
fn the_previous_vibrato_ends_before_a_new_vowel_attacks() {
    use chimera::control::score::{ControlKey, GestureScore};

    let note = |midi, vowel| SungNote {
        midi,
        beats: 1.0,
        syl: Syllable { nucleus: Segment::new(vowel), ..Default::default() },
    };
    let o = SongOptions { bpm: 60.0, t0: 0.3, vibrato: 60.0, vibrato_bloom: true, ..Default::default() };
    let plan = plan_song(&[note(57.0, "ɑ"), note(60.0, "i")], &o);
    let mut score = GestureScore::new();
    score.add_all(&plan.gestures);
    let depth = |t| score.blend(ControlKey::VIBRATO, t).value;
    assert_eq!(depth(1.1), 60.0);
    assert_eq!(depth(1.33), 0.0);
    assert_eq!(depth(1.9), 60.0);
}
