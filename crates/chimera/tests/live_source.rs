//! MIDI expression can arrive between control ticks, even when it repeats every 64 samples.
use chimera::anatomy::human::BodyMix;
use chimera::control::score::{ControlKey, Gesture, Targets};
use chimera::engine::Engine;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{NoteOnOptions, plan_note_on};
use chimera::voice::human_voice::SourcePatch;

fn held_vowel() -> Engine {
    let mut e = Engine::new(48000.);
    let note = plan_note_on(&word_syllables("あ")[0], 57., &NoteOnOptions {
        body: BodyMix::MALE, tag: 2., vibrato: 54., style: "opera".into(), vibrato_shape: 1., ..Default::default()
    });
    e.set_source(&SourcePatch { natural: Some(1.), pressure: Some(9.), raw: Some(0.5), strain: Some(0.3), ..SourcePatch::NONE });
    e.schedule(&note, 0.006, false);
    e.render(&mut [0.; 402 * 64 + 13]);
    e
}

#[test]
fn repeating_pressure_off_the_control_grid_keeps_the_waveform() {
    let mut plain = held_vowel();
    let mut edited = plain.voice().clone();
    for _ in 0..250 {
        edited.set_source(&SourcePatch { pressure: Some(9.), ..SourcePatch::NONE });
        let mut a = [0.; 64];
        let mut b = [0.; 64];
        plain.render(&mut a);
        edited.render(&mut b);
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
    }
}

#[test]
fn changing_the_base_keeps_the_live_gap_and_rate_multiplier() {
    let mut e = held_vowel();
    let before = e.voice().glottis.params;
    assert!(before.hoarse > 0. && before.vibrato_rate != 6.);
    e.set_source(&SourcePatch { breathiness: Some(0.45), vibrato_rate: Some(4.), ..SourcePatch::NONE });
    let after = e.voice().glottis.params;
    assert!((after.chink - before.chink - 0.03 * (0.45 - 0.15)).abs() < 1e-12);
    assert!((after.vibrato_rate - before.vibrato_rate * 4. / 6.).abs() < 1e-12);
}

#[test]
fn changing_brightness_during_an_inhale_keeps_the_air_noise() {
    let mut e = Engine::new(48000.);
    e.set_source(&SourcePatch { lungs: Some(1.), inhale: Some(1.), ..SourcePatch::NONE });
    let notes = [0.1, 2.2].map(|t| Gesture::new(t, t + 1.2, 0.03, 0.05, 2., Targets::default().with(ControlKey::BREATH, 1.)));
    e.schedule(&notes, 0., false);
    let initial = e.voice().airway.aspiration_scale;
    for _ in 0..197 {
        e.render(&mut [0.; 480]);
    }
    let during = e.voice().airway.aspiration_scale;
    assert_ne!(initial, during);
    e.set_source(&SourcePatch { brightness: Some(0.5), ..SourcePatch::NONE });
    assert_eq!(e.voice().airway.aspiration_scale, during);
}

#[test]
fn cancelling_a_held_vibrato_restores_the_source_even_on_a_repeated_controller_value() {
    for tissue in [0.0, 1.0] {
        let mut e = Engine::new(48000.0);
        let patch = SourcePatch { tissue: Some(tissue), vibrato_depth: Some(0.0), ..SourcePatch::NONE };
        e.set_source(&patch);
        let t = Targets::default().with(ControlKey::VIBRATO, 100.0);
        e.schedule(&[Gesture::new(0., 1., 0.01, 0.01, 4., t)], 0., false);
        e.set_gate(1.);
        e.render(&mut [0.; 12000]);
        assert!(e.voice().glottis.params.vibrato_depth > 90.);
        e.stop_speech();
        e.set_source(&patch);
        e.render(&mut [0.; 512]);
        assert_eq!(e.voice().glottis.params.vibrato_depth, 0.);
    }
}
