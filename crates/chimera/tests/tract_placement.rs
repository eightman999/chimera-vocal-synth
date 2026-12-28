//! Larynx height moves the tract. Lateral width changes the acoustic load
//! without moving the sagittal contour or unsealing a closure.
use chimera::anatomy::human::{ArticKey, ArticPatch, BODY_FEMALE, BODY_MALE};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, oversample_for};

fn place(v: &mut HumanVoice, height: f64, width: f64) {
    v.set_source(&SourcePatch {
        larynx_height: Some(height),
        pharynx_width: Some(width),
        ..SourcePatch::NONE
    });
}

#[test]
fn height_moves_the_glottis_and_returns_to_the_manual_target() {
    for body in [BODY_MALE, BODY_FEMALE] {
        let mut v = HumanVoice::new(16000.0, body, oversample_for(16000.0));
        v.render(&mut [0.0; 64]);
        let origin = v.airway.frame.as_ref().unwrap().glottis.y;
        v.set_articulation(&ArticPatch::default().with(ArticKey::Larynx, 0.2), None);
        for (request, shift) in [(-1.2, -0.8), (1.2, 0.8), (0.0, 0.0)] {
            place(&mut v, request, 1.0);
            v.render(&mut [0.0; 6400]);
            let y = v.airway.frame.as_ref().unwrap().glottis.y;
            assert!((y - origin - (0.2 + shift) * body.scale).abs() < 0.001);
            assert_eq!(v.airway.pharynx_width(), 1.0);
        }
    }
}

#[test]
fn width_changes_only_the_lower_pharynx_even_with_a_raised_larynx() {
    let mut control = HumanVoice::with_defaults(16000.0);
    let mut edited = HumanVoice::with_defaults(16000.0);
    // An open nasal port and closed lips make accidental changes to either visible.
    let pose = ArticPatch::default()
        .with(ArticKey::Velum, 0.2)
        .with(ArticKey::LipAp, -0.2);
    for v in [&mut control, &mut edited] {
        v.set_articulation(&pose, None);
        place(v, 0.4, 1.0);
    }
    for (request, ratio) in [(1.5, 1.30), (0.5, 0.75), (1.0, 1.0)] {
        edited.set_source(&SourcePatch {
            pharynx_width: Some(request),
            ..SourcePatch::NONE
        });
        for v in [&mut control, &mut edited] {
            v.render(&mut [0.0; 6400]);
        }
        let base = control.airway.frame.as_ref().unwrap();
        let mut frame = edited.airway.frame.clone().unwrap();
        assert!(base.velum_port > 0.0 && base.lip_area == 0.0);
        let start = base.grid[0].s;
        assert!(base.grid[0].area > 0.0);
        assert!((frame.grid[0].area / base.grid[0].area - ratio).abs() < 0.001);
        if ratio != 1.0 {
            assert_ne!(control.airway.ph_areas, edited.airway.ph_areas);
        }
        assert_eq!(control.airway.or_areas, edited.airway.or_areas);
        for (g, b) in frame.grid.iter_mut().zip(&base.grid) {
            if b.region == 1 && b.s - start < 3.0 && b.area > 0.0 {
                let r = g.area / b.area;
                assert!((ratio.min(1.0) - 0.001..=ratio.max(1.0) + 0.001).contains(&r));
                g.area = b.area;
            }
        }
        assert!(
            frame == *base,
            "width {request} changed the contour or a distant area"
        );
    }
}

#[test]
fn live_placement_keeps_the_folds_running_across_render_boundaries() {
    for rate in [16000, 48000] {
        let mut whole = HumanVoice::with_defaults(rate as f64);
        let mut split = HumanVoice::with_defaults(rate as f64);
        for v in [&mut whole, &mut split] {
            v.set_source(&SourcePatch {
                tissue: Some(1.0),
                natural: Some(1.0),
                pressure: Some(9.0),
                f0: Some(200.0),
                drift: Some(0.0),
                ..SourcePatch::NONE
            });
            v.set_gate(1.0);
            v.render(&mut vec![0.0; rate / 3]);
        }
        // Neither the edits nor the split calls align with the 64-sample controller.
        let mut a = vec![0.0; rate / 5 + 7];
        let mut b = a.clone();
        for (height, width) in [(-0.8, 1.30), (0.8, 0.75), (0.0, 1.0)] {
            let before = whole.glottis.tissue_state().cycles;
            place(&mut whole, height, width);
            place(&mut split, height, width);
            whole.render(&mut a);
            for block in b.chunks_mut(113) {
                split.render(block);
            }
            assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
            assert!(a.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
            assert!(a.iter().any(|x| x.abs() > 0.001));
            // Count completed physical cycles, not the requested pitch.
            let cycles = whole.glottis.tissue_state().cycles - before;
            assert!(
                (39..=41).contains(&cycles),
                "{rate} Hz, height {height}: {cycles} cycles"
            );
        }
    }
}
