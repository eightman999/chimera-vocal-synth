//! The live singer runs on a plugin's audio thread: once warm, notes, legato, melismas, glides and
//! releases must not allocate or free, for any body (a body between presets blends its targets).
use chimera::anatomy::human::BodyMix;
use chimera::control::singer::{Singer, syllables_from};
use chimera::engine::Engine;
use chimera::phonetics::{Segment, Syllable};
use chimera::phonetics::english::EnglishG2P;
use chimera::phonetics::sing::{NoteOnOptions, plan_note_on};
use chimera::phonetics::syllables::lyrics_to_syllables;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static FREES: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        FREES.with(|n| n.set(n.get() + 1));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn counts() -> (usize, usize) {
    (ALLOCS.with(|n| n.get()), FREES.with(|n| n.get()))
}

/// A long run of what a performer does, on every kind of syllable.
fn perform(s: &mut Singer, e: &mut Engine, buf: &mut [f32]) {
    for round in 0..4u8 {
        for k in 0..12u8 {
            let m = 48 + (k * 5 + round) % 24;
            s.note_on(e, m, 40.0 + k as f64 * 7.0);
            e.render(buf);
            match k % 4 {
                // legato into the next note, then release the older one: a glide
                0 => {
                    s.note_on(e, m + 3, 96.0);
                    e.render(buf);
                    s.note_off(e, m);
                    e.render(buf);
                    s.note_off(e, m + 3);
                }
                // the older key comes back when the newer one lifts
                1 => {
                    s.note_on(e, m + 7, 110.0);
                    e.render(buf);
                    s.note_off(e, m + 7);
                    e.render(buf);
                    s.note_off(e, m);
                }
                _ => s.note_off(e, m),
            }
            e.render(buf);
        }
        s.stop_all(e);
    }
}

#[test]
fn a_live_material_change_and_the_mechanical_source_do_not_allocate() {
    use chimera::voice::human_voice::SourcePatch;
    let mut e = Engine::new(48000.0);
    let mut buf = [0.0; 128];
    e.set_gate(1.0);
    e.render(&mut buf);
    let before = counts();
    for i in 0..250 {
        let amount = (i % 16) as f64 / 50.0;
        e.set_source(&SourcePatch {
            tissue: Some(if (110..123).contains(&i) { 0.0 } else { 1.0 }),
            natural: Some(1.0), upper_mass: Some(1.15 - amount),
            lungs: Some(1.0), abdomen: Some(0.16 + amount),
            fold_coupling: Some(0.85 + amount), rest_gap: Some(1.15 - amount),
            fold_damping: Some(0.85 + amount), fold_asymmetry: Some(amount * 0.4), ..SourcePatch::NONE
        });
        e.render(&mut buf);
    }
    assert_eq!(counts(), before);
    assert!(e.voice().glottis.tissue_state().cycles > 18);
}

#[test]
fn the_singer_does_not_allocate() {
    // clusters, diphthongs, a rhotic, an affricate, codas, melismas, a phrase end
    let lyrics = "Strengths high - - hour church, thy joy air - sixths bright. Twelfths around";
    let syllables = syllables_from(&lyrics_to_syllables(lyrics, &EnglishG2P::new()));
    assert!(syllables.iter().any(|s| s.melisma), "the lyrics must exercise melismas");
    assert!(syllables.iter().any(|s| !s.coda.is_empty()), "the lyrics must exercise codas");
    for body in [BodyMix::MALE, BodyMix::CHILD, BodyMix::new(0.4, 0.3)] {
        let mut e = Engine::new(44100.0);
        e.set_body(body);
        let mut s = Singer::new();
        s.body = body;
        let _none = s.set_syllables(syllables.clone());
        let mut buf = vec![0.0f32; 512];
        e.render(&mut buf); // warm
        let before = counts();
        perform(&mut s, &mut e, &mut buf);
        let after = counts();
        assert_eq!(after, before, "(allocations, frees) while singing with body {body:?}");
    }
}

