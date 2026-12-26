//! Automatic breath points (`sing::auto_breath_points`, with `SongOptions::catch_breath` > 0) and
//! the deeper breath a voice short of air takes (`LUNG_INHALE_DEEP`): a song whose lyrics carry no
//! punctuation breathes where a singer would, and a long song with only catch breaths settles above
//! the knee instead of drifting down to it.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::ControlKey;
use chimera::phonetics::sing::{AUTO_BREATH_MAX, AUTO_BREATH_MIN, CATCH_BREATH_GAP, SongOptions, SungNote, auto_breath_points, plan_song};
use chimera::phonetics::syllables::lyrics_to_syllables;
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, LUNG_KNEE, SourcePatch, VoiceTelemetry};

const FS: f64 = 48000.0;
const HOP: usize = 768;

/// The CLI's sung voice (`render notes`): male, pressure 9, tension 0.55, lungs 1, full support.
fn voice(f0: f64) -> HumanVoice {
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { f0: Some(f0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), lungs: Some(1.0), lung_support: Some(1.0), ..Default::default() });
    v.output_gain *= 0.125;
    v
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    t: f64,
    v: f64,
    gate: f64,
    flow: f64,
    voicing: f64,
}

fn run(v: &mut HumanVoice, seconds: f64) -> Vec<Frame> {
    let n = (seconds * FS) as usize / HOP;
    let mut buf = vec![0f32; HOP];
    let mut t = VoiceTelemetry::default();
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        v.render(&mut buf);
        v.telemetry(&mut t);
        frames.push(Frame { t: ((i + 1) * HOP) as f64 / FS, v: t.lung_volume, gate: t.gate, flow: t.flow[0] as f64, voicing: t.voicing });
    }
    frames
}

/// さくら as `out/phase0/final-sakura-classical.json` sings it: 50 notes at 112 bpm.
const SAKURA_NOTES: [(f64, f64); 50] = [
    (57., 1.), (57., 1.), (59., 2.), (57., 1.), (57., 1.), (59., 2.), (57., 1.), (59., 1.), (60., 1.), (59., 1.), (57., 1.), (59., 0.5), (57., 0.5), (53., 2.),
    (52., 1.), (48., 1.), (52., 1.), (53., 1.), (52., 1.), (52., 0.5), (48., 0.5), (47., 2.), (57., 1.), (59., 1.), (60., 1.), (59., 1.), (57., 1.), (59., 0.5),
    (57., 0.5), (53., 2.), (52., 1.), (48., 1.), (52., 1.), (53., 1.), (52., 1.), (52., 0.5), (48., 0.5), (47., 2.), (57., 1.), (57., 1.), (59., 2.), (57., 1.),
    (57., 1.), (59., 2.), (52., 1.), (53., 1.), (59., 0.5), (57., 0.5), (53., 1.), (52., 2.),
];
const SAKURA: &str = "さくら さくら、やよいの そらーわ、みわたす かぎーり、かすみか くもーか、においぞ いずーる、いざや いざや、みにゆー かん。";

/// How sakura's lyrics are written.
#[derive(Clone, Copy, PartialEq)]
enum Lyrics {
    /// as the render has them, with "、" and "。"
    Punctuated,
    /// the marks written as spaces: the words still end where they did
    Spaced,
    /// the marks taken out and the spaces kept: a word now runs on across each comma
    /// (さくらやよいの), so the comma's note no longer ends a word
    Stripped,
}

/// Sakura's notes on its lyrics, through the front end the CLI reads them with.
fn sakura(lyrics: Lyrics) -> Vec<SungNote> {
    let none = |_: &str, _: bool| Vec::<Segment>::new();
    let text = match lyrics {
        Lyrics::Punctuated => SAKURA.to_string(),
        Lyrics::Spaced => SAKURA.replace(['、', '。'], " "),
        Lyrics::Stripped => SAKURA.replace(['、', '。'], ""),
    };
    let syl = lyrics_to_syllables(&text, &none);
    assert_eq!(syl.len(), SAKURA_NOTES.len());
    SAKURA_NOTES.iter().zip(syl).map(|(&(midi, beats), syl)| SungNote { midi, beats, syl }).collect()
}

