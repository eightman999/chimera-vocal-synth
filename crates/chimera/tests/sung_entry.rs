//! Singing after a silence, a comma or a new key press.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::{ControlKey, GestureScore};
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{MelismaOptions, NoteOnOptions, SongOptions, SungNote, plan_melisma, plan_note_on, plan_song};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

const FS: f64 = 48000.;
const START: f64 = 0.35;

fn note(kana: &str, midi: f64, beats: f64) -> SungNote {
    SungNote { syl: word_syllables(kana).remove(0), midi, beats }
}

fn options() -> SongOptions {
    SongOptions { body: "male".into(), bpm: 60., t0: START, natural: 1., style: "solo".into(), support: 0.85, catch_breath: 0.4, ..Default::default() }
}

fn singer(rest_hz: f64) -> HumanVoice {
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { natural: Some(1.), f0: Some(rest_hz), pressure: Some(9.), ..Default::default() });
    v
}

#[test]
fn quick_steps_release_tension_faster_than_they_add_it_but_keep_long_glides() {
    use chimera::control::score::{Gesture, Targets};
    let progress = |from: f64, to: f64, glide: f64, tissue: f64| {
        let mut v = singer(from);
        v.score_glide = glide;
        v.set_source(&SourcePatch { tissue: Some(tissue), ..SourcePatch::NONE });
        v.set_gate(1.0);
        // Let the glide from the idle 110 Hz settle even at 150 ms.
        let step = |a, b, hz| Gesture::new(a, b, 0.0, 0.0, 10.0, Targets::default().with(ControlKey::F0, hz));
        v.schedule(&[step(0.0, 1.5, from), step(1.5, 1.8, to)]);
        v.render(&mut vec![0.; (1.50 * FS) as usize]);
        let start = v.glottis.params.f0;
        assert!((start / from - 1.0).abs() < 0.02);
        v.render(&mut vec![0.; (0.03 * FS) as usize]);
        assert!(v.glottis.voicing > 0.95);
        (v.glottis.params.f0 / start).log2() / (to / start).log2()
    };
    let up = progress(165.0, 330.0, 0.03, 1.0);
    let down = progress(330.0, 165.0, 0.03, 1.0);
    let slow = progress(330.0, 165.0, 0.15, 1.0);
    let prior = progress(330.0, 165.0, 0.03, 0.0);
    eprintln!("progress at 30 ms: up {up}, down {down}, long {slow}, prior {prior}");
    assert!(down > up && up > prior && down < 0.85);
    assert!((0.14..0.22).contains(&slow));
}

#[test]
fn a_silent_start_prepares_the_pitch_without_erasing_the_scoop() {
    let p = plan_song(&[note("あ", 69., 1.)], &options());
    let error = |rest_hz, glide| {
        let mut v = singer(rest_hz);
        v.score_glide = glide;
        v.schedule(&p.gestures);
        v.render(&mut vec![0.; ((START + 0.020) * FS) as usize]);
        1200. * (v.glottis.f0_now / 440.).log2()
    };
    let cents = [110., 220., 440.].map(|hz| error(hz, 0.030));
    println!("20 ms into A4, starting at 110/220/440 Hz: {cents:.1?} cents");
    assert!(cents.iter().all(|x| *x < -10. && (x - cents[2]).abs() < 30.));
    assert!(error(110., 0.15) < -500., "an explicit long glide stays long");
}

#[test]
fn a_comma_does_not_silence_a_sixteenth_before_a_stop() {
    let mut first = note("あ", 57., 0.125);
    let level = |notes: &[SungNote]| {
        let mut v = singer(220.);
        v.schedule(&plan_song(notes, &options()).gestures);
        v.render(&mut vec![0.; ((START + 0.010) * FS) as usize]);
        let mut samples = [0.; 2304]; // 10–58 ms
        v.render(&mut samples);
        10. * (samples.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / samples.len() as f64).log10()
    };
    let together = level(&[first.clone(), note("か", 57., 0.5)]);
    first.syl.phrase_end = true;
    let separated = level(&[first.clone(), note("か", 57., 0.5)]);
    println!("first vowel, joined / separate: {together:.1} / {separated:.1} dB");
    assert!(separated > together - 6.);
    for kana in ["か", "さ", "ぱ", "し"] {
        let notes = [first.clone(), note(kana, 57., 0.5)];
        let p = plan_song(&notes, &options());
        let onset = &p.segments[1];
        assert!(onset.t0 >= START + 0.125 * 0.55 - 1e-8 && onset.t0 < START + 0.125);
        assert!(p.segments[0].t1 <= onset.t0 + 1e-8);
        assert!((p.segments[2].t0 - onset.t1).abs() < 1e-8 && onset.t1 < START + 0.125);
        let old = plan_song(&notes, &SongOptions { natural: 0., ..options() });
        assert!(old.segments[1].t0 < onset.t0);
    }
}

