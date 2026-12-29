//! The opening vowel of a supported line. Observe the radiated sound and
//! the wall motion, without giving the folds a synthetic starting pulse.
use chimera::anatomy::human::BodyMix;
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

/// Two scores are submitted separately by importers at a written rest.
/// Do not let the first vowel's release hold the folds apart on the second.
#[test]
fn the_next_short_note_can_ring_across_a_score_boundary() {
    let p = singer_preset("solo");
    let mut body = BodyMix::MALE;
    body.traits.take = 5.;
    let line = |start, beats, kana| {
        let o = SongOptions {
            body, t0: start, bpm: 60., natural: 1., vibrato: 0.,
            style: "solo".into(), support: p.support, accent: p.accent, meter: 4.,
            openness: p.openness, posture: Some(p.posture), register: p.register,
            pitch_adapt: p.pitch_adapt, lungs: p.lungs, ..Default::default()
        };
        plan_song(&[SungNote { syl: word_syllables(kana).remove(0), midi: 55., beats }], &o)
    };
    for (rate, dur, kana) in [(48000., 0.20, "あ"), (16000., 0.20, "あ"), (48000., 0.10, "さ")] {
        let beat = 0.30 + dur + 0.02;
        let first = line(0.30, dur, "あ");
        let second = line(beat, 0.10, kana);
        let mut v = HumanVoice::new(rate, body.body(), oversample_for(rate));
        v.set_source(&SourcePatch {
            f0: Some(196.), natural: Some(1.), tissue: Some(1.), pressure: Some(9.), roughness: Some(0.),
            drift: Some(0.), lungs: Some(p.lungs), lung_support: Some(p.support),
            strain: Some(p.strain), raw: Some(p.raw), vibrato_pulse: Some(p.vibrato_pulse),
            ..SourcePatch::NONE
        });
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
