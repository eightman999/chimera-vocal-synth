//! `VoiceSource::softness`: a softer, darker voice. At 1 the tract's upper formants are damped by
//! the high-frequency loss (`AirwayNetwork::set_hf_loss`, multiple 12 at 3 kHz), the folds open
//! longer, the posterior gap widens and the breath noise is turned down. At 0 it is the voice as
//! before: that is the golden tests passing untouched, so nothing here re-checks it.
use chimera::airway::frequency::{Peak, find_peaks, transfer_function};
use chimera::analysis::fft::{Fft, hann};
use chimera::anatomy::human::{ArticKey, BodyMix, BodyName, NEUTRAL, rest_tip};
use chimera::engine::Engine;
use chimera::math::{js_max, log10, midi_to_hz};
use chimera::phonetics::english::EnglishG2P;
use chimera::phonetics::mandarin::MandarinLexicon;
use chimera::phonetics::planner::sung_vowel_artic;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::phonetics::syllables::{Lang, lyrics_in};
use chimera::voice::human_airway::HumanAirway;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

// ---- 1. the bandwidths the loss is for

/// The formant peaks of a sung vowel with the glottis closed, from the transfer function to the
/// lips and nose, with the high-frequency loss at this multiple (3 kHz corner).
fn closed_glottis_peaks(body: &str, vowel: &str, hf_loss: f64) -> Vec<Peak> {
    let freqs: Vec<f64> = (0..3980).map(|i| 100.0 + 2.5 * i as f64).collect();
    let b: BodyMix = body.into();
    let patch = sung_vowel_artic(vowel, b, 1.0).expect("a sung vowel");
    let mut p = patch.clone();
    if p.get(ArticKey::TtX).is_none() {
        let g = |k: ArticKey| patch.get(k).unwrap_or(NEUTRAL.get(k));
        let tip = rest_tip(g(ArticKey::Jaw), g(ArticKey::TbX), g(ArticKey::TbY));
        p.set(ArticKey::TtX, tip.x);
        p.set(ArticKey::TtY, tip.y);
    }
    let mut air = HumanAirway::new(96000.0, b.body());
    air.net.set_hf_loss(hf_loss, 3000.0);
    air.apply(&p.apply_to(&NEUTRAL), 0.0);
    let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    find_peaks(&freqs, &tf.mag, 150.0)
}