#[test]
fn a_comma_respects_hand_timing_and_the_next_beat() {
    let mut first = note("あ", 57., 0.125);
    first.syl.phrase_end = true;
    let mut second = note("か", 57., 0.125);
    second.syl.onset[0].dur = Some(0.040);
    second.syl.phrase_end = true;
    let p = plan_song(&[first, second, note("さ", 57., 0.5)], &options());
    assert!((p.segments[1].t0 - (START + 0.125 - 0.040 - 0.050)).abs() < 1e-8);
    assert!((p.segments[2].t0 - (START + 0.125 - 0.050)).abs() < 1e-8);
    assert!((p.segments[3].t0 - (START + 0.250 - 0.45 * 0.125)).abs() < 1e-8);
}

#[test]
fn live_vibrato_swells_from_straight_tone_even_after_a_depth_edit() {
    let syllable = note("あ", 57., 1.).syl;
    let on = NoteOnOptions { tag: 2., vibrato_shape: 1., style: "opera".into(), ..Default::default() };
    let legato = MelismaOptions { tag: on.tag, vibrato_shape: 1., style: on.style.clone(), ..Default::default() };
    for gestures in [plan_note_on(&syllable, 57., &on), plan_melisma(60., &legato)] {
        let mut score = GestureScore::new();
        score.add_all(&gestures);
        score.set_vibrato(40.);
        let depth = |t| {
            let b = score.blend(ControlKey::VIBRATO, t);
            b.weight * b.value / (b.weight + 0.05)
        };
        let start = gestures.iter().find(|g| g.targets.has(ControlKey::VIBRATO)).unwrap().t0 - 0.22;
        let d = [0., 0.070, 0.22].map(|dt| depth(start + dt));
        println!("live depth: {d:.1?} cents");
        assert!(d[0] < 15. && (30.0..35.0).contains(&d[1]) && d[2] > 64.);
        score.release(on.tag + 1., start + 0.05);
        assert_eq!(score.blend(ControlKey::VIBRATO, start + 0.4).weight, 0.);
    }
}

#[test]
fn the_first_pressure_rise_and_contact_are_independently_timed() {
    let sing = |onset| {
        let mut v = singer(220.);
        v.set_source(&SourcePatch { onset: Some(onset), ..SourcePatch::NONE });
        v.set_gate(1.);
        let mut out = vec![0.; 480 * 24];
        let mut gate = vec![];
        for c in out.chunks_mut(480) {
            v.render(c);
            gate.push((v.gate, v.glottis.voicing));
        }
        assert!(out.iter().all(|x| x.is_finite()));
        let rms = |a: usize, b: usize| (out[48 * a..48 * b].iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / (48 * (b - a)) as f64).sqrt();
        (gate, rms(23, 55), rms(150, 230))
    };
    let (late, air, a) = sing(-1.);
    let (usual, plain, b) = sing(0.);
    let (early, firm, c) = sing(1.);
    println!("first 23-55 ms: {air:.5} {plain:.5} {firm:.5}, after 150ms: {a:.5} {b:.5} {c:.5}");
    assert!(early[1].0 > usual[1].0 + 0.15 && early[1].1 < usual[1].1);
    assert!(late[2].1 < 0.2 && usual[2].1 > 0.6);
    assert!(air < plain * 0.6 && firm > plain);
    for (gate, level) in [(late, a), (early, c)] {
        assert!(gate[17].1 > 0.99 && (level / b - 1.).abs() < 0.05);
    }
}

#[test]
fn a_held_note_does_not_restart_its_attack_on_a_live_edit() {
    let mut v = singer(220.);
    v.set_gate(1.);
    v.render(&mut [0.; 9600]);
    v.set_source(&SourcePatch { onset: Some(-1.), ..SourcePatch::NONE });
    v.render(&mut [0.; 1440]);
    assert!(v.glottis.voicing > 0.99);
    v.set_gate(0.);
    v.render(&mut [0.; 19200]);
    v.set_gate(1.);
    v.render(&mut [0.; 1440]);
    assert!(v.glottis.voicing < 0.2);
}