fn options(catch_breath: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 112.0, t0: 0.3, vibrato: 35.0, support: 1.0, openness: 1.0, meter: 4.0, accent: 0.5, style: "classical".into(), catch_breath, ..Default::default() }
}

fn printed(p: &Plan) -> String {
    format!("{:?}{:?}{}", p.gestures, p.segments, p.end)
}

/// Where the BREATH key has no gesture at all: the gaps between the breath gestures' spans.
fn breath_gaps(p: &Plan) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = p.gestures.iter().filter(|g| g.targets.get(ControlKey::BREATH).is_some()).map(|g| (g.t0 - g.ramp_in, g.t1 + g.ramp_out)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut end = spans[0].1;
    for &(a, b) in &spans[1..] {
        if a > end {
            gaps.push((end, a));
        }
        end = end.max(b);
    }
    gaps
}

/// The phrases' (first note, last note) once the breath points end phrases too.
fn phrases(notes: &[SungNote], points: &[usize]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut a = 0;
    for k in 0..notes.len() {
        if notes[k].syl.phrase_end || points.contains(&k) || k == notes.len() - 1 {
            out.push((a, k));
            a = k + 1;
        }
    }
    out
}

fn seconds(notes: &[SungNote], a: usize, b: usize, bpm: f64) -> f64 {
    notes[a..=b].iter().map(|n| n.beats).sum::<f64>() * 60.0 / bpm
}

fn la(text: &str, word_end: bool) -> Syllable {
    Syllable { text: text.into(), onset: vec![Segment::new("l")], nucleus: Segment::new("ɑ"), word_end, ..Default::default() }
}

fn hold(word_end: bool) -> Syllable {
    Syllable { text: "~".into(), nucleus: Segment::new("ɑ"), melisma: Some(true), word_end, ..Default::default() }
}

fn note(beats: f64, syl: Syllable) -> SungNote {
    SungNote { midi: 57.0, beats, syl }
}

/// 60 bpm, 4/4: a note's beats are seconds.
fn plain(catch_breath: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 60.0, t0: 0.3, vibrato: 35.0, meter: 4.0, catch_breath, ..Default::default() }
}

// ---- 1. off by default

/// Without catch breaths a long unpunctuated song gets no breath points and its plan is the plan of
/// its notes as they are (one phrase, the breath never off).
#[test]
fn no_catch_breath_no_breath_points() {
    let notes = sakura(Lyrics::Spaced);
    for c in [0.0, -1.0, f64::NAN] {
        assert!(auto_breath_points(&notes, &options(c)).is_empty());
    }
    let p = plan_song(&notes, &options(0.0));
    assert!(breath_gaps(&p).iter().all(|(a, b)| b - a < 0.02), "{:?}", breath_gaps(&p));
    // a call already within the maximum is planned as it is, catch breaths or not
    let short = &notes[..8];
    assert!(auto_breath_points(short, &options(1.0)).is_empty());
}

// ---- 2. sakura without its punctuation

