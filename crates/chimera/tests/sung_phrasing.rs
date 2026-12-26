//! Short phrases from the Japanese singing comparisons. Keep segment
//! boundaries fixed while the articulators and breath follow the score.
use chimera::anatomy::human::ArticKey;
use chimera::control::score::ControlKey;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};

fn line(text: &str, beats: f64) -> Vec<SungNote> {
    word_syllables(text)
        .into_iter()
        .map(|syl| SungNote {
            syl,
            midi: 64.0,
            beats,
        })
        .collect()
}

fn options() -> SongOptions {
    SongOptions {
        body: "female".into(),
        t0: 0.4,
        bpm: 150.,
        natural: 1.,
        support: 0.85,
        meter: 4.,
        accent: 0.75,
        ..Default::default()
    }
}

#[test]
fn alveolar_frication_resists_the_following_rounding_only_until_the_vowel() {
    for text in ["つ", "ず", "ス", "みず", "つづむ", "っつ", "んず", "ﾂ"] {
        let notes = line(text, 0.5);
        let p = plan_song(&notes, &options());
        let plain = plan_song(
            &notes,
            &SongOptions {
                natural: 0.,
                ..options()
            },
        );
        assert_eq!(p.segments, plain.segments, "{text}");
        assert_eq!(p.end, plain.end);
        assert!(!plain.gestures.iter().any(|g| g.label_str() == "unround"));
        let lips: Vec<_> = p
            .gestures
            .iter()
            .filter(|g| g.label_str() == "unround")
            .collect();
        assert_eq!(lips.len(), if text == "つづむ" { 2 } else { 1 }, "{text}");
        for g in lips {
            assert_eq!(g.targets.get(ArticKey::LipProt), Some(0.));
            assert_eq!(g.targets.get(ArticKey::LipWidth), Some(1.));
            assert!(
                p.segments
                    .iter()
                    .any(|s| s.ipa == "ɯ̠" && (s.t0 - g.t1).abs() < 1e-8)
            );
        }
    }
    for text in ["ちゅ", "じゅ", "しゅ", "ちつぁ", "ぞ", "う"] {
        let p = plan_song(&line(text, 0.5), &options());
        assert!(
            !p.gestures.iter().any(|g| g.label_str() == "unround"),
            "{text}"
        );
    }
}

fn breath(notes: &[SungNote], o: SongOptions) -> Vec<f64> {
    plan_song(notes, &o)
        .gestures
        .iter()
        .filter(|g| g.label_str() == "breath")
        .map(|g| g.targets.get(ControlKey::BREATH).unwrap())
        .collect()
}

#[test]
fn quick_subdivisions_follow_the_pickup_and_preserve_the_off_switches() {
    // Beats 1 and 1½ in a 5/4 bar have no bar-line accent of their own.
    let run = line("らららら", 0.5);
    let compare = |notes: &[SungNote], natural, support, meter, accent| {
        let at = |bar_pos| {
            breath(
                notes,
                SongOptions {
                    bar_pos,
                    natural,
                    support,
                    meter,
                    accent,
                    ..options()
                },
            )
        };
        (at(1.0), at(1.5))
    };
    let (a, b) = compare(&run, 1., 1., 5., 0.8);
    assert!(a[0] > b[0] + 0.1 && a[1] < b[1] - 0.1);
    for (n, s, m, a) in [
        (0., 1., 5., 0.8),
        (1., 0., 5., 0.8),
        (1., 1., 0., 0.8),
        (1., 1., 5., 0.),
    ] {
        let (a, b) = compare(&run, n, s, m, a);
        assert_eq!(a[..2], b[..2]);
    }
    for notes in [line("らー", 0.25), line("らら", 1.5)] {
        let (a, b) = compare(&notes, 1., 1., 5., 0.8);
        assert_eq!(a[0], b[0]);
    }
}

#[test]
fn quick_notes_can_follow_contour_without_a_meter() {
    let mut run = line("ららら", 0.5);
    run[1].midi += 3.;
    let compare = |natural| {
        breath(
            &run,
            SongOptions {
                natural,
                meter: 0.,
                ..options()
            },
        )
    };
    let (a, b) = (compare(1.), compare(0.));
    assert_eq!(a.len(), b.len());
    assert!(a[1] > b[1] + 0.03);
}