/// Head register and pitch adaptation (resolved before the audio thread, as the posture is) plan
/// their register gestures and adapted vowels without allocating, across the passaggio.
#[test]
fn the_singer_does_not_allocate_with_register_and_pitch_adaptation() {
    use chimera::phonetics::sing::{passaggio, pitch_adapt};
    let lyrics = "Strengths high - - hour church, thy joy air - sixths bright. Twelfths around";
    let syllables = syllables_from(&lyrics_to_syllables(lyrics, &EnglishG2P::new()));
    for (body, style) in [(BodyMix::MALE, "classical"), (BodyMix::FEMALE, "pop"), (BodyMix::new(0.4, 0.3), "enka")] {
        let mut e = Engine::new(44100.0);
        e.set_body(body);
        let mut s = Singer::new();
        s.body = body;
        s.openness = 1.0;
        s.register = 1.0;
        s.passaggio = passaggio(body, style);
        s.pitch_adapt = pitch_adapt(1.0, body, style);
        let _none = s.set_syllables(syllables.clone());
        let mut buf = vec![0.0f32; 512];
        e.render(&mut buf); // warm
        let before = counts();
        perform(&mut s, &mut e, &mut buf);
        // and high up, where the register and the adaptation do something
        for m in [62u8, 66, 70, 74, 79, 84] {
            s.note_on(&mut e, m, 96.0);
            e.render(&mut buf);
            s.note_on(&mut e, m + 2, 96.0);
            e.render(&mut buf);
            s.note_off(&mut e, m);
            s.note_off(&mut e, m + 2);
            e.render(&mut buf);
        }
        let after = counts();
        assert_eq!(after, before, "(allocations, frees) while singing with body {body:?}, {style}");
    }
}

/// The longest syllable a live note can plan, legato from another: the planner's lists stay inline.
#[test]
fn the_longest_syllable_does_not_allocate() {
    let seg = |ipa: &str| Segment::new(ipa);
    let cluster: Vec<Segment> = ["s", "p", "ɹ", "t", "k", "l", "m", "f", "θ"].iter().map(|i| seg(i)).collect(); // one past the cap
    // a triphthong: an on-glide with the onset, the held vowel, an off-glide before the coda
    let syl = Syllable { text: "x".into(), onset: cluster.clone(), nucleus: seg("uaɪ"), coda: cluster, melisma: None, word_end: true, phrase_end: false, ..Default::default() };
    let mut e = Engine::new(44100.0);
    let mut s = Singer::new();
    let _ = s.set_syllables(syllables_from(&[syl.clone(), syl]));
    let mut buf = vec![0.0f32; 512];
    e.render(&mut buf);
    let before = counts();
    s.note_on(&mut e, 57, 96.0);
    e.render(&mut buf);
    s.note_on(&mut e, 59, 96.0); // legato: the previous glide and coda, this onset, this vowel
    e.render(&mut buf);
    s.note_off(&mut e, 57);
    s.note_off(&mut e, 59);
    e.render(&mut buf);
    assert_eq!(counts(), before);
}

/// The counter works: the same planning through the browser's `Vec` API is seen allocating.
#[test]
fn the_counter_sees_allocations() {
    let syl = lyrics_to_syllables("strengths", &EnglishG2P::new()).remove(0);
    let before = counts();
    let gs = plan_note_on(&syl, 57.0, &NoteOnOptions { body: BodyMix::MALE, vibrato: 30.0, tag: 2.0, legato_from: None, ..Default::default() });
    assert!(!gs.is_empty());
    assert!(counts().0 > before.0);
}