/// The unpunctuated sakura (one 30 s run) breathes where the punctuated one's phrases end: measured
/// 6 of 6, each after the word's long last note on the bar line (さくら², そらーわ, かぎーり, くもーか,
/// いずーる, いざや²), every phrase 4.29 s or 3.21 s; the plan is the punctuated one's, gaps of
/// 0.300 s, each next phrase's first vowel where the catch-breath-free plan has it.
#[test]
fn unpunctuated_sakura_breathes_at_the_commas() {
    let bare = sakura(Lyrics::Spaced);
    let marked = sakura(Lyrics::Punctuated);
    assert!(bare[..49].iter().all(|n| !n.syl.phrase_end), "the bare lyrics still end a phrase");
    let points = auto_breath_points(&bare, &options(1.0));
    let commas: Vec<usize> = (0..49).filter(|&k| marked[k].syl.phrase_end).collect();
    let texts = |ks: &[usize]| ks.iter().map(|&k| format!("{k}:{}", bare[k].syl.text)).collect::<Vec<_>>();
    println!("breath points {:?}\ncommas        {:?}", texts(&points), texts(&commas));
    let matched = points.iter().filter(|k| commas.contains(k)).count();
    println!("matched {matched} of {}", commas.len());
    assert_eq!(points, commas);
    for (a, b) in phrases(&bare, &points) {
        let s = seconds(&bare, a, b, 112.0);
        assert!((AUTO_BREATH_MIN..=AUTO_BREATH_MAX + 1e-9).contains(&s), "phrase {a}..={b}: {s:.2} s");
    }
    // the same plan as the punctuated lyrics (the planner sees the same phrases)
    let bare_plan = plan_song(&bare, &options(1.0));
    assert_eq!(printed(&bare_plan), printed(&plan_song(&marked, &options(1.0))));
    // the caller's notes are left as they were
    assert!(bare[..49].iter().all(|n| !n.syl.phrase_end));
    // the gaps, and the next phrases' onsets unmoved
    let gaps = breath_gaps(&bare_plan);
    assert_eq!(gaps.len(), 6, "{gaps:?}");
    let unmarked = plan_song(&bare, &options(0.0));
    for &(a, b) in &gaps {
        assert!((b - a - CATCH_BREATH_GAP).abs() < 0.01, "gap at {a:.2}: {:.3} s", b - a);
        let first = |p: &Plan| p.segments.iter().filter(|s| s.kind == "vowel").find(|s| s.t0 > b).unwrap().t0;
        let (x, y) = (first(&unmarked), first(&bare_plan));
        println!("phrase after {b:.2} s: first vowel {x:.4} → {y:.4} s");
        assert!((x - y).abs() < 0.003, "the phrase after {b:.2} s starts at {y:.3} s, was {x:.3}");
    }
}

/// With the marks simply taken out, each comma's word runs on into the next phrase's first word
/// (さくらやよいの), so its long note no longer ends a word and the rule takes the word end before it:
/// measured after さくら (the first), やよいの, みわたす, かすみか, においぞ, いざや (the first): every
/// one a word end, every phrase within the maximum, each a 1- or 2-beat note.
#[test]
fn stripped_sakura_breathes_at_word_ends() {
    let notes = sakura(Lyrics::Stripped);
    let points = auto_breath_points(&notes, &options(1.0));
    println!("breath points {:?}", points.iter().map(|&k| format!("{k}:{} ({} beats)", notes[k].syl.text, notes[k].beats)).collect::<Vec<_>>());
    assert_eq!(points.len(), 6, "{points:?}");
    assert!(points.iter().all(|&k| notes[k].syl.word_end), "{points:?}");
    for (a, b) in phrases(&notes, &points) {
        let s = seconds(&notes, a, b, 112.0);
        assert!((AUTO_BREATH_MIN..=AUTO_BREATH_MAX + 1e-9).contains(&s), "phrase {a}..={b}: {s:.2} s");
    }
    let gaps = breath_gaps(&plan_song(&notes, &options(1.0)));
    println!("gaps {:?}", gaps.iter().map(|(a, b)| ((a * 100.0).round() / 100.0, ((b - a) * 1e3).round())).collect::<Vec<_>>());
    assert_eq!(gaps.len(), 6);
}

// ---- 3. the candidate rules

/// A 9 s run: the longest note (4 s) ends mid-word; a 1 s word end is available and wins.
#[test]
fn never_inside_a_word_when_a_word_end_is_there() {
    let notes = vec![
        note(1.0, la("a", false)),
        note(1.0, la("b", false)),
        note(1.0, la("c", true)),
        note(4.0, la("d", false)),
        note(1.0, la("e", false)),
        note(1.0, la("f", true)),
    ];
    let p = auto_breath_points(&notes, &plain(1.0));
    assert_eq!(p, vec![2], "{p:?}");
}

/// The longest note is followed by a melisma of its syllable: the breath waits for the melisma's
/// end (the word's end), never before it, and never in the middle of a chain.
#[test]
fn never_before_a_melisma() {
    let notes = vec![
        note(1.0, la("a", false)),
        note(2.0, la("b", false)),
        note(2.0, hold(true)),
        note(1.0, la("c", true)),
        note(1.0, la("d", false)),
        note(1.0, la("e", false)),
        note(2.0, la("f", true)),
    ];
    let p = auto_breath_points(&notes, &plain(1.0));
    assert_eq!(p, vec![2], "{p:?}");
    // with no word ends at all, still not before the melisma
    let bare: Vec<SungNote> = notes.iter().map(|n| SungNote { syl: Syllable { word_end: false, ..n.syl.clone() }, ..n.clone() }).collect();
    let p = auto_breath_points(&bare, &plain(1.0));
    assert_eq!(p, vec![2], "{p:?}");
}

