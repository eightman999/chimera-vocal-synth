//! The opening vowel of a supported line. Observe the radiated sound and
//! the wall motion, without giving the folds a synthetic starting pulse.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::Plan;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song, singer_preset};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, oversample_for};

fn sustained(rate: f64, length: f64) -> HumanVoice {
    let p = singer_preset("solo");
    let o = SongOptions {
        body: BodyMix::FEMALE, t0: 0.3, bpm: 60., natural: 1., vibrato: 0.,
        style: "solo".into(), support: p.support, accent: p.accent, meter: 4.,
        openness: p.openness, posture: Some(p.posture), register: p.register,
        pitch_adapt: p.pitch_adapt, lungs: p.lungs, ..Default::default()
    };
    let note = SungNote { syl: word_syllables("あ").remove(0), midi: 60., beats: length };
    let mut v = HumanVoice::new(rate, o.body.body(), oversample_for(rate));
    v.set_source(&SourcePatch {
        natural: Some(1.), tissue: Some(1.), pressure: Some(9.), roughness: Some(0.),
        drift: Some(0.), lungs: Some(p.lungs), lung_support: Some(p.support),
        strain: Some(p.strain), raw: Some(p.raw), vibrato_pulse: Some(p.vibrato_pulse),
        ..SourcePatch::NONE
    });
    v.schedule(&plan_song(&[note], &o).gestures);
    v
}

#[test]
fn a_long_solo_does_not_wait_for_the_swell_to_reach_the_vowel() {
    for rate in [48000., 16000.] {
        let mut v = sustained(rate, 1.5);
        let mut audio = vec![0.; (1.1 * rate) as usize];
        v.render(&mut audio);
        let power = |start, end| {
            let span = &audio[(start * rate) as usize..(end * rate) as usize];
            span.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / span.len() as f64
        };
        let onset = power(0.40, 0.50);
        let body = power(0.80, 1.0);
        let gain = 10. * (onset / body).log10();
        eprintln!("{rate} Hz: onset relative to sustained {gain} dB");
        assert!(power(0., 0.20) < 1e-12 && body > 1e-5);
        assert!((-4.5..1.0).contains(&gain), "{gain} dB");
    }
}

#[test]
fn the_entry_and_the_first_working_cycles_ignore_audio_block_boundaries() {
    let mut one = sustained(44100., 1.5);
    let mut many = sustained(44100., 1.5);
    let mut a = vec![0.; 35003];
    let mut b = vec![0.; a.len()];
    one.render(&mut a);
    for chunk in b.chunks_mut(137) {
        many.render(chunk);
    }
    assert_eq!(a, b);
    assert!(many.glottis.tissue_state().cycles > 32);
}

fn solo(rate: f64) -> (HumanVoice, impl Fn(f64, f64, &str) -> Plan) {
    let p = singer_preset("solo");
    let mut body = BodyMix::MALE;
    body.traits.take = 5.;
    let line = move |start, beats, kana: &str| {
        let o = SongOptions {
            body, t0: start, bpm: 60., natural: 1., vibrato: 0.,
            style: "solo".into(), support: p.support, accent: p.accent, meter: 4.,
            openness: p.openness, posture: Some(p.posture), register: p.register,
            pitch_adapt: p.pitch_adapt, lungs: p.lungs, ..Default::default()
        };
        plan_song(&[SungNote { syl: word_syllables(kana).remove(0), midi: 55., beats }], &o)
    };
    let mut v = HumanVoice::new(rate, body.body(), oversample_for(rate));
    v.set_source(&SourcePatch {
        f0: Some(196.), natural: Some(1.), tissue: Some(1.), pressure: Some(9.), roughness: Some(0.),
        drift: Some(0.), lungs: Some(p.lungs), lung_support: Some(p.support),
        strain: Some(p.strain), raw: Some(p.raw), vibrato_pulse: Some(p.vibrato_pulse),
        ..SourcePatch::NONE
    });
    (v, line)
}

/// Two scores are submitted separately by importers at a written rest.
/// Do not let the first vowel's release hold the folds apart on the second.
#[test]
fn the_next_short_note_can_ring_across_a_score_boundary() {
    for (rate, dur, kana) in [(48000., 0.20, "あ"), (16000., 0.20, "あ"), (48000., 0.10, "さ")] {
        let beat = 0.30 + dur + 0.02;
        let (mut v, line) = solo(rate);
        let first = line(0.30, dur, "あ");
        let second = line(beat, 0.10, kana);
        // The abduction and pitch can arrive in different buffers.
        for g in first.gestures.iter().chain(&second.gestures) {
            v.schedule(std::slice::from_ref(g));
        }
        v.render(&mut vec![0.; (rate * beat).round() as usize]);
        let start = v.glottis.tissue_state().cycles;
        let mut note = vec![0.; (rate * 0.10) as usize];
        v.render(&mut note);
        let cycles = v.glottis.tissue_state().cycles - start;
        let energy = note.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / note.len() as f64;
        // 196 Hz can fit almost 20 cycles. Ask for half the note and
        // audible output so a click or a few silent cycles cannot pass.
        assert!(cycles >= 10 && energy > 1e-4, "{kana} at {rate} Hz, {cycles} cycles, mean square {energy}");
    }
}

#[test]
fn replacing_a_rest_in_place_moves_the_release_even_at_the_same_score_size() {
    let play = |direct: bool| {
        let (mut v, line) = solo(48000.);
        let first = line(0.30, 0.20, "あ");
        v.schedule(&first.gestures);
        v.schedule(&line(0.90, 0.10, "あ").gestures);
        // The first release starts at 465 ms. At 480 ms its lookahead
        // has already been read. Move the next beat from 900 to 520 ms.
        v.render(&mut vec![0.; 23040]);
        let n = v.score.size();
        let earlier = line(0.52, 0.10, "あ");
        v.score.clear();
        if direct {
            v.score.add_all(&first.gestures);
            v.score.add_all(&earlier.gestures);
        } else {
            v.schedule(&first.gestures);
            v.schedule(&earlier.gestures);
        }
        assert_eq!(v.score.size(), n);
        v.render(&mut [0.; 1920]);
        let before = v.glottis.tissue_state().cycles;
        let mut pcm = vec![0.; 4800];
        v.render(&mut pcm);
        (v.glottis.tissue_state().cycles - before, pcm)
    };
    let (expected, reference) = play(false);
    let (cycles, actual) = play(true);
    assert!(expected >= 10);
    assert_eq!(cycles, expected);
    assert!(actual == reference);
}
