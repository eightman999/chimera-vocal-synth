use chimera::anatomy::human::{ArticKey, ArticPatch};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

#[test]
fn tongue_contact_keeps_the_same_larynx_motion_as_an_open_mouth() {
    let mut open = HumanVoice::with_defaults(48000.0);
    let mut closed = HumanVoice::with_defaults(48000.0);
    for voice in [&mut open, &mut closed] {
        voice.set_source(&SourcePatch {
            tissue: Some(1.0),
            natural: Some(1.0),
            strain: Some(1.0),
            f0: Some(440.0),
            ..SourcePatch::NONE
        });
        voice.set_gate(1.0);
    }
    let mut buf = [0.0; 64 * 200];
    open.render(&mut buf);
    closed.render(&mut buf);
    // Compare the very first control step with contact. Later the changed
    // acoustic load can itself alter voicing and thus the larynx lift.
    closed.artic.x.tt_x = 5.5;
    closed.artic.x.tt_y = 10.5;
    let tip = ArticPatch::default()
        .with(ArticKey::TtX, 5.5)
        .with(ArticKey::TtY, 10.5);
    closed.set_articulation(&tip, Some(false));
    open.render(&mut buf[..1]);
    closed.render(&mut buf[..1]);
    assert!(closed.artic.x.tt_y < 10.4);
    let height = |v: &HumanVoice| v.airway.frame.as_ref().unwrap().glottis.y;
    assert!(height(&open) > 0.1);
    assert_eq!(height(&closed), height(&open));
}