/// Hand-written syllables without `word_end`: the run still splits, after its longest note (the
/// later of equals on a bar line).
#[test]
fn without_word_ends_any_boundary_will_do() {
    let notes: Vec<SungNote> = [1.0, 1.0, 2.0, 1.0, 1.0, 2.0, 1.0, 1.0, 2.0].iter().map(|&b| note(b, la("la", false))).collect();
    let p = auto_breath_points(&notes, &plain(1.0));
    println!("{p:?}");
    // 12 s: the 2-beat notes end at 4, 8 and 12 s; the first piece ≤ 6 s takes the one at 4 s, then
    // what is left (8 s) splits at 8 s
    assert_eq!(p, vec![2, 5]);
    for (a, b) in phrases(&notes, &p) {
        assert!(seconds(&notes, a, b, 60.0) <= AUTO_BREATH_MAX);
    }
    // a single long word with nothing long enough to breathe after is left alone
    let quick: Vec<SungNote> = (0..40).map(|_| note(0.2, la("la", false))).collect();
    assert!(auto_breath_points(&quick, &plain(1.0)).is_empty());
}

/// A run shorter than the maximum is untouched; an existing phrase end splits the runs and is
/// neither duplicated nor moved.
#[test]
fn short_runs_and_phrase_ends_are_respected() {
    // two 5 s phrases: nothing to add
    let mut five: Vec<SungNote> = [1.0, 1.0, 1.0, 2.0].iter().map(|&b| note(b, la("la", true))).collect();
    five[3].syl.phrase_end = true;
    let mut two = five.clone();
    two.extend(five.iter().cloned());
    assert!(auto_breath_points(&two, &plain(1.0)).is_empty());
    assert_eq!(printed(&plan_song(&two, &plain(1.0))), printed(&plan_song(&two, &plain(1.0))));
    // a 10 s run, its phrase end, then a 4 s run: one point, inside the first run
    let mut notes: Vec<SungNote> = [1.0, 1.0, 2.0, 1.0, 1.0, 2.0, 2.0].iter().map(|&b| note(b, la("la", true))).collect();
    notes[6].syl.phrase_end = true;
    notes.extend([2.0, 2.0].iter().map(|&b| note(b, la("la", true))));
    let p = auto_breath_points(&notes, &plain(1.0));
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0] < 6, "{p:?}");
}

// ---- 4. sustainable

/// v where each phrase's breath ends (the end of each breath-free gap; the first phrase at 0.25 s),
/// and the lowest v while singing.
fn lungs_over(p: &Plan) -> (Vec<f64>, f64, Vec<Frame>) {
    let mut v = voice(220.0);
    v.schedule(&p.gestures);
    let f = run(&mut v, p.end + 0.3);
    let at = |t: f64| f[((t * FS) as usize / HOP).min(f.len() - 1)];
    let mut starts = vec![at(0.25).v];
    for &(a, b) in &breath_gaps(p) {
        let closed = f.iter().filter(|x| x.t > a && x.t < b && x.gate < 0.02).count();
        assert!(closed > 0, "the gate never closed in the gap at {a:.2} s");
        starts.push(at(b).v);
    }
    let low = f.iter().map(|x| x.v).fold(1.0, f64::min);
    (starts, low, f)
}