#[test]
fn a_short_key_after_small_tsu_reaches_its_vowel_without_allocating() {
    let mut e = Engine::new(48000.0);
    let mut s = Singer::new();
    let _ = s.set_syllables(syllables_from(&lyrics_to_syllables("あっきゃ", &EnglishG2P::new())));
    let mut buf = [0.0_f32; 9216]; // 192 ms per key
    e.render(&mut buf[..128]);
    let before = counts();
    for key in 55..=57 {
        s.note_on(&mut e, key, 96.0);
        if key > 55 {
            s.note_off(&mut e, key - 1);
        }
        e.render(&mut buf);
    }
    s.note_off(&mut e, 57);
    assert_eq!(counts(), before);
    let peak = buf[buf.len() / 2..].iter().fold(0.0_f32, |p, x| p.max(x.abs()));
    assert!(peak > 0.01, "missing vowel after っ: {peak}");
}

#[test]
fn notes_sound() {
    let mut e = Engine::new(44100.0);
    let mut s = Singer::new();
    let _ = s.set_syllables(syllables_from(&lyrics_to_syllables("hello there", &EnglishG2P::new())));
    let mut buf = vec![0.0f32; 22050];
    s.note_on(&mut e, 57, 96.0);
    e.render(&mut buf);
    let peak = buf.iter().fold(0.0f32, |p, x| p.max(x.abs()));
    assert!(peak > 0.01, "silent: peak {peak}");
    assert_eq!((s.sung(), s.cursor(), s.sounding_note()), (Some(0), 1, Some(57)));
    s.note_off(&mut e, 57);
    assert_eq!((s.sung(), s.sounding_note()), (None, None));
    // nothing sounds a second after the coda
    for _ in 0..2 {
        e.render(&mut buf);
    }
    let peak = buf.iter().fold(0.0f32, |p, x| p.max(x.abs()));
    assert!(peak < 1e-3, "still sounding: peak {peak}");
}

#[test]
fn growing_and_releasing_a_second_pair_of_folds_does_not_allocate() {
    use chimera::voice::human_voice::SourcePatch;
    let mut e = Engine::new(48000.0);
    let mut buf = [0.0; 128];
    e.set_source(&SourcePatch { natural: Some(1.0), tissue: Some(1.0), ..SourcePatch::NONE });
    e.set_gate(1.0);
    e.render(&mut buf);
    let before = counts();
    for growl in [0.3, 1.0, 0.0] {
        e.set_source(&SourcePatch { growl: Some(growl), ..SourcePatch::NONE });
        for _ in 0..100 {
            e.render(&mut buf);
        }
        assert_eq!(e.voice().glottis.ventricular_area().is_some(), growl > 0.0);
    }
    assert_eq!(counts(), before);
}

#[test]
fn a_moving_stereo_pair_and_body_controls_do_not_allocate_or_free() {
    use chimera::voice::{human_voice::{SourcePatch, VowelProfile}, stage::Stage};
    let mut e = Engine::new(48000.);
    e.set_source(&SourcePatch { tissue: Some(1.), natural: Some(1.), lungs: Some(1.), ..SourcePatch::NONE });
    e.set_gate(1.);
    let (mut left, mut right) = ([0.; 128], [0.; 128]);
    e.render_stereo(&mut left, &mut right);
    let parts = include_str!("../../../tools/anatomy/parts.tsv");
    let diaphragm = parts.lines().find(|r| r.starts_with("FJ3131\t")).unwrap();
    let mut values = diaphragm.split('\t').skip(4);
    let mut row = core::array::from_fn(|i| if i == 2 { 1. } else { values.next().unwrap().parse().unwrap() });
    let before = counts();
    for i in 0..128 {
        let t = i as f64 / 128.;
        // Reweight the diaphragm, with no heap traffic even during live edits.
        row[2] = 0.5 + t;
        e.voice_mut().set_vowel_dynamics(t, VowelProfile::ALL[i % VowelProfile::ALL.len()]);
        e.voice_mut().set_body_masses([row].into_iter()).unwrap();
        e.set_stage(Stage { mic: !(64..80).contains(&i), mic_x: t - 0.5,
            knees: 20. * t, lean: 10. * t, arms: 80. * t, brace: t, ..Stage::default() });
        e.render_stereo(&mut left, &mut right);
    }
    assert_eq!(counts(), before);
    assert!(left != right);
}
