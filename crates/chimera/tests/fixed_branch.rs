use chimera::anatomy::human::{ArticKey, ArticPatch};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

#[test]
fn stationary_branches_do_not_outlive_a_render_or_control_tick() {
    for (natural, tissue) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
        for rate in [16000, 44100, 48000, 96000] {
            compare(rate, natural, tissue);
        }
    }
}

fn compare(rate: u32, natural: f64, tissue: f64) {
    let mut whole = HumanVoice::with_defaults(rate as f64);
    let mut direct = HumanVoice::with_defaults(rate as f64);
    let mut active = false;
    for (i, n) in [3011, 65, 93, 17, 69, 193, 157, 88, 151, 333]
        .into_iter()
        .enumerate()
    {
        for v in [&mut whole, &mut direct] {
            let t = v.airway.trachea;
            let k = t.node(3);
            let net = &mut v.airway.net;
            match i {
                0 => {
                    v.set_source(&SourcePatch {
                        tissue: Some(tissue),
                        natural: Some(natural),
                        softness: Some(0.0),
                        pressure: Some(9.0),
                        ..SourcePatch::NONE
                    });
                    v.set_gate(1.0);
                    assert_eq!(v.airway.net.hf_loss().0 > 0.0, natural > 0.0);
                }
                1 => {
                    // Last run held this branch fixed. Close it on the new run's
                    // first internal step, reopen it a few samples later.
                    net.amin[k] = 0.0;
                    net.begin_block((net.area[k] * 3.5 / net.closed_area) as usize);
                }
                2 => net.set_hf_loss(1.2, 2100.0),
                3 => net.viscous_scale *= 1.13,
                4 => {
                    net.area[k] *= 1.001;
                    net.amin[k] *= 0.98;
                }
                5 => {
                    net.dx[k] *= 1.002;
                    // The public single-step API can run between two renders.
                    assert!(net.step().is_finite());
                }
                6 => v.set_articulation(&ArticPatch::default().with(ArticKey::LipAp, -0.2), None),
                7 => v.set_articulation(&ArticPatch::default().with(ArticKey::LipAp, 0.9), None),
                8 => net.set_hf_loss(0.0, 2400.0),
                _ => net.set_hf_loss(1.0, 2650.0),
            }
        }
        let mut a = vec![0.0; n];
        let mut b = a.clone();
        whole.render(&mut a);
        // Three frames stay on the direct path, even with oversampling.
        for block in b.chunks_mut(3) {
            direct.render(block);
        }
        assert!(a.iter().all(|x| x.is_finite()));
        active |= a.iter().any(|x| x.abs() > 0.001);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "PCM {rate}/{i}"
        );
        let (l, r) = (&whole.airway.net, &direct.airway.net);
        for (before, after) in [(&l.p, &r.p), (&l.u, &r.u)] {
            assert_eq!(before.len(), after.len());
            assert!(
                before
                    .iter()
                    .zip(after)
                    .all(|(x, y)| x.is_finite() && x.to_bits() == y.to_bits()),
                "network {rate}/{i}"
            );
        }
    }
    assert!(active);
}
