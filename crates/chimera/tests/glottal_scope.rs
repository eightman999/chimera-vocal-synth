//! The strobe's OPEN reading should not depend on which part of a bass note
//! happened to fit into the most recent 1024 output samples.
use chimera::engine::Engine;
use chimera::voice::human_voice::{SCOPE_POINTS, SourcePatch, VoiceTelemetry};

#[test]
fn bass_scope_follows_whole_cycles_at_high_device_rates() {
    for rate in [48000, 96000, 192000] {
        let mut e = Engine::new(rate as f64);
        e.set_source(&SourcePatch { f0: Some(80.0), pressure: Some(9.0), drift: Some(0.0), ..SourcePatch::NONE });
        e.set_gate(1.0);
        let mut t = VoiceTelemetry::default();
        for block in 0..rate * 45 / 100 / 128 {
            e.render(&mut [0.0; 128]);
            if block * 128 < rate * 3 / 10 || block % 6 != 0 {
                continue;
            }
            e.telemetry(&mut t);
            assert_eq!(t.glottal_area.len(), SCOPE_POINTS);
            assert_eq!(t.glottal_flow.len(), SCOPE_POINTS);
            let min = t.glottal_area.iter().copied().fold(f32::INFINITY, f32::min);
            let open = t.glottal_area.iter().filter(|&&a| a > min + 0.002).count() as f64 / SCOPE_POINTS as f64;
            assert!((0.51..0.57).contains(&open), "{rate} Hz block {block}, open {open:.3}");
            if rate == 192000 {
                // Two periods need 4800 samples. Keep both traces phase-locked
                // by replaying one cycle from the 4096-sample ring twice.
                for trace in [&t.glottal_area, &t.glottal_flow] {
                    let (a, b) = trace.split_at(SCOPE_POINTS / 2);
                    assert_eq!(a, b);
                }
            }
        }
    }
}