/// Sakura with catch breaths four times through (2 minutes, 28 phrases, one call), and the
/// unpunctuated one, with the lungs on: v never under the knee, and v at the phrases' breaths
/// settles. Measured: four times through, v 0.844 at the first breath, then each time through the
/// same 0.63-0.73 (the last 0.666), lowest 0.467 (without `LUNG_INHALE_DEEP` it drifted to 0.31 at
/// the last breaths, lowest 0.173, under the knee); unpunctuated (spaced) exactly the punctuated
/// (0.844 → 0.685, lowest 0.525); stripped, its shorter catches after 1-beat notes take it to 0.448,
/// lowest 0.294.
#[test]
fn sakura_four_times_through_settles() {
    let one = sakura(Lyrics::Punctuated);
    let four: Vec<SungNote> = (0..4).flat_map(|_| one.iter().cloned()).collect();
    let p = plan_song(&four, &options(1.0));
    let (starts, low, _) = lungs_over(&p);
    println!("x4: {} phrases, v at breaths {:.3?}, lowest {low:.3}", starts.len(), starts);
    assert_eq!(starts.len(), 28);
    assert!(low > LUNG_KNEE + 0.1, "v fell to {low:.3}");
    // settled: the last time through starts its phrases where the third did (0.004 apart; the second is 0.03 above)
    let (third, last) = (&starts[14..21], &starts[21..28]);
    for (a, b) in third.iter().zip(last) {
        assert!((a - b).abs() < 0.01, "not settled: {third:.3?} vs {last:.3?}");
    }
    let bare = plan_song(&sakura(Lyrics::Spaced), &options(1.0));
    let (starts, low, _) = lungs_over(&bare);
    println!("unpunctuated: v at breaths {:.3?}, lowest {low:.3}", starts);
    assert_eq!(starts.len(), 7);
    assert!(low > LUNG_KNEE + 0.1, "v fell to {low:.3}");
    // the stripped lyrics breathe after short notes (shorter catches): lower, still above the knee
    let stripped = plan_song(&sakura(Lyrics::Stripped), &options(1.0));
    let (starts, low, _) = lungs_over(&stripped);
    println!("stripped: v at breaths {:.3?}, lowest {low:.3}", starts);
    assert_eq!(starts.len(), 7);
    assert!(low > LUNG_KNEE, "v fell to {low:.3}");
}

/// 6 s phrases (the maximum), twelve of them with only catch breaths between: the deeper breath when
/// short of air settles v above the knee. Measured (flow while voiced 189 cm³/s at pressure 13): v at
/// the breaths 0.850, 0.748, 0.661, 0.610, 0.584, then settling 0.571 … 0.553 (−0.001 a phrase at the
/// end), the lowest v 0.303. Without `LUNG_INHALE_DEEP` (at pressure 12, 179 cm³/s with it): 0.850 down to
/// 0.168, the lowest 0.027.
#[test]
fn six_second_phrases_settle_above_the_knee() {
    let mut phrase: Vec<SungNote> = [1.0, 1.0, 1.0, 1.0, 2.0].iter().map(|&b| note(b, la("la", true))).collect();
    phrase[4].syl.phrase_end = true;
    let notes: Vec<SungNote> = (0..12).flat_map(|_| phrase.iter().cloned()).collect();
    let p = plan_song(&notes, &plain(1.0));
    let mut v = voice(220.0);
    v.set_source(&SourcePatch { pressure: Some(13.0), ..Default::default() });
    v.schedule(&p.gestures);
    let f = run(&mut v, p.end + 0.3);
    let at = |t: f64| f[((t * FS) as usize / HOP).min(f.len() - 1)];
    let gaps = breath_gaps(&p);
    assert_eq!(gaps.len(), 11, "{gaps:?}");
    let sung: Vec<&Frame> = f.iter().filter(|x| x.voicing > 0.5).collect();
    let flow = sung.iter().map(|x| x.flow).sum::<f64>() / sung.len() as f64;
    let mut starts = vec![at(0.25).v];
    starts.extend(gaps.iter().map(|&(_, b)| at(b).v));
    let low = f.iter().map(|x| x.v).fold(1.0, f64::min);
    println!("flow {flow:.0} cm³/s, v at breaths {starts:.3?}, lowest {low:.3}");
    assert!(flow > 160.0 && flow < 230.0, "flow {flow:.0}");
    assert!(low > LUNG_KNEE, "v fell to {low:.3}");
    // settled: the last four breaths within 0.02 of each other
    let tail = &starts[8..];
    let (lo, hi) = tail.iter().fold((1.0f64, 0.0f64), |(l, h), &x| (l.min(x), h.max(x)));
    assert!(hi - lo < 0.02, "not settled: {starts:.3?}");
}