#[test]
fn mixed_voice_follows_pressure_on_a_fixed_pitch_and_respects_falsetto() {
    use chimera::control::score::{Gesture, Targets};
    let mut v = singer(360.);
    v.set_gate(1.);
    v.schedule(&[Gesture::new(0., 2., 0., 0., 3., Targets::default().with(ControlKey::REGISTER, 0.95))]);
    let mut head = |chest, pressure, falsetto| {
        v.set_source(&SourcePatch { chest: Some(chest), pressure: Some(pressure), falsetto: Some(falsetto), ..SourcePatch::NONE });
        v.render(&mut [0.; 14400]);
        v.glottis.params.register
    };
    let (auto, mixed, soft, forced) = (head(0., 10., 0.), head(1., 10., 0.), head(1., 5., 0.), head(1., 10., 0.97));
    println!("head portion: {auto:.3}, {mixed:.3}, {soft:.3}, {forced:.3}");
    assert!(auto > 0.9 && mixed < 0.25 && soft > 0.9 && forced > 0.96);
}

#[test]
fn a_phrase_can_approach_the_note_from_either_side_without_drifting_off_key() {
    use chimera::anatomy::human::{BodyMix, BodyTraits};
    use chimera::math::midi_to_hz;
    let make = |vowel, take| {
        let body = BodyMix::MALE.with_traits(BodyTraits { take, ..Default::default() });
        let p = plan_song(&[note(vowel, 60., 1.)], &SongOptions { body, ..options() });
        let mut score = GestureScore::new();
        score.add_all(&p.gestures);
        let offset = |t| 1200. * (score.blend(ControlKey::F0, START + t).value / midi_to_hz(60.)).log2();
        assert!(offset(0.20).abs() < 0.01);
        offset(0.)
    };
    let entries: Vec<_> = (0..10).map(|take| make("あ", take as f64)).collect();
    assert!(entries.iter().any(|&x| x < -30.) && entries.iter().any(|&x| x > 30.), "{entries:?}");
    assert!(entries.iter().all(|x| x.abs() < 75.));
    assert_eq!(entries[0], make("あ", 0.));
    assert!(make("い", 0.) > entries[0] + 10.);
}

/// Without headroom an E5 /e/ barely changes in level even with a
/// substantial swell. Compare the same physical performance through
/// the default output and through a channel with 24 dB to spare.
#[test]
fn a_sustained_solo_keeps_its_dynamics_at_default_output_gain() {
    use chimera::phonetics::sing::{midi_to_hz, singer_preset};
    for (body, midi, kana) in [("female", 76., "え"), ("male", 57., "あ")] {
        let ps = singer_preset("solo");
        let o = SongOptions {
            body: body.into(), t0: 0.3, vibrato: 35., support: ps.support,
            openness: ps.openness, meter: 4., accent: ps.accent, posture: Some(ps.posture),
            register: ps.register, pitch_adapt: ps.pitch_adapt, lungs: ps.lungs,
            vibrato_shape: ps.vibrato_shape, ..options()
        };
        let mut v = HumanVoice::new(FS, o.body.body(), 2);
        v.set_source(&SourcePatch {
            f0: Some(midi_to_hz(midi)), pressure: Some(9.), tension: Some(0.55),
            natural: Some(1.), vibrato_pulse: Some(ps.vibrato_pulse), lungs: Some(ps.lungs),
            lung_support: Some(ps.support), strain: Some(ps.strain), raw: Some(ps.raw),
            ..Default::default()
        });
        v.schedule(&plan_song(&[note(kana, midi, 1.5)], &o).gestures);
        let mut quiet = v.clone();
        quiet.output_gain /= 16.;
        let (mut a, mut b) = (vec![0.; 96_000], vec![0.; 96_000]);
        v.render(&mut a);
        quiet.render(&mut b);
        let difference = |(a, b): (&[f32], &[f32])| {
            let energy = |s: &[f32]| s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            10. * (energy(a) / (256. * energy(b))).log10().abs()
        };
        let peak = a.iter().fold(0.0_f32, |p, x| p.max(x.abs()));
        let loss = a[24_000..81_600].chunks_exact(1920)
            .zip(b[24_000..81_600].chunks_exact(1920))
            .map(difference).fold(0.0, f64::max);
        println!("{body} {kana}: peak {peak:.2}, worst 40 ms change {loss:.2} dB");
        assert!(peak > 0.25 && peak < 0.96 && loss < 0.7);
    }
}