fn show(p: &[Peak]) -> String {
    p.iter().filter(|p| p.freq < 4500.0).map(|p| format!("{:.0}({:.0})", p.freq, p.bw)).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_loss_widens_the_upper_formants_and_leaves_f1_f2() {
    // Measured closed-glottis bandwidths are about 75 Hz at 2.3 kHz (Fujimura & Lindqvist 1971;
    // Hawks & Miller 1995). Without the loss the model's third formant of /u/ and /o/ rang with
    // 12-15 Hz.
    for body in ["male", "female"] {
        for vowel in ["a", "i", "u", "e", "o"] {
            let off = closed_glottis_peaks(body, vowel, 0.0);
            let on = closed_glottis_peaks(body, vowel, 12.0);
            println!("{body} /{vowel}/ off: {}", show(&off));
            println!("{body} /{vowel}/ on:  {}", show(&on));
            for i in 0..2 {
                let shift = (on[i].freq - off[i].freq).abs() / off[i].freq;
                assert!(shift < 0.01, "{body} /{vowel}/ F{}: {:.0} Hz with the loss, {:.0} without", i + 1, on[i].freq, off[i].freq);
            }
            if vowel == "u" || vowel == "o" {
                // (/o/ is sung with open lips, which widen it to 41-62 Hz by themselves)
                assert!(vowel == "o" || off[2].bw < 25.0, "{body} /{vowel}/ F3 without the loss: {:.0} Hz at {:.0} Hz (the defect it fixes)", off[2].bw, off[2].freq);
                assert!(on[2].bw >= 40.0, "{body} /{vowel}/ F3 with the loss: {:.0} Hz at {:.0} Hz", on[2].bw, on[2].freq);
            }
        }
    }
}

// ---- 2. the voice holds at any device rate

/// A held "ah" from the start button at softness 1: two seconds at this output rate, its RMS over
/// the second (as `the_voice_holds` tests in tests/engine.rs).
fn held_soft_voice_rms(fs: f64, body: BodyName) -> f64 {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_source(&SourcePatch { softness: Some(1.0), ..Default::default() });
    e.set_gate(1.0);
    let mut out = vec![0.0f32; 2 * fs as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    let tail = &out[fs as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{body:?} at {fs} Hz, softness 1: the voice went NaN");
    (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt()
}

#[test]
fn the_soft_voice_holds_at_any_device_rate() {
    // the bounds of `the_voice_holds_at_a_bluetooth_headsets_sample_rate` (male) and
    // `the_voice_holds_for_a_child_at_low_device_rates` (child), the female body with the male's
    for (body, lo, hi) in [(BodyName::Male, 0.5, 2.0), (BodyName::Female, 0.5, 2.0), (BodyName::Child, 0.67, 1.5)] {
        let reference = held_soft_voice_rms(48000.0, body);
        for fs in [16000.0, 22050.0, 24000.0, 32000.0, 44100.0, 96000.0] {
            let rms = held_soft_voice_rms(fs, body);
            println!("{body:?} softness 1 at {fs} Hz: RMS {rms:.4} (48 kHz {reference:.4})");
            assert!(rms > lo * reference && rms < hi * reference, "{body:?} at {fs} Hz, softness 1: RMS {rms:.4}, 48 kHz {reference:.4}");
        }
    }
}

// ---- 3. the stability cap

/// さくら as `chimera render notes` sings it (48 kHz, 2× oversampled, gain 0.3), female, with the
/// high-frequency loss set on the network at this multiple (0: off), softness otherwise 0.
fn sakura(hf_loss: f64) -> Vec<f32> {
    const FS: f64 = 48000.0;
    let notes: [[f64; 2]; 22] = [
        [57.0, 1.0], [57.0, 1.0], [59.0, 2.0], [57.0, 1.0], [57.0, 1.0], [59.0, 2.0], [57.0, 1.0], [59.0, 1.0], [60.0, 1.0], [59.0, 1.0], [57.0, 1.0],
        [59.0, 0.5], [57.0, 0.5], [53.0, 2.0], [52.0, 1.0], [48.0, 1.0], [52.0, 1.0], [53.0, 1.0], [52.0, 1.0], [52.0, 0.5], [48.0, 0.5], [47.0, 2.0],
    ];
    let syl = lyrics_in("さくら さくら、やよいの そらーわ、みわたす かぎーり。", &EnglishG2P::new(), &MandarinLexicon::new(), Lang::En);
    assert_eq!(syl.len(), notes.len());
    let phrase: Vec<SungNote> = notes.iter().zip(&syl).map(|(n, s)| SungNote { midi: n[0], beats: n[1], syl: s.clone() }).collect();
    let plan = plan_song(&phrase, &SongOptions { body: "female".into(), bpm: 112.0, t0: 0.3, vibrato: 35.0, ..Default::default() });
    let mut v = HumanVoice::new(FS, BodyName::Female.body(), 2);
    v.set_source(&SourcePatch { f0: Some(midi_to_hz(notes[0][0])), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), lungs: Some(0.0), lung_support: Some(0.0), vibrato_pulse: Some(0.0), ..Default::default() });
    v.output_gain *= 0.3;
    v.airway.net.set_hf_loss(hf_loss, 3000.0);
    v.schedule(&plan.gestures);
    let mut out = vec![0.0f32; (FS * (plan.end + 0.4)).round() as usize];
    for block in out.chunks_mut(128) {
        v.render(block);
    }
    out
}

/// RMS (dB) over 10 ms windows.
fn envelope_db(x: &[f32]) -> Vec<f64> {
    x.chunks(480).map(|w| 10.0 * log10(w.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / w.len() as f64 + 1e-20)).collect()
}

#[test]
fn a_heavy_loss_stays_stable_on_the_female_voice() {
    // Taking the loss's inductor out of the branch inertance raises the wave speed above the corner.
    // With a fixed cap of half the inertance the female voice at multiple 20 burst 24 dB over its
    // envelope 8.88 s into this melody; the cap on the local Courant number keeps it quiet.
    let off = envelope_db(&sakura(0.0));
    let loudest = off.iter().cloned().fold(f64::MIN, f64::max);
    for m in [20.0, 40.0] {
        let on_audio = sakura(m);
        assert!(on_audio.iter().all(|x| x.is_finite()), "multiple {m}: NaN");
        let on = envelope_db(&on_audio);
        // where the voice sounds (within 50 dB of its loudest), how far the loss lifts the envelope
        let (mut worst, mut at) = (f64::MIN, 0usize);
        for (i, (a, b)) in on.iter().zip(&off).enumerate() {
            let d = a - js_max(*b, loudest - 50.0);
            if d > worst {
                worst = d;
                at = i;
            }
        }
        println!("female, multiple {m}: the envelope at most {worst:+.1} dB over the loss-off render's (at {:.2} s)", at as f64 * 0.01);
        assert!(worst < 6.0, "multiple {m}: a burst {worst:+.1} dB over the loss-off envelope at {:.2} s", at as f64 * 0.01);
    }
}

// ---- 6. what softness does to the sound

/// A held sung /a/ at this softness: (energy in 1-5 kHz over 0-500 Hz in dB, mean glottal flow
/// in cm³/s), over the second second.
fn held_a(body: BodyName, f0: f64, softness: f64) -> (f64, f64) {
    const FS: f64 = 48000.0;
    let mut v = HumanVoice::new(FS, body.body(), 2);
    let b: BodyMix = body.into();
    v.set_articulation(&sung_vowel_artic("a", b, 1.0).expect("/a/"), None);
    v.set_source(&SourcePatch { f0: Some(f0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), drift: Some(0.0), softness: Some(softness), ..Default::default() });
    v.set_gate(1.0);
    let mut warm = vec![0.0f32; FS as usize];
    for block in warm.chunks_mut(128) {
        v.render(block);
    }
    let n = 32768;
    let mut out = vec![0.0f32; n];
    let gp = v.airway.glottis_port;
    let mut flow = 0.0;
    for s in out.chunks_mut(1) {
        v.render(s);
        flow += v.airway.net.u[gp];
    }
    let fft = Fft::new(n);
    let w = hann(n);
    let mut re: Vec<f64> = out.iter().zip(&w).map(|(x, w)| *x as f64 * w).collect();
    let mut im = vec![0.0; n];
    fft.transform(&mut re, &mut im);
    let band = |lo: f64, hi: f64| -> f64 {
        let (a, b) = ((lo * n as f64 / FS) as usize, (hi * n as f64 / FS) as usize);
        (a.max(1)..b).map(|k| re[k] * re[k] + im[k] * im[k]).sum()
    };
    let tilt = 10.0 * log10(band(1000.0, 5000.0) / band(0.0, 500.0));
    (tilt, flow / n as f64)
}

#[test]
fn softness_darkens_the_voice_and_lets_more_air_through() {
    for (body, f0) in [(BodyName::Male, 130.0), (BodyName::Female, 220.0)] {
        let (tilt0, flow0) = held_a(body, f0, 0.0);
        let (tilt1, flow1) = held_a(body, f0, 1.0);
        println!("{body:?} /a/ at {f0} Hz: 1-5 kHz re 0-500 Hz {tilt0:.1} dB → {tilt1:.1} dB at softness 1 ({:+.1} dB); mean glottal flow {flow0:.0} → {flow1:.0} cm³/s", tilt1 - tilt0);
        assert!(tilt1 - tilt0 <= -1.5, "{body:?}: softness 1 changed the 1-5 kHz balance by {:+.1} dB", tilt1 - tilt0);
        assert!(flow1 > flow0, "{body:?}: mean glottal flow {flow0:.1} at softness 0, {flow1:.1} at 1");
    }
}

// ---- 5. no denormals with the loss on

fn run(e: &mut Engine, seconds: f64) {
    let mut buf = [0.0f32; 128];
    for _ in 0..(seconds * 48000.0 / 128.0) as usize {
        e.render(&mut buf);
    }
}

/// As tests/denormals.rs, at softness 1: the loss's state decays with the flow and must be zeroed
/// with it.
fn assert_no_denormal_states_when_soft(disturb: fn(&mut Engine)) {
    let mut e = Engine::new(48000.0);
    e.set_source(&SourcePatch { softness: Some(1.0), ..Default::default() });
    e.set_gate(1.0);
    run(&mut e, 1.0);
    disturb(&mut e);
    for second in 1..=30 {
        run(&mut e, 1.0);
        assert_eq!(e.denormal_states(), 0, "softness 1: denormal states {second} s later");
    }
    println!("softness 1: no denormal states over 30 s");
}

#[test]
fn no_denormal_states_after_velum_lowered_then_raised_when_soft() {
    use chimera::anatomy::human::ArticPatch;
    assert_no_denormal_states_when_soft(|e| {
        e.set_artic(&ArticPatch::default().with(ArticKey::Velum, 0.6), Some(false));
        run(e, 2.0);
        e.set_artic(&ArticPatch::default().with(ArticKey::Velum, 0.0), Some(false));
    });
}

#[test]
fn no_denormal_states_after_breath_let_go_when_soft() {
    assert_no_denormal_states_when_soft(|e| e.set_gate(0.0));
}
