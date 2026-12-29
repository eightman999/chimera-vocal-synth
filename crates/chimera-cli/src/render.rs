//! `chimera render …`: ports of `tools/render-{speech,text,song,beatbox,creature,vowels}.ts`.

use crate::js::{fixed, num, pad_end, pad_start};
use crate::{Ctx, FS, arg, body, body_mix, peak, repo_path, wav_name};
use chimera::analysis::lpc::{FormantOpts, estimate_formants};
use chimera::anatomy::human::{ArticKey, BodyMix, BodyTraits, N_ARTIC};
use chimera::analysis::pitch::{YinOpts, yin_pitch};
use chimera::control::beat_player::BeatPlayer;
use chimera::control::score::Gesture;
use chimera::creatures::types::ParamRole;
use chimera::creatures::voice::CreatureVoice;
use chimera::creatures::{CREATURES, creature_by_id};
use chimera::engine::default_f0;
use chimera::math::{js_max, js_min, js_round, lerp, log10};
use chimera::phonetics::beatbox::{BEAT_PRESETS, BEAT_SOUNDS, BeatStep, beat_ready, parse_beat};
use chimera::phonetics::english::EnglishG2P;
use chimera::phonetics::ipa::{skipped_ipa, tokenize_ipa};
use chimera::phonetics::planner::{
    PhraseInput, PlanOptions, plan_phrases, plan_utterance, vowel_table,
};
use chimera::phonetics::sing::{
    LegatoFrom, NoteOnOptions, SongOptions, SungNote, midi_to_hz, plan_note_off, plan_note_on,
    plan_song, plan_song_after, singer_preset, STYLES,
};
use chimera::phonetics::songs::{DEMO_SONGS, DemoSong};
use chimera::phonetics::mandarin::{MandarinLexicon, is_han};
use chimera::phonetics::syllables::{Lang, lyrics_in, lyrics_to_syllables};
use chimera::phonetics::spanish::{Dialect, NEUTRO, SpanishG2P};
use chimera::phonetics::finnish;
use chimera::phonetics::japanese;
use chimera::phonetics::turkish;
use chimera::phonetics::{Intonation, Phrase, Plan, Syllable};
use chimera::voice::human_voice::{DEFAULT_SOURCE, HumanVoice, SCOPE_POINTS, SourcePatch, VoiceTelemetry, VowelProfile};
use chimera::voice::stage::Stage;
use chimera::voice::types::{voice_type, voice_types};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

/// Render `out.len()` samples in 128-sample blocks, as the tools did.
fn render_blocks(v: &mut HumanVoice, out: &mut [f32]) {
    for block in out.chunks_mut(128) {
        v.render(block);
    }
}

/// The CMU dictionary (`public/data/cmudict.txt.gz`) loaded into a G2P.
pub fn g2p() -> Result<EnglishG2P, String> {
    let path = repo_path("public/data/cmudict.txt.gz");
    let gz = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&gz[..])
        .read_to_string(&mut text)
        .map_err(|e| format!("{path}: {e}"))?;
    let mut g = EnglishG2P::new();
    g.load_dict(&text);
    Ok(g)
}

/// The Mandarin front end's lexicon (public/data/mandarin.txt.gz, from tools/build-mandarin.ts).
pub fn zh() -> Result<MandarinLexicon, String> {
    let path = repo_path("public/data/mandarin.txt.gz");
    let gz = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_string(&mut text).map_err(|e| format!("{path}: {e}"))?;
    let mut l = MandarinLexicon::new();
    l.load(&text);
    Ok(l)
}

/// Lyrics → syllables through every built-in front end, Latin script read as `lang` (the Mandarin
/// lexicon only when needed), with an optional Spanish dialect preset (ignored by the other front
/// ends).
pub fn sung_lyrics_dialect(text: &str, lang: Lang, dialect: Option<Dialect>) -> Result<Vec<Syllable>, String> {
    let lex = if text.chars().any(is_han) { zh()? } else { MandarinLexicon::new() };
    if lang == Lang::Es {
        let mut es = SpanishG2P::new();
        if let Some(d) = dialect {
            es.set_dialect(d);
        }
        Ok(lyrics_in(text, &es, &lex, lang))
    } else {
        let g = g2p()?;
        Ok(lyrics_in(text, &g, &lex, lang))
    }
}

/// A demo song's notes, each sung on the next of its syllables. Words that read as no syllables
/// (a Mandarin lexicon with no usable entries for 送别's characters) are an error that names the
/// song: dividing by the syllable count panicked (review of #157).
fn demo_song_notes(song: &DemoSong, syl: &[Syllable], shift: f64) -> Result<Vec<SungNote>, String> {
    if syl.is_empty() {
        return Err(format!("demo song {}: its lyrics read as no syllables (is its front end's dictionary loaded?)", song.name));
    }
    Ok(song
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| SungNote {
            midi: n[0] + shift,
            beats: n[1],
            syl: syl[i % syl.len()].clone(),
        })
        .collect())
}

/// A file name from a song's name: letters of any script, everything else as one "-".
/// (Only a-z counted, so "Ночной ветер" was written to "--male.wav".)
fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut run = false;
    for c in name.to_lowercase().chars() {
        if c.is_alphabetic() {
            out.push(c);
            run = false;
        } else if !run {
            out.push('-');
            run = true;
        }
    }
    out
}

#[cfg(test)]
mod slug_tests {
    #[test]
    fn a_song_named_in_another_script_keeps_its_name() {
        assert_eq!(super::slug("Twinkle, twinkle"), "twinkle-twinkle");
        assert_eq!(super::slug("Ночной ветер"), "ночной-ветер");
    }
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Mark list `ipa@t` as render-speech printed it.
fn mark_line(marks: &[(f64, String)]) -> String {
    marks
        .iter()
        .map(|(t, l)| format!("{l}@{}", fixed(*t, 3)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// IPA utterances through the planner. `render speech <out> ["ˈɑpɑ / ˈɑbɑ"] [body]`
pub fn speech(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let name = arg(a, 0, "out/speech");
    let text = arg(a, 1, "ˈɑpɑ");
    let body_name = arg(a, 2, "male");
    let b = body(body_name)?;
    let f0 = match body_name {
        "female" => 200.0,
        "child" => 250.0,
        _ => 110.0,
    };
    let mut voice = HumanVoice::new(FS, b, 2);
    voice.set_source(&SourcePatch::f0(f0));
    let mut marks: Vec<(f64, String)> = Vec::new();
    let mut t0 = 0.05;
    // what the engine will not say as typed, one warning line per kind on stderr (the render is unchanged)
    // (the "/" between utterances is a transcription delimiter, which skipped_ipa does not report)
    for line in skipped_ipa(&text).warnings() {
        eprintln!("warning: {line}");
    }
    for u in text.split('/').map(str::trim).filter(|u| !u.is_empty()) {
        let segs = tokenize_ipa(u);
        let plan = plan_utterance(
            &segs,
            &PlanOptions {
                body: body_name.into(),
                t0,
                f0: Some(f0),
                english_speech: true,
                ..Default::default()
            },
        );
        voice.schedule(&plan.gestures);
        for s in &plan.segments {
            marks.push((s.t0, s.ipa.clone()));
        }
        t0 = plan.end + 0.35;
    }
    let total = js_round(FS * (t0 + 0.2)) as usize;
    let mut out = vec![0f32; total];
    render_blocks(&mut voice, &mut out);
    let file = wav_name(name);
    ctx.write_wav(&file, &out)?;
    println!(
        "wrote {file}  {} s  peak {}",
        fixed(total as f64 / FS, 2),
        fixed(peak(&out), 3)
    );
    println!("{}", mark_line(&marks));
    Ok(())
}

/// A sentence said by the text path: the samples and the plan.
pub struct Spoken {
    pub out: Vec<f32>,
    pub plan: Plan,
    /// the IPA `render text` prints, phrases joined by " | "
    pub shown: String,
}

/// The f0 `render text` speaks at in each body.
pub fn text_f0(body_name: &str) -> f64 {
    match body_name {
        "female" => 205.0,
        "child" => 250.0,
        _ => 112.0,
    }
}

/// Say `text` the way `render text` does: CMUdict G2P, the phrase planner from t0 = 50 ms, the
/// body's speaking f0, 300 ms of tail. `chimera compare tsp` measures exactly these renders.
pub fn say(g: &EnglishG2P, text: &str, body_name: &str) -> Result<Spoken, String> {
    say_phrases(&g.to_phrases(text), body_name, true, Lang::En)
}

/// Say phrases from any G2P the way `render text` does (see [`say`]).
/// `who` is a body, or a voice type (`voice::types`), who speaks at their own pitch with the source
/// they sing with.
fn say_phrases(phrases: &[Phrase], who: &str, english_speech: bool, lang: Lang) -> Result<Spoken, String> {
    let (mix, source) = match voice_type(who) {
        Some(t) => (t.body, SourcePatch { f0: Some(default_f0(t.body)), natural: Some(1.0), ..t.source }),
        None => (body_mix(who)?, SourcePatch::f0(text_f0(who))),
    };
    let (b, f0) = (mix.body(), source.f0.unwrap_or(110.0));
    let shown: Vec<String> = phrases
        .iter()
        .map(|p| {
            let s: String = p
                .segments
                .iter()
                .map(|s| format!("{}{}", if s.stress == Some(1) { "ˈ" } else { "" }, s.ipa))
                .collect();
            s + if p.intonation == Intonation::Question {
                "?"
            } else {
                ""
            }
        })
        .collect();
    let mut voice = HumanVoice::new(FS, b, 2);
    voice.set_source(&source);
    let inputs: Vec<PhraseInput> = phrases
        .iter()
        .map(|p| PhraseInput {
            segments: p.segments.clone(),
            intonation: Some(p.intonation),
            pause: Some(p.pause),
        })
        .collect();
    let plan = plan_phrases(
        &inputs,
        &PlanOptions {
            body: mix,
            t0: 0.05,
            f0: Some(f0),
            english_speech,
            lang,
            ..Default::default()
        },
    );
    voice.schedule(&plan.gestures);
    let total = js_round(FS * (plan.end + 0.3)) as usize;
    let mut out = vec![0f32; total];
    render_blocks(&mut voice, &mut out);
    Ok(Spoken { out, plan, shown: shown.join(" | ") })
}

/// English text through G2P and the phrase planner. `render text <out> ["Text."] [body or voice type]`
pub fn text(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let name = arg(a, 0, "out/text");
    let text = arg(a, 1, "Hello world.");
    let body_name = arg(a, 2, "male");
    let g = g2p()?;
    let t = Instant::now();
    let s = say(&g, text, body_name)?;
    let ms = ms_since(t);
    println!("{}", s.shown);
    let file = wav_name(name);
    ctx.write_wav(&file, &s.out)?;
    println!(
        "wrote {file}  {} s, rendered in {} ms",
        fixed(s.out.len() as f64 / FS, 2),
        fixed(ms, 0)
    );
    Ok(())
}

/// Finnish text through its spelling rules and the phrase planner.
/// `render finnish <out> ["Suomenkielinen teksti."] [body]`
pub fn finnish(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let name = arg(a, 0, "out/finnish");
    let text = arg(a, 1, "Revontulet leiskuvat talven yllä.");
    let body_name = arg(a, 2, "female");
    let s = say_phrases(&finnish::to_phrases(text), body_name, false, Lang::Fi)?;
    println!("{}", s.shown);
    let file = wav_name(name);
    ctx.write_wav(&file, &s.out)?;
    println!("wrote {file}  {} s", fixed(s.out.len() as f64 / FS, 2));
    Ok(())
}

/// Kana through the Japanese speech rules and the phrase planner. An apostrophe marks the accent.
/// `render japanese <out> ["かなの ぶん。"] [body]`
pub fn japanese(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let name = arg(a, 0, "out/japanese");
    let text = arg(a, 1, "こんにちわ。きょ'うわ いいて'んきですね。");
    let body_name = arg(a, 2, "female");
    let s = say_phrases(&japanese::to_phrases(text), body_name, false, Lang::En)?;
    println!("{}", s.shown);
    let file = wav_name(name);
    ctx.write_wav(&file, &s.out)?;
    println!("wrote {file}  {} s", fixed(s.out.len() as f64 / FS, 2));
    Ok(())
}

/// Turkish text through its spelling rules and the phrase planner.
/// `render turkish <out> ["Türkçe metin."] [body]`
pub fn turkish(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let name = arg(a, 0, "out/turkish");
    let text = arg(a, 1, "Merhaba, nasılsın?");
    let body_name = arg(a, 2, "male");
    let s = say_phrases(&turkish::to_phrases(text), body_name, false, Lang::Tr)?;
    println!("{}", s.shown);
    let file = wav_name(name);
    ctx.write_wav(&file, &s.out)?;
    println!("wrote {file}  {} s", fixed(s.out.len() as f64 / FS, 2));
    Ok(())
}

/// The demo songs, and a live-style key sequence. `render song [outdir] [body]`
pub fn song(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let out_dir = arg(a, 0, "out/song");
    let body_name = arg(a, 1, "male");
    let b = body(body_name)?;
    // the dictionaries once for every song (CMUdict was read again for each of them); the
    // Mandarin lexicon only when a demo song has Han characters
    let g = g2p()?;
    let zh_lex = if DEMO_SONGS.iter().any(|s| s.lyrics.chars().any(is_han)) { zh()? } else { MandarinLexicon::new() };
    let syl_text = |syl: &[Syllable]| {
        syl.iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };

    for song in DEMO_SONGS {
        let syl = lyrics_in(song.lyrics, &g, &zh_lex, Lang::En);
        let octave = match body_name {
            "female" => song.octave.female,
            "child" => song.octave.child,
            _ => song.octave.male,
        };
        let notes = demo_song_notes(song, &syl, octave * 12.0)?;
        let mut v = HumanVoice::new(FS, b, 2);
        v.set_source(&SourcePatch {
            f0: Some(midi_to_hz(notes[0].midi)),
            voiced: Some(true),
            pressure: Some(9.0),
            tension: Some(0.55),
            ..Default::default()
        });
        let plan = plan_song(
            &notes,
            &SongOptions {
                body: body_name.into(),
                bpm: song.bpm,
                t0: 0.3,
                vibrato: 35.0,
                ..Default::default()
            },
        );
        v.schedule(&plan.gestures);
        let n = js_round(FS * (plan.end + 0.4)) as usize;
        let mut out = vec![0f32; n];
        render_blocks(&mut v, &mut out);
        ctx.write_wav(
            &format!("{out_dir}/{}-{body_name}.wav", slug(song.name)),
            &out,
        )?;
        println!(
            "{}: {} s, peak {}, syllables {}",
            song.name,
            fixed(n as f64 / FS, 1),
            fixed(peak(&out), 3),
            syl_text(&syl)
        );
    }

    // live-style: key presses with gaps and one legato pair, as the keyboard would send them
    let syl = lyrics_to_syllables("hello there my friend", &g);
    let mut v = HumanVoice::new(FS, b, 2);
    v.set_source(&SourcePatch {
        f0: Some(130.0),
        voiced: Some(true),
        pressure: Some(9.0),
        ..Default::default()
    });
    let keys: [(f64, f64, f64); 4] = [
        (0.2, 0.55, 57.0),
        (0.6, 1.0, 59.0),
        (1.1, 1.8, 62.0),
        (1.75, 2.6, 60.0),
    ]; // (down, up, midi)
    let n = js_round(FS * 3.0) as usize;
    let mut out = vec![0f32; n];
    let mut tag = 2.0;
    struct Held {
        syl: Syllable,
        midi: f64,
        tag: f64,
    }
    let mut held: Option<Held> = None;
    // (t, on, midi, key index), sorted by time (stable, as Array.sort)
    let mut events: Vec<(f64, bool, f64, usize)> = keys
        .iter()
        .enumerate()
        .flat_map(|(i, &(d, u, m))| [(d, true, m, i), (u, false, m, i)])
        .collect();
    events.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut e = 0;
    for block in out.chunks_mut(128) {
        let now = v.clock;
        while e < events.len() && events[e].0 <= now {
            let (_, on, m, i) = events[e];
            e += 1;
            let shift = |gs: Vec<Gesture>| -> Vec<Gesture> {
                gs.into_iter()
                    .map(|g| Gesture {
                        t0: g.t0 + now + 0.006,
                        t1: g.t1 + now + 0.006,
                        ..g
                    })
                    .collect()
            };
            if on {
                let s = &syl[i];
                if let Some(h) = &held {
                    v.release(h.tag);
                    v.release(h.tag + 1.0);
                }
                let legato_from = held.as_ref().map(|h| LegatoFrom {
                    syl: h.syl.clone(),
                    midi: h.midi,
                });
                let gs = shift(plan_note_on(
                    s,
                    m,
                    &NoteOnOptions {
                        body: body_name.into(),
                        vibrato: 35.0,
                        tag,
                        legato_from,
                        ..Default::default()
                    },
                ));
                v.schedule(&gs);
                held = Some(Held {
                    syl: s.clone(),
                    midi: m,
                    tag,
                });
                tag += 2.0;
            } else if let Some(h) = held.take_if(|h| h.midi == m) {
                v.release(h.tag);
                v.release(h.tag + 1.0);
                let gs = shift(plan_note_off(&h.syl, h.midi, body_name.into()));
                v.schedule(&gs);
            }
        }
        v.render(block);
    }
    ctx.write_wav(&format!("{out_dir}/live-{body_name}.wav"), &out)?;
    println!("live: syllables {}", syl_text(&syl));
    Ok(())
}

/// Articulator tracks are sampled at this rate (Hz): 480 samples at 48 kHz.
const ARTIC_RATE: usize = 100;

/// Telemetry frames (`--tele`) are taken every `TELE_HOP` samples: the live app's cadence (the
/// worklet posts one every 6 render quanta of 128), so each frame's RMS levels cover as long.
pub const TELE_HOP: usize = 768;
/// Points kept of the 256-point glottal scope in a telemetry frame (every 8th).
pub const TELE_SCOPE: usize = 32;
/// `--tele` file version (see `TeleRecorder`): 2 added lungVolume after clock.
pub const TELE_VERSION: u32 = 2;
/// Scalars at the head of a `--tele` frame.
pub const TELE_SCALARS: usize = 12;

/// The voice's telemetry over time, for replaying a render in the app (two heads singing a duet).
///
/// File layout, little-endian: `b"CHTL"`, then u32 version, sampleRate, hop, frames, frameLen,
/// nArtic, nPh, nOr, nScope, then f32 bodyFemale, bodyChild (48 bytes in all); then `frames`
/// frames of `frameLen` f32s. A frame is the wasm telemetry block's fields in its order
/// (crates/chimera-wasm `engine_telemetry`): phLen, orLen, velumPort, f0, voicing, pLung, outRms,
/// noiseLevel, noiseNode, gate, clock, lungVolume (version 2 on), then artic, phAreas, orAreas, pressureRms (nPh+nOr),
/// flow (nPh+nOr), glottalArea (nScope), glottalFlow (nScope); no gesture labels.
/// Frame i is the state at sample i·hop (frame 0 before any sound); its RMS levels cover the hop
/// before it. A last partial hop gets no frame.
struct TeleRecorder {
    t: VoiceTelemetry,
    data: Vec<f32>,
    frames: u32,
    n_ph: usize,
    n_or: usize,
}

impl TeleRecorder {
    fn new(v: &mut HumanVoice) -> Self {
        let mut r = TeleRecorder { t: VoiceTelemetry::default(), data: Vec::new(), frames: 0, n_ph: 0, n_or: 0 };
        v.telemetry(&mut r.t);
        r.n_ph = r.t.ph_areas.len();
        r.n_or = r.t.or_areas.len();
        r.push_current();
        r
    }

    fn frame_len(&self) -> usize {
        TELE_SCALARS + N_ARTIC + 3 * (self.n_ph + self.n_or) + 2 * TELE_SCOPE
    }

    fn snap(&mut self, v: &mut HumanVoice) -> Result<(), String> {
        v.telemetry(&mut self.t);
        if self.t.ph_areas.len() != self.n_ph || self.t.or_areas.len() != self.n_or {
            return Err("the airway's section count changed during the render".into());
        }
        self.push_current();
        Ok(())
    }

    fn push_current(&mut self) {
        let t = &self.t;
        let d = &mut self.data;
        d.extend([t.ph_len, t.or_len, t.velum_port, t.f0, t.voicing, t.p_lung, t.out_rms, t.noise_level, t.noise_node as f64, t.gate, t.clock, t.lung_volume].map(|x| x as f32));
        for arr in [&t.artic, &t.ph_areas, &t.or_areas, &t.pressure_rms, &t.flow] {
            d.extend_from_slice(arr);
        }
        let step = SCOPE_POINTS / TELE_SCOPE;
        for arr in [&t.glottal_area, &t.glottal_flow] {
            d.extend((0..TELE_SCOPE).map(|i| arr[i * step]));
        }
        self.frames += 1;
        debug_assert_eq!(self.data.len(), self.frames as usize * self.frame_len());
    }

    fn bytes(&self, body: BodyMix) -> Vec<u8> {
        let mut b = Vec::with_capacity(48 + 4 * self.data.len());
        b.extend_from_slice(b"CHTL");
        for x in [TELE_VERSION, FS as u32, TELE_HOP as u32, self.frames, self.frame_len() as u32, N_ARTIC as u32, self.n_ph as u32, self.n_or as u32, TELE_SCOPE as u32] {
            b.extend_from_slice(&x.to_le_bytes());
        }
        for x in [body.female as f32, body.child as f32] {
            b.extend_from_slice(&x.to_le_bytes());
        }
        for x in &self.data {
            b.extend_from_slice(&x.to_le_bytes());
        }
        b
    }
}

const MOTION_HOP: usize = FS as usize / 50;
const MIC_HOP: usize = FS as usize / 100;

#[derive(Clone, Copy)]
struct MicPoint {
    t: f64,
    xyz: [f64; 3],
}

fn mic_path(value: Option<&serde_json::Value>, stage: Stage) -> Result<Vec<MicPoint>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    if !stage.mic {
        return Err("micPath requires stage.mic = true".into());
    }
    let keys = value.as_array().filter(|v| !v.is_empty()).ok_or("micPath must be a non-empty array")?;
    let mut path = Vec::with_capacity(keys.len() + 1);
    let mut previous = -1.;
    for (i, key) in keys.iter().enumerate() {
        let number = |field: &str| key.get(field).and_then(|x| x.as_f64()).filter(|x| x.is_finite())
            .ok_or_else(|| format!("micPath[{i}].{field} must be a finite number"));
        let t = number("t")?;
        if t < 0. || t <= previous {
            return Err(format!("micPath[{i}].t must be nonnegative and strictly increasing"));
        }
        let (x, y, z) = (number("x")?, number("y")?, number("z")?);
        if key.as_object().is_none_or(|fields| fields.len() != 4) {
            return Err(format!("micPath[{i}] accepts only t, x, y and z"));
        }
        Stage { mic_x: x, mic_y: y, mic_z: z, ..stage }.validate()
            .map_err(|e| format!("micPath[{i}]: {e}"))?;
        if i == 0 && t > 0. {
            path.push(MicPoint { t: 0., xyz: [stage.mic_x, stage.mic_y, stage.mic_z] });
        }
        path.push(MicPoint { t, xyz: [x, y, z] });
        previous = t;
    }
    Ok(path)
}

/// Move the cursor past reached keys. Only the coordinates change, with
/// one control tick every 10 ms regardless of the other recording clocks.
fn place_mic(v: &mut HumanVoice, path: &mut &[MicPoint], frame: usize) {
    let t = frame as f64 / FS;
    while path.len() > 1 && path[1].t <= t {
        *path = &path[1..];
    }
    let a = path[0];
    let [mic_x, mic_y, mic_z] = if let Some(b) = path.get(1) {
        let progress = (t - a.t) / (b.t - a.t);
        std::array::from_fn(|i| lerp(a.xyz[i], b.xyz[i], progress))
    } else {
        a.xyz
    };
    let stage = v.stage();
    let target = Stage { mic_x, mic_y, mic_z, ..stage };
    if target != stage {
        v.set_stage(target);
    }
}

/// The sidecar opens before rendering. Check both existing files and aliases
/// of as-yet unwritten outputs before truncating anything.
fn check_output_path(label: &str, path: &str, reserved: &[Option<&str>]) -> Result<(), String> {
    let p = Path::new(path);
    if label == "--motion" && p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wav")) {
        return Err("--motion expects a CSV path, not a WAV file".into());
    }
    if p.is_symlink() && !p.exists() {
        return Err(format!("{label} {path}: dangling symbolic link"));
    }
    if let Some(parent) = p.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{label} {path}: {e}"))?;
    }
    let resolve = |file: &Path| {
        file.canonicalize().ok().or_else(|| {
            let absolute = std::path::absolute(file).ok()?;
            Some(absolute.parent()?.canonicalize().ok()?.join(absolute.file_name()?))
        })
    };
    let target = resolve(p).ok_or_else(|| format!("{label} {path}: invalid path"))?;
    for &other in reserved.iter().flatten() {
        let conflict = format!("{label} {path} conflicts with {other}");
        if resolve(Path::new(other)).as_ref() == Some(&target) {
            return Err(conflict);
        }
        #[cfg(unix)]
        if let (Ok(a), Ok(b)) = (p.metadata(), std::fs::metadata(other)) {
            use std::os::unix::fs::MetadataExt;
            if (a.dev(), a.ino()) == (b.dev(), b.ino()) {
                return Err(conflict);
            }
        }
    }
    Ok(())
}

/// A separate stream so the existing replay formats and their clocks stay unchanged.
/// Frame 0 precedes the first sample. Later rows count completed audio frames per
/// channel. Only the last respiratory state is observed, without resetting it.
struct MotionCsv<'a> {
    path: &'a str,
    out: BufWriter<std::fs::File>,
}

impl<'a> MotionCsv<'a> {
    fn open(path: &'a str, v: &HumanVoice) -> Result<Self, String> {
        let mut csv = Self {
            path,
            out: BufWriter::new(std::fs::File::create(path).map_err(|e| format!("--motion {path}: {e}"))?),
        };
        csv.header(v).map_err(|e| format!("--motion {path}: {e}"))?;
        csv.snap(v, 0)?;
        Ok(csv)
    }

    fn header(&mut self, v: &HumanVoice) -> std::io::Result<()> {
        write!(self.out, "frame,time_s,cop_forward_m,rib_expansion_m,diaphragm_anterior_m,diaphragm_posterior_m,\
            abdomen_m,transmitted_height_cm,pressure_delta_cmH2O,hallux_n,weight_n,back_rest_n,feet_total_n,\
            feet_heel_n,feet_ball_n,feet_hallux_n,support_moment_nm,effort_fraction")?;
        for load in v.body_loads() {
            let name = load.name;
            write!(self.out, ",{name}_displacement_m,{name}_velocity_m_s,{name}_mass_kg")?;
        }
        writeln!(self.out)
    }

    fn row(&mut self, v: &HumanVoice, frame: usize) -> std::io::Result<()> {
        write!(self.out, "{frame},{}", frame as f64 / FS)?;
        for value in v.stage_motion() {
            write!(self.out, ",{value}")?;
        }
        let b = v.body_balance();
        let [heel, ball, toe] = b.feet_n;
        for value in [b.weight_n, b.back_rest_n, heel + ball + toe, heel, ball, toe, b.support_moment_nm, b.effort] {
            write!(self.out, ",{value}")?;
        }
        for load in v.body_loads() {
            write!(self.out, ",{},{},{}", load.displacement_m, load.velocity_m_s, load.mass_kg)?;
        }
        writeln!(self.out)
    }

    fn snap(&mut self, v: &HumanVoice, frame: usize) -> Result<(), String> {
        self.row(v, frame).map_err(|e| format!("--motion {}: {e}", self.path))
    }
}

/// Render like `render_blocks`, recording the articulators every `ARTIC_RATE`th of a second
/// (`artic`: frame i is the state at i / ARTIC_RATE s, plus one at the end) and/or the telemetry
/// every `TELE_HOP` samples (`tele`) and body motion at 50 Hz. The cadences are independent. Taking telemetry is the
/// only thing that resets its RMS levels. The voice runs sample by sample, so the sound is the
/// same either way.
fn render_tracked(
    v: &mut HumanVoice, out: &mut [f32], mut right: Option<&mut [f32]>, artic: bool, tele: bool, motion: Option<&str>,
    mut path: &[MicPoint],
) -> Result<(Vec<Vec<f64>>, Option<TeleRecorder>), String> {
    if !path.is_empty() {
        place_mic(v, &mut path, 0);
    }
    let mut next_mic = MIC_HOP;
    let a_hop = FS as usize / ARTIC_RATE;
    let frame = |v: &HumanVoice| ArticKey::ALL.iter().map(|k| js_round(v.artic.x.get(*k) * 1e4) / 1e4).collect();
    let mut frames = if artic { vec![frame(v)] } else { Vec::new() };
    let mut rec = if tele { Some(TeleRecorder::new(v)) } else { None };
    let mut motion = motion.map(|path| MotionCsv::open(path, v)).transpose()?;
    let mut next_m = MOTION_HOP;
    let n = out.len();
    let (mut pos, mut next_a, mut next_t) = (0usize, a_hop, TELE_HOP);
    while pos < n {
        let mut end = n;
        if artic {
            end = end.min(next_a);
        }
        if tele {
            end = end.min(next_t);
        }
        if motion.is_some() {
            end = end.min(next_m);
        }
        if path.len() > 1 {
            end = end.min(next_mic);
        }
        if let Some(r) = right.as_deref_mut() {
            for (left, right) in out[pos..end].chunks_mut(128).zip(r[pos..end].chunks_mut(128)) {
                v.render_stereo(left, right);
            }
        } else {
            render_blocks(v, &mut out[pos..end]);
        }
        pos = end;
        if path.len() > 1 && pos == next_mic {
            place_mic(v, &mut path, pos);
            next_mic += MIC_HOP;
        }
        if artic && (pos == next_a || pos == n) {
            frames.push(frame(v));
            next_a += a_hop;
        }
        if let Some(r) = rec.as_mut()
            && pos == next_t
        {
            r.snap(v)?;
            next_t += TELE_HOP;
        }
        if let Some(csv) = &mut motion
            && pos == next_m
        {
            csv.snap(v, pos)?;
            next_m += MOTION_HOP;
        }
    }
    if let Some(mut csv) = motion {
        csv.out.flush().map_err(|e| format!("--motion {}: {e}", csv.path))?;
    }
    Ok((frames, rec))
}

/// Legacy scores leave the source as it is. Complete saved voices reset
/// missing controls, including the folds and the lower tract.
fn check_mechanics(source: &serde_json::Value) -> Result<(), String> {
    if let Some(v) = source.get("tissue") {
        if !matches!(v.as_f64(), Some(0.0 | 1.0)) {
            return Err("source.tissue must be 0 or 1".to_owned());
        }
    }
    for (key, min, max) in [
        ("upperMass", 0.8, 1.2), ("foldCoupling", 0.8, 1.2), ("foldDamping", 0.8, 1.2),
        ("restGap", 0.7, 1.3), ("foldAsymmetry", 0.0, 0.12), ("abdomen", 0.14, 0.55),
        ("larynxHeight", -0.8, 0.8), ("pharynxWidth", 0.75, 1.30),
    ] {
        if source.get(key).is_some_and(|v| !v.as_f64().is_some_and(|x| (min..=max).contains(&x))) {
            return Err(format!("source.{key} must be in {min}..={max}"));
        }
    }
    Ok(())
}

/// The `"source"` of a melody file. A misspelt parameter is an error: it would be sung without it.
fn source_patch(j: Option<&serde_json::Value>) -> Result<SourcePatch, String> {
    let Some(j) = j else { return Ok(SourcePatch::NONE) };
    check_mechanics(j)?;
    let all = serde_json::to_value(SourcePatch::from_source(&DEFAULT_SOURCE)).map_err(|e| e.to_string())?;
    let known = all.as_object().ok_or("source")?;
    for k in j.as_object().ok_or("source must be an object")?.keys() {
        if !known.contains_key(k) {
            return Err(format!("source: unknown parameter {k:?}, choose from {}", known.keys().map(String::as_str).collect::<Vec<_>>().join(", ")));
        }
    }
    serde_json::from_value(j.clone()).map_err(|e| format!("source: {e}"))
}

/// Only the controls written by Sing's Save voice (src/ui/voiceSettings.ts).
/// Even when given a whole second score, keep the original part's notes, pitch,
/// style and vibrato. The optional type identifies the starting preset in the UI.
fn saved_voice(text: &str) -> Result<(BodyMix, SourcePatch), String> {
    use serde_json::Value;
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(name) = j.get("voice") {
        if name.as_str().and_then(voice_type).is_none() {
            return Err("unknown voice type".into());
        }
    }
    let field = |obj: &Value, key: &str, min: f64, max: f64| {
        obj[key].as_f64().filter(|x| (min..=max).contains(x))
            .ok_or_else(|| format!("expected {key} in {min}..={max}"))
    };
    let b = &j["body"];
    let note = |key: &str, min: f64, max: f64| -> Result<f64, String> {
        if b.get(key).is_none() { return Ok(0.0); }
        let x = field(b, key, 0.0, max)?;
        if x.fract() != 0.0 || (x > 0.0 && x < min) { return Err(format!("invalid {key}")); }
        Ok(x)
    };
    let low = note("low", 28.0, 84.0)?;
    let high = note("high", 33.0, 96.0)?;
    if low != 0.0 && high != 0.0 && high < low + 5.0 {
        return Err("the high note must be at least five semitones above the low note".into());
    }
    let take = field(b, "take", 0.0, 99.0)?;
    if take.fract() != 0.0 { return Err("take must be an integer".into()); }
    let body = BodyMix {
        female: field(b, "female", 0.0, 1.0)?,
        child: field(b, "child", 0.0, 1.0)?,
        traits: BodyTraits {
            size: field(b, "size", 0.8, 1.2)?,
            throat: field(b, "throat", 0.8, 1.25)?,
            folds: field(b, "folds", 0.6, 1.5)?,
            thickness: field(b, "thickness", 0.7, 1.3)?,
            tube: field(b, "tube", 0.85, 1.15)?,
            fossa: field(b, "fossa", 0.8, 1.2)?,
            sinuses: field(b, "sinuses", 0.0, 1.0)?,
            low, high, take,
        },
    };
    let s = &j["source"];
    check_mechanics(s)?;
    let unit = |key: &str| field(s, key, 0.0, 1.0).map(Some);
    let source = SourcePatch {
        pressure: Some(field(s, "pressure", 2.0, 22.0)?),
        tension: unit("tension")?,
        breathiness: unit("breathiness")?,
        brightness: unit("brightness")?,
        roughness: unit("roughness")?,
        fry: unit("fry")?,
        cheeks: unit("cheeks")?,
        falsetto: unit("falsetto")?,
        growl: unit("growl")?,
        onset: Some(field(s, "onset", -1.0, 1.0)?),
        chest: unit("chest")?,
        tissue: Some(s["tissue"].as_f64().unwrap_or(0.0)),
        upper_mass: Some(s["upperMass"].as_f64().unwrap_or(1.0)),
        fold_coupling: Some(s["foldCoupling"].as_f64().unwrap_or(1.0)),
        fold_damping: Some(s["foldDamping"].as_f64().unwrap_or(1.0)),
        rest_gap: Some(s["restGap"].as_f64().unwrap_or(1.0)),
        fold_asymmetry: Some(s["foldAsymmetry"].as_f64().unwrap_or(0.0)),
        abdomen: Some(s["abdomen"].as_f64().unwrap_or(0.35)),
        larynx_height: Some(s["larynxHeight"].as_f64().unwrap_or(DEFAULT_SOURCE.larynx_height)),
        pharynx_width: Some(s["pharynxWidth"].as_f64().unwrap_or(DEFAULT_SOURCE.pharynx_width)),
        strain: Some(field(&j, "strain", 0.0, 1.0)?),
        raw: Some(field(&j, "raw", 0.0, 1.0)?),
        inhale: Some(field(&j, "inhale", 0.0, 1.0)?),
        ..SourcePatch::NONE
    };
    Ok((body, source))
}

/// Keep the atlas out of ordinary renders. Iterate in atlas order so JSON key
/// order cannot change the rounding of accumulated masses and moments.
fn body_masses(value: &serde_json::Value) -> Result<Vec<[f64; 11]>, String> {
    const PARTS: &str = include_str!("../../../tools/anatomy/parts.tsv");
    let mut pending = std::collections::BTreeMap::new();
    for (id, value) in value.as_object().ok_or("bodyMass must be an object")? {
        let scale = value.as_f64().filter(|n| (0.5..=1.5).contains(n))
            .ok_or_else(|| format!("bodyMass.{id} must be a number in 0.5..=1.5"))?;
        pending.insert(id.as_str(), scale);
    }
    let mut changes = Vec::new();
    for line in PARTS.lines().skip(1) {
        if pending.is_empty() { break; }
        let mut fields = line.split('\t');
        let id = fields.next().unwrap();
        let Some(scale) = pending.remove(id) else { continue };
        if scale == 1.0 { continue; }
        // Skip name, link and group. A group index of -1 is a rigid part.
        let mut numbers = fields.skip(3);
        let mut change = [0.0; 11];
        change[2] = scale;
        for (i, x) in change.iter_mut().enumerate() {
            if i != 2 {
                *x = numbers.next().and_then(|s| s.parse().ok()).ok_or_else(|| format!("invalid parts.tsv row for {id}"))?;
            }
        }
        changes.push(change);
    }
    if let Some((id, _)) = pending.first_key_value() {
        return Err(format!("bodyMass: unknown part ID {id:?}"));
    }
    Ok(changes)
}

/// A melody from a JSON file: `{"bpm", "lyrics", "notes": [[midi, beats], ...], "preset"?, "natural"?, "vibrato"?, "support"?, "gain"?, "openness"?, "style"?, "posture"?, "nasal"?, "meter"?, "upbeat"?, "accent"?, "kobushi"?, "shakuri"?, "fall"?, "vibratoLate"?, "register"?, "pitchAdapt"?, "lungs"?, "catchBreath"?, "vibratoPulse"?, "vibratoShape"?, "softness"?, "voice"?, "body"?, "source"?, "stage"?, "bodyMass"?, "vowelDynamics"?, "vowelProfile"?}`.
/// `"bodyMass"` maps part IDs to mass multipliers in 0.5..=1.5. Supply it in the score or a separate file.
/// The score's optional `"stage"` holds posture and recording geometry, independent of `--voice-file`.
/// `{"mic":true,"micX":0,"micY":0.5,"micZ":0,"micWidth":0.17}` writes stereo, including with `--float`.
/// Distances in metres from the lips, +X singer's right, +Y forward, +Z up. Width is capsule spacing.
/// With `stage.mic` enabled, `"micPath":[{"t":0,"x":0,"y":0.5,"z":0},{"t":1.5,"x":0.3,"y":0.6,"z":0.2}]`
/// sets positions at absolute seconds from WAV start. Targets interpolate linearly at 100 Hz,
/// starting at the stage position if the first key is later than zero and holding the last one.
/// The receiver itself smooths a target change over approximately another 10 ms.
/// `"voice"` starts from a voice type (`voice::types`: "bass", "boysoprano", …): its build, its
/// source, its vibrato and its preset. `"body"` is a `BodyMix`, a name or `{"female", "child",
/// "size", "throat", "folds", "sinuses", "thickness", "tube", "fossa", "take", "low", "high"}`
/// (the last two the notes, MIDI, this person sings with ease); without it, the body on the command line or the voice
/// type's. `"source"` is a `SourcePatch` over all of these: any of the voice's own parameters
/// (`"pressure"`, `"tension"`, `"breathiness"`, `"cheeks"`, `"falsetto"`, `"growl"`, `"onset"` −1..1, `"chest"` 0..1, …).
/// `"preset"` selects the same starting controls as Sing ("solo", "opera", "sacred", "choral",
/// "classical", "pop", "kayo", "enka", "anime", "speech"), including the style and a 4-beat
/// meter. Explicit controls override these, including zeros. Without a preset the defaults below
/// still apply. `"natural"` (0..1, default 0) controls the glottal return and micro-variation.
/// `"openness"` is `SongOptions::openness`. `"style"` (none = the vowels' own throat),
/// `"posture"` (how much of it, 0..1, 1 by default) and
/// `"nasal"` (0..1, a faintly open velum on the vowels) are `SongOptions::style`, `posture` and
/// `nasal`. The pitch ornaments `"kobushi"`, `"shakuri"`, `"fall"` and `"vibratoLate"` (each 0..1;
/// left out: the style's own, `style_ornaments`; 0: none) are `SongOptions::kobushi`, `shakuri`,
/// `fall` and `vibrato_late`. `"register"` (0..1, head voice above the passaggio) and
/// `"pitchAdapt"` (0..1, the vowels follow the pitch) are `SongOptions::register` and `pitch_adapt`.
/// `"meter"` (beats in a bar, 0 = none), `"upbeat"` (beats
/// before the first bar line) and `"accent"` (0..1) give the strong beats a little more pressure
/// (`SongOptions::meter`, `bar_pos`, `accent`); rests count as beats.
/// `"lungs"` (0..1; the preset's, 1, or 0 without one, a bottomless breath) is `VoiceSource::lungs`: the voice
/// spends real air and breathes in where the breath is off; `"support"` is also its
/// `lung_support`. `"strain"` and `"raw"` (0..1, the preset's or 0) and `"inhale"` (0..1, 0 by default) are
/// `VoiceSource`'s: what a note outside the range does to the voice, how unsteady it is, and how loud it breathes in. `"catchBreath"` (0..1, 0 by default) is `SongOptions::catch_breath`: a breath
/// stolen from the end of a phrase that runs into the next.
/// `"vibratoPulse"` (0..1, 0 by default) is `VoiceSource::vibrato_pulse`: the lung pressure and the
/// folds' tension swing with the vibrato, and its extent and rate wander. `"vibratoShape"` (0..1, 0
/// by default) is `SongOptions::vibrato_shape`: each held vowel's vibrato takes the style's depth,
/// rate, growth and quickening (`sing::style_vibrato`), and differs a little from note to note.
/// `"softness"` (0..1, 0 by default) is `VoiceSource::softness`: a softer, darker voice (damped
/// upper formants, a longer open phase, a wider posterior gap, less breath noise).
/// `"support"` is `SongOptions::support`. `"gain"` scales the voice's output (1 by default): an open
/// vowel at this pressure is 5 dB over the output limiter's ceiling, which turns it back down and
/// flattens what the pressure does to its level, so a render that compares dynamics wants headroom (0.5).
/// One lyric syllable per sounding note; a note with midi <= 0 is a rest, which splits the
/// melody into phrases planned separately on one voice.
/// `render notes <in.json> <out> [body] [--voice-file person.json] [--body-mass parts.json] [--artic tracks.json] [--tele voice.tele] [--motion body.csv]`.
/// `--motion` streams body motion and support reactions at 50 Hz, including frame zero.
/// `--artic` also
/// writes the articulators over time (`{"rate", "body", "keys", "frames"}`), to animate a face in
/// sync; `--tele` writes the voice's whole telemetry over time (see `TeleRecorder`), which the
/// app's duet page replays on a 3D head. The melody file may give `"syllables"` (IPA
/// onset/nucleus/coda per sounding note, optional `"pitch"` bends) instead of `"lyrics"`: a
/// language front end's output (docs/language-front-ends.md).
pub fn notes(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let mut artic_out: Option<String> = None;
    let mut tele_out: Option<String> = None;
    let mut motion_out = None;
    let mut voice_file = None;
    let mut mass_file = None;
    let mut person = None;
    let mut rest = Vec::new();
    let mut it = a.iter();
    while let Some(x) = it.next() {
        if x == "--voice-file" {
            if person.is_some() { return Err("choose one --voice-file".into()); }
            let path = it.next().ok_or("--voice-file needs a file")?;
            voice_file = Some(path.as_str());
            let text = std::fs::read_to_string(path).map_err(|e| format!("--voice-file {path}: {e}"))?;
            person = Some(saved_voice(&text).map_err(|e| format!("--voice-file {path}: {e}"))?);
        } else if x == "--body-mass" {
            if mass_file.is_some() { return Err("choose one --body-mass file".into()); }
            let path = it.next().filter(|x| !x.is_empty() && !x.starts_with("--")).ok_or("--body-mass needs a file")?;
            mass_file = Some(path.as_str());
        } else if x == "--artic" {
            artic_out = Some(it.next().ok_or("--artic needs a file")?.clone());
        } else if x == "--tele" {
            tele_out = Some(it.next().ok_or("--tele needs a file")?.clone());
        } else if x == "--motion" {
            if motion_out.is_some() { return Err("choose one --motion file".into()); }
            let path = it.next().filter(|x| !x.is_empty() && !x.starts_with("--")).ok_or("--motion needs a CSV file")?;
            motion_out = Some(path.as_str());
        } else {
            rest.push(x.clone());
        }
    }
    let a = &rest[..];
    let input = a.first().ok_or("render notes <in.json> <out> [male|female|child] [--voice-file person.json] [--body-mass parts.json] [--artic tracks.json] [--tele voice.tele] [--motion body.csv]")?;
    let out_name = wav_name(arg(a, 1, "out/notes"));
    let text = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let j: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{input}: {e}"))?;
    let changes = match (j.get("bodyMass"), mass_file) {
        (Some(_), Some(_)) => return Err("choose one of bodyMass and --body-mass".into()),
        (Some(value), None) => body_masses(value)?,
        (None, Some(path)) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("--body-mass {path}: {e}"))?;
            let data: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("--body-mass {path}: {e}"))?;
            let value = data.get("bodyMass").ok_or_else(|| format!("--body-mass {path}: missing bodyMass"))?;
            if data.as_object().is_none_or(|obj| obj.len() != 1) {
                return Err(format!("--body-mass {path}: expected only bodyMass"));
            }
            body_masses(value).map_err(|e| format!("--body-mass {path}: {e}"))?
        }
        (None, None) => Vec::new(),
    };
    let kind = match j.get("voice") {
        None => None,
        Some(v) => {
            let id = v.as_str().ok_or("voice must be a string")?;
            Some(voice_type(id).ok_or_else(|| format!("unknown voice {id:?}, choose from {}", voice_types().map(|t| t.id).join(", ")))?)
        }
    };
    let mix: BodyMix = match (j.get("body"), a.get(2), kind) {
        (Some(b), _, _) => serde_json::from_value(b.clone()).map_err(|e| format!("body: {e}"))?,
        (None, None, Some(k)) => k.body,
        (None, name, _) => body_mix(name.map_or("male", |s| s.as_str()))?,
    };
    let mix = person.as_ref().map_or(mix, |(body, _)| *body);
    let patch = source_patch(j.get("source"))?;
    let stage = match j.get("stage") {
        None => Stage::default(),
        Some(value) if value.is_object() => {
            let stage: Stage = serde_json::from_value(value.clone()).map_err(|e| format!("stage: {e}"))?;
            stage.validate()?;
            stage
        }
        Some(_) => return Err("stage must be an object".into()),
    };
    let path = mic_path(j.get("micPath"), stage)?;
    let profile = match j.get("vowelProfile") {
        None => VowelProfile::Mean,
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| format!("vowelProfile: {e}"))?,
    };
    let dynamics = match j.get("vowelDynamics") {
        None => 0.0,
        Some(v) => v.as_f64().filter(|x| (0.0..=1.0).contains(x))
            .ok_or("vowelDynamics must be a number between 0 and 1")?,
    };
    let bpm = j["bpm"].as_f64().ok_or("bpm missing")?;
    let preset = match j.get("preset") {
        None => kind.map_or("", |k| k.style),
        Some(value) => {
            let id = value.as_str().ok_or("preset must be a string")?;
            if !STYLES.contains(&id) {
                return Err(format!("unknown singer preset {id:?}, choose from {}", STYLES.join(", ")));
            }
            id
        }
    };
    let defaults = singer_preset(preset);
    let vibrato = j["vibrato"].as_f64().unwrap_or(kind.map_or(35.0, |k| k.vibrato));
    let support = j["support"].as_f64().unwrap_or(defaults.support);
    let openness = j["openness"].as_f64().unwrap_or(defaults.openness);
    let style = j["style"].as_str().unwrap_or(preset).to_string();
    let posture = j["posture"].as_f64().or((!preset.is_empty()).then_some(defaults.posture));
    let nasal = j["nasal"].as_f64().unwrap_or(0.0);
    let meter = j["meter"].as_f64().unwrap_or(if preset.is_empty() { 0.0 } else { 4.0 });
    let upbeat = j["upbeat"].as_f64().unwrap_or(0.0);
    let accent = j["accent"].as_f64().unwrap_or(defaults.accent);
    let (kobushi, shakuri, fall, vibrato_late) = (j["kobushi"].as_f64(), j["shakuri"].as_f64(), j["fall"].as_f64(), j["vibratoLate"].as_f64());
    let register = j["register"].as_f64().unwrap_or(defaults.register);
    let pitch_adapt = j["pitchAdapt"].as_f64().unwrap_or(defaults.pitch_adapt);
    let lungs = j["lungs"].as_f64().unwrap_or(defaults.lungs);
    let strain = j["strain"].as_f64().unwrap_or(defaults.strain);
    let unsteady = j["raw"].as_f64().unwrap_or(defaults.raw);
    let inhale = j["inhale"].as_f64().unwrap_or(0.0);
    let catch_breath = j["catchBreath"].as_f64().unwrap_or(defaults.catch_breath);
    let vibrato_pulse = j["vibratoPulse"].as_f64().unwrap_or(defaults.vibrato_pulse);
    let vibrato_shape = j["vibratoShape"].as_f64().unwrap_or(defaults.vibrato_shape);
    let softness = j["softness"].as_f64().unwrap_or(0.0);
    let natural = j["natural"].as_f64().unwrap_or(defaults.natural);
    let raw: Vec<[f64; 2]> = serde_json::from_value(j["notes"].clone()).map_err(|e| format!("notes: {e}"))?;
    // "syllables" sing what a language front end wrote; otherwise the lyrics go through the front
    // ends, Latin script read as "lang" ("en", the default, "tr" or "es"), with "dialect" for Spanish
    let syl: Vec<Syllable> = if j.get("syllables").is_some() {
        // precomputed syllables carry their own sounds: `lang` and `dialect` are not read, so a
        // file with "lang": "ko" (or null) renders as it did before Spanish existed
        serde_json::from_value(j["syllables"].clone()).map_err(|e| format!("syllables: {e}"))?
    } else {
        let lang = match j.get("lang") {
            None => Lang::En,
            Some(l) => serde_json::from_value(l.clone()).map_err(|e| format!("lang: {e}"))?,
        };
        // the dialect field belongs to Spanish lyrics; an English notes file may carry one and
        // must render as it did on main
        let dialect = match j.get("dialect").filter(|_| lang == Lang::Es) {
            None => None,
            Some(d) => {
                let name = d.as_str().ok_or("dialect: expected a string")?;
                Some(spanish_dialect(name)?)
            }
        };
        sung_lyrics_dialect(j["lyrics"].as_str().ok_or("lyrics missing")?, lang, dialect)?
    };
    let sounding = raw.iter().filter(|n| n[0] > 0.0).count();
    if syl.len() != sounding {
        return Err(format!("{} syllables for {sounding} notes: {}", syl.len(),
            syl.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")));
    }
    let t0 = j["t0"].as_f64().unwrap_or(0.3);
    let beat = 60.0 / bpm;
    let mut v = HumanVoice::new(FS, mix.body(), 2);
    let first = raw.iter().find(|n| n[0] > 0.0).ok_or("no notes")?;
    v.set_stage(stage);
    v.set_vowel_dynamics(dynamics, profile);
    if !changes.is_empty() {
        v.set_body_masses(changes.into_iter())?;
    }
    v.set_source(&SourcePatch {
        f0: Some(midi_to_hz(first[0])),
        voiced: Some(true),
        pressure: Some(9.0),
        tension: Some(0.55),
        lungs: Some(lungs),
        lung_support: Some(support),
        vibrato_pulse: Some(vibrato_pulse),
        softness: Some(softness),
        natural: Some(natural),
        strain: Some(strain),
        raw: Some(unsteady),
        inhale: Some(inhale),
        ..Default::default()
    });
    if let Some(k) = kind {
        v.set_source(&k.source);
    }
    v.set_source(&patch);
    if let Some((_, voice)) = person {
        v.set_source(&voice);
    }
    v.output_gain *= j["gain"].as_f64().unwrap_or(1.0);
    let (mut t, mut k, mut end) = (t0, 0usize, 0.0f64);
    let mut phrase: Vec<SungNote> = Vec::new();
    let (mut start, mut beats, mut start_beats) = (t, 0.0f64, 0.0f64);
    let mut previous_beat = None;
    let mut flush = |phrase: &mut Vec<SungNote>, start: f64, start_beats: f64, finish: f64, v: &mut HumanVoice, end: &mut f64| {
        let Some(last) = phrase.last() else { return };
        let bar_pos = if meter > 0.0 { (start_beats - upbeat).rem_euclid(meter) } else { 0.0 };
        let plan = plan_song_after(phrase, &SongOptions { body: mix, bpm, t0: start, vibrato, natural, support, openness, meter, bar_pos, accent, style: style.clone(), posture, nasal, kobushi, shakuri, fall, vibrato_late, register, pitch_adapt, catch_breath, lungs: v.source.lungs, vibrato_shape }, previous_beat);
        previous_beat = Some(finish - last.beats * beat);
        v.schedule(&plan.gestures);
        *end = js_max(*end, plan.end);
        phrase.clear();
    };
    for n in &raw {
        if n[0] > 0.0 {
            if phrase.is_empty() {
                start = t;
                start_beats = beats;
            }
            phrase.push(SungNote { midi: n[0], beats: n[1], syl: syl[k].clone() });
            k += 1;
        } else {
            flush(&mut phrase, start, start_beats, t, &mut v, &mut end);
        }
        t += n[1] * beat;
        beats += n[1];
    }
    flush(&mut phrase, start, start_beats, t, &mut v, &mut end);
    if mass_file.is_some() || j.get("bodyMass").is_some() {
        let wav = Some(out_name.as_str());
        check_output_path("WAV", &out_name, &[Some(input), voice_file, mass_file])?;
        if let Some(path) = artic_out.as_deref() {
            check_output_path("--artic", path, &[Some(input), voice_file, mass_file, wav])?;
        }
        if let Some(path) = tele_out.as_deref() {
            check_output_path("--tele", path, &[Some(input), voice_file, mass_file, wav, artic_out.as_deref()])?;
        }
    }
    if let Some(path) = motion_out {
        check_output_path("--motion", path, &[Some(input), Some(&out_name), voice_file, mass_file, artic_out.as_deref(), tele_out.as_deref()])?;
    }
    let n = js_round(FS * (end + 0.4)) as usize;
    let mut out = vec![0f32; n];
    let mut right = stage.mic.then(|| vec![0f32; n]);
    let (frames, rec) = render_tracked(&mut v, &mut out, right.as_deref_mut(), artic_out.is_some(), tele_out.is_some(), motion_out, &path)?;
    let level = if let Some(r) = right {
        crate::wav::write_channels(&out_name, [&out, &r], FS as u32, ctx.float).map_err(|e| format!("{out_name}: {e}"))?;
        js_max(peak(&out), peak(&r))
    } else {
        ctx.write_wav(&out_name, &out)?;
        peak(&out)
    };
    println!("{out_name}: {} s, peak {}, {} notes", fixed(n as f64 / FS, 2), fixed(level, 3), sounding);
    if let Some(path) = motion_out {
        println!("{path}: {} motion frames every {MOTION_HOP} samples", 1 + n / MOTION_HOP);
    }
    if let Some(path) = &artic_out {
        let j = serde_json::json!({"rate": ARTIC_RATE, "body": mix.nearest().as_str(), "keys": ArticKey::NAMES, "frames": frames});
        std::fs::write(path, j.to_string()).map_err(|e| format!("{path}: {e}"))?;
        println!("{path}: {} frames at {ARTIC_RATE} Hz", frames.len());
    }
    if let (Some(path), Some(r)) = (&tele_out, rec) {
        std::fs::write(path, r.bytes(mix)).map_err(|e| format!("{path}: {e}"))?;
        println!("{path}: {} telemetry frames every {TELE_HOP} samples", r.frames);
    }
    Ok(())
}

/// The beatbox kit, each sound alone, and a preset pattern through the sequencer.
/// `render beatbox [outdir] [preset name | pattern] [body] [bpm] [bars]`
pub fn beatbox(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let out_dir = arg(a, 0, "out/beatbox");
    let preset_name = arg(a, 1, "Boots and cats");
    let body_name = arg(a, 2, "male");
    let b = body(body_name)?;
    let voice = || {
        let mut v = HumanVoice::new(FS, b, 2);
        v.set_articulation(&beat_ready(body_name.into()), None);
        v.set_source(&SourcePatch {
            f0: Some(100.0),
            voiced: Some(true),
            pressure: Some(8.0),
            ..Default::default()
        });
        v.set_gate(0.0);
        v
    };
    let at = |t: f64| js_round(t * FS) as usize;

    // ---- each sound alone
    let mut player = BeatPlayer::new();
    player.body = body_name.into();
    let mut rows: Vec<String> = Vec::new();
    let n = js_round(FS * 0.5) as usize;
    let mut strip = vec![0f32; js_round(FS * 0.5 * BEAT_SOUNDS.len() as f64) as usize];
    for (idx, s) in BEAT_SOUNDS.iter().enumerate() {
        let mut v = voice();
        let hit = 0.25;
        let mut gs = Vec::new();
        player.gestures(&BeatStep::new(s.id), hit, 0.15, &mut gs);
        v.schedule(&gs);
        let mut out = vec![0f32; n];
        render_blocks(&mut v, &mut out);
        let abs = |i: usize| (out[i] as f64).abs();
        // the event: its peak within [hit − 30 ms, hit + 80 ms]; onset = first sample from
        // hit − 40 ms that reaches a quarter of that peak
        let mut pk = 0.0;
        for i in at(hit - 0.03)..at(hit + 0.08) {
            pk = js_max(pk, abs(i));
        }
        let mut on = at(hit);
        for i in at(hit - 0.04)..at(hit + 0.08) {
            if abs(i) > 0.25 * pk {
                on = i;
                break;
            }
        }
        // energy before the hit (set-up noise) relative to the hit
        let mut pre = 0.0;
        for i in at(hit - 0.15)..at(hit - 0.04) {
            pre = js_max(pre, abs(i));
        }
        // what follows: level 60–150 ms after the hit (unwanted voicing shows up here)
        let mut tail = 0.0;
        for i in at(hit + 0.06)..at(hit + 0.15) {
            tail = js_max(tail, abs(i));
        }
        rows.push(format!(
            "{} {} onset {} ms  peak {}  set-up {} dB  tail {} dB  lead-in {} ms",
            pad_end(s.id, 4),
            pad_end(s.name, 13),
            pad_start(&fixed((on as f64 / FS - hit) * 1000.0, 1), 6),
            fixed(pk, 3),
            fixed(20.0 * log10(js_max(1e-6, pre) / pk), 1),
            fixed(20.0 * log10(js_max(1e-6, tail) / pk), 1),
            fixed(BeatPlayer::lead_in(s.id, body_name.into()) * 1000.0, 0),
        ));
        strip[idx * n..(idx + 1) * n].copy_from_slice(&out);
        let file: String =
            s.id.chars()
                .map(|c| if c.is_ascii_alphabetic() { c } else { '_' })
                .collect();
        ctx.write_wav(&format!("{out_dir}/{file}.wav"), &out)?;
    }
    println!("{}", rows.join("\n"));
    ctx.write_wav(&format!("{out_dir}/kit.wav"), &strip)?;

    // ---- a pattern, two bars, through the sequencer exactly as the worklet ran it
    // a preset by name, or a pattern in beat notation (with optional bpm and bar count)
    let preset = BEAT_PRESETS
        .iter()
        .find(|p| p.name.to_lowercase() == preset_name.to_lowercase());
    let (name, text, mut bpm, swing) = match preset {
        Some(p) => (p.name, p.text, p.bpm, p.swing),
        None if parse_beat(preset_name).iter().any(Option::is_some) => ("pattern", preset_name, 100.0, 0.0),
        None => (BEAT_PRESETS[0].name, BEAT_PRESETS[0].text, BEAT_PRESETS[0].bpm, BEAT_PRESETS[0].swing),
    };
    if let Some(b) = a.get(3) {
        bpm = b.parse().map_err(|_| format!("bad bpm {b:?}"))?;
    }
    let bars: f64 = match a.get(4) {
        Some(n) => n.parse().map_err(|_| format!("bad bar count {n:?}"))?,
        None => 2.0,
    };
    let mut v = voice();
    let mut seq = BeatPlayer::new();
    seq.body = body_name.into();
    seq.set_steps(&parse_beat(text));
    seq.set_tempo(bpm, swing);
    seq.start(v.clock);
    let total = js_round(
        FS * (BeatPlayer::HORIZON + bars * seq.steps().len() as f64 * seq.step_dur() + 0.3),
    ) as usize;
    let mut out = vec![0f32; total];
    for block in out.chunks_mut(128) {
        let clock = v.clock;
        seq.tick(clock, &mut |gs: &[Gesture]| v.schedule(gs));
        v.render(block);
    }
    let file = format!("{out_dir}/{}.wav", slug(name));
    ctx.write_wav(&file, &out)?;
    println!(
        "pattern \"{}\": {} s, peak {} -> {file}",
        name,
        fixed(total as f64 / FS, 2),
        fixed(peak(&out), 3)
    );
    Ok(())
}

/// A creature's sustained note and calls; level, stability and pitch.
/// `render creature [creatureId] [outdir]`
pub fn creature(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let id = arg(a, 0, "songbird");
    let out_dir = arg(a, 1, "out/creatures");
    let def = creature_by_id(id).ok_or_else(|| {
        format!(
            "unknown creature {id}; have {}",
            CREATURES
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    let mut v = CreatureVoice::new(def, FS, &[]);
    let mut out: Vec<f32> = Vec::new();
    let t = Instant::now();
    let render_for =
        |v: &mut CreatureVoice, out: &mut Vec<f32>, sec: f64| -> std::ops::Range<usize> {
            let n = js_round(sec * FS) as usize;
            let start = out.len();
            out.resize(start + n, 0.0);
            for block in out[start..].chunks_mut(128) {
                v.render(block);
            }
            start..start + n
        };
    // sustained note at the default pitch
    let pitch_param = def.params.iter().find(|p| p.role == Some(ParamRole::Pitch));
    let voices = def.param_index("voices");
    if let Some(k) = voices {
        v.set_params(&[(k, 0.0)]); // single voice for the pitch check
    }
    v.set_gate(1.0);
    let sus = render_for(&mut v, &mut out, 1.2);
    v.set_gate(0.0);
    render_for(&mut v, &mut out, 0.4);
    if let Some(k) = voices {
        v.set_params(&[(k, 0.5)]);
    }
    let mut pitch_report = String::new();
    if let Some(p) = pitch_param {
        let s = sus.start + js_round(0.6 * FS) as usize;
        let frame: Vec<f64> = out[s..s + 4096].iter().map(|&x| x as f64).collect();
        let est = yin_pitch(
            &frame,
            FS,
            YinOpts {
                min_f0: Some(js_max(20.0, p.min * 0.5)),
                max_f0: Some(js_min(12000.0, p.max * 2.0)),
                ..Default::default()
            },
        );
        pitch_report = format!(
            "target {} Hz, measured {} Hz (aperiodicity {})",
            num(p.default),
            fixed(est.f0, 1),
            fixed(est.aperiodicity, 2)
        );
    }
    for call in &def.calls {
        v.play_call_id(call.id, None, 1.0);
        let dur = call.keys[call.keys.len() - 1].t + 0.5;
        render_for(&mut v, &mut out, dur);
    }
    let ms = ms_since(t);
    let total = out.len() as f64;
    let bad = out.iter().filter(|x| !x.is_finite()).count();
    let file = format!("{out_dir}/{id}.wav");
    ctx.write_wav(&file, &out)?;
    println!(
        "{}: {} s in {} ms ({}% RT, internal {} Hz)  peak {}  non-finite {bad}",
        def.name,
        fixed(total / FS, 1),
        fixed(ms, 0),
        fixed(ms / 1000.0 / (total / FS) * 100.0, 1),
        num(v.fs),
        fixed(peak(&out), 3)
    );
    println!("  {pitch_report}");
    Ok(())
}

/// The calibrated vowels through the real-time voice; LPC formants and YIN f0 from the audio.
/// `render vowels [body] [out]`
pub fn vowels(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let body_name = arg(a, 0, "male");
    let b = body(body_name)?;
    let default_out = format!("out/vowels-{body_name}");
    let name = arg(a, 1, &default_out);
    let f0 = match body_name {
        "female" => 205.0,
        "child" => 260.0,
        _ => 110.0,
    };
    let mut voice = HumanVoice::new(FS, b, 2);
    voice.set_source(&SourcePatch::f0(f0));
    let list = ["i", "e", "ɛ", "æ", "ɑ", "ɔ", "o", "u", "ʌ", "ɝ"];
    let seg = 0.6;
    let mut out = vec![0f32; js_round(FS * seg * list.len() as f64) as usize];
    let table = &vowel_table()[body_name];
    let t = Instant::now();
    let block = 128;
    let mut pos = 0;
    'vowels: for ipa in list {
        voice.set_articulation(&table[ipa].artic, Some(true));
        let n = js_round(FS * seg) as usize;
        let mut i = 0;
        while i < n {
            let local = i as f64 / FS;
            voice.set_gate(if local < seg - 0.12 { 1.0 } else { 0.0 });
            let len = block.min(out.len() - pos);
            voice.render(&mut out[pos..pos + len]);
            pos += block;
            if pos >= out.len() {
                break 'vowels;
            }
            i += block;
        }
    }
    let ms = ms_since(t);
    let secs = out.len() as f64 / FS;
    println!(
        "{body_name}: rendered {} s in {} ms → {}% of real time; peak {}",
        fixed(secs, 1),
        fixed(ms, 0),
        fixed(ms / 1000.0 / secs * 100.0, 1),
        fixed(peak(&out), 3)
    );
    for (k, ipa) in list.iter().enumerate() {
        let c = js_round(FS * (k as f64 * seg + 0.3)) as usize;
        let frame = &out[c..c + 1536];
        let ds: Vec<f64> = (0..384)
            .map(|i| {
                (frame[4 * i] as f64
                    + frame[4 * i + 1] as f64
                    + frame[4 * i + 2] as f64
                    + frame[4 * i + 3] as f64)
                    / 4.0
            })
            .collect();
        let fm = estimate_formants(
            &ds,
            FS / 4.0,
            FormantOpts {
                order: Some(12),
                ..Default::default()
            },
        );
        let y: Vec<f64> = out[c..c + 2400].iter().map(|&x| x as f64).collect();
        let est = yin_pitch(
            &y,
            FS,
            YinOpts {
                min_f0: Some(60.0),
                ..Default::default()
            },
        );
        let reference = &table[*ipa].formants;
        let lpc: String = fm
            .iter()
            .take(3)
            .map(|f| pad_start(&fixed(f.freq, 0), 5))
            .collect();
        let model: String = reference
            .iter()
            .take(3)
            .map(|f| pad_start(&num(*f), 5))
            .collect();
        println!(
            "  {} f0={}  LPC {lpc}   model {model}",
            pad_end(ipa, 2),
            fixed(est.f0, 1)
        );
    }
    ctx.write_wav(&wav_name(name), &out)?;
    Ok(())
}

/// Map a CLI dialect name to the Spanish engine preset.
pub fn spanish_dialect(name: &str) -> Result<Dialect, String> {
    chimera::phonetics::spanish::dialect_preset(name)
        .ok_or_else(|| format!("unknown Spanish dialect {name:?}; have neutro, rioplatense, castellano"))
}

/// Split `render spanish` args into the positionals and the optional `--dialect name`. The flag may
/// come before or after the text and body; stripping it keeps it from being read as either.
fn spanish_args(a: &[String]) -> Result<(String, String, String, Dialect), String> {
    let mut rest = Vec::new();
    let mut dialect = NEUTRO;
    let mut it = a.iter();
    while let Some(x) = it.next() {
        if x == "--dialect" {
            dialect = spanish_dialect(it.next().ok_or("--dialect needs neutro, rioplatense, or castellano")?)?;
        } else {
            rest.push(x.clone());
        }
    }
    let name = arg(&rest, 0, "out/spanish").to_string();
    let text = arg(&rest, 1, "Hola, ¿cómo estás?").to_string();
    let body_name = arg(&rest, 2, "male").to_string();
    Ok((name, text, body_name, dialect))
}

/// Spanish text through its spelling rules and the selected dialect.
/// `render spanish <out> ["Texto español."] [body] [--dialect ...]`
pub fn spanish(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let (name, text, body_name, dialect) = spanish_args(a)?;
    let mut g = SpanishG2P::new();
    g.set_dialect(dialect);
    let s = say_phrases(&g.to_phrases(&text), &body_name, false, Lang::Es)?;
    println!("{}", s.shown);
    let file = wav_name(&name);
    ctx.write_wav(&file, &s.out)?;
    println!("wrote {file}  {} s", fixed(s.out.len() as f64 / FS, 2));
    Ok(())
}

#[cfg(test)]
mod spanish_cli_tests {
    use super::{spanish_args, spanish_dialect};
    use chimera::phonetics::spanish::{CASTELLANO, NEUTRO, RIOPLATENSE};

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn spanish_cli_dialects_match_engine_presets() {
        assert_eq!(spanish_dialect("neutro").unwrap(), NEUTRO);
        assert_eq!(spanish_dialect("rioplatense").unwrap(), RIOPLATENSE);
        assert_eq!(spanish_dialect("castellano").unwrap(), CASTELLANO);
        assert!(spanish_dialect("other").is_err());
    }

    #[test]
    fn the_dialect_flag_after_the_positionals_does_not_become_the_body() {
        // review: `render spanish out "alto" --dialect castellano` read the flag as the body
        let (name, text, body, dialect) =
            spanish_args(&args(&["out", "alto", "--dialect", "castellano"])).unwrap();
        assert_eq!((name.as_str(), text.as_str(), body.as_str()), ("out", "alto", "male"));
        assert_eq!(dialect, CASTELLANO);
        // and before them it works too
        let (name, text, body, dialect) =
            spanish_args(&args(&["--dialect", "rioplatense", "out", "alto", "female"])).unwrap();
        assert_eq!((name.as_str(), text.as_str(), body.as_str()), ("out", "alto", "female"));
        assert_eq!(dialect, RIOPLATENSE);
        // no flag: the neutro default, no words eaten
        let (_, text, _, dialect) = spanish_args(&args(&["out", "alto"])).unwrap();
        assert_eq!(text, "alto");
        assert_eq!(dialect, NEUTRO);
        assert!(spanish_args(&args(&["out", "--dialect"])).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic_path_interpolates_all_three_coordinates_from_the_stage_and_holds_the_endpoint() {
        let stage = Stage { mic: true, mic_x: 1., mic_y: 0.5, mic_z: -1., mic_width: 0.28, lean: 14., neck: -9., ..Stage::default() };
        let keys = serde_json::json!([{"t":0.5,"x":-1,"y":1.5,"z":1},{"t":1.5,"x":0,"y":0.5,"z":0}]);
        let points = mic_path(Some(&keys), stage).unwrap();
        let mut path = points.as_slice();
        let mut v = HumanVoice::new(FS, body("male").unwrap(), 2);
        v.set_stage(stage);
        for (ticks, mic_x, mic_y, mic_z) in [(0, 1., 0.5, -1.), (25, 0., 1., 0.), (50, -1., 1.5, 1.),
                                           (75, -0.75, 1.25, 0.75), (150, 0., 0.5, 0.), (300, 0., 0.5, 0.)] {
            place_mic(&mut v, &mut path, ticks * MIC_HOP);
            assert_eq!(v.stage(), Stage { mic_x, mic_y, mic_z, ..stage });
        }
    }

    #[test]
    fn mechanical_controls_are_checked_in_scores_and_saved_voices() {
        use serde_json::{Value, json};
        let legacy = include_str!("../tests/voice-settings.json");
        let (_, old) = saved_voice(legacy).unwrap();
        assert_eq!(old.tissue, Some(0.0));
        assert_eq!(old.fold_asymmetry, Some(0.0));
        assert_eq!(old.abdomen, Some(0.35));
        assert_eq!((old.larynx_height, old.pharynx_width), (Some(0.0), Some(1.0)));
        assert_eq!([old.upper_mass, old.fold_coupling, old.fold_damping, old.rest_gap], [Some(1.0); 4]);
        let mut voice: Value = serde_json::from_str(legacy).unwrap();
        let src = json!({"tissue":1,"upperMass":1.2,"foldCoupling":0.8,"foldDamping":1.12,"restGap":0.7,"foldAsymmetry":0.07,"abdomen":0.48,
                         "larynxHeight":-0.4,"pharynxWidth":1.25});
        let part = source_patch(Some(&src)).unwrap();
        voice["source"].as_object_mut().unwrap().extend(src.as_object().unwrap().clone());
        let (_, saved) = saved_voice(&voice.to_string()).unwrap();
        for p in [part, saved] {
            assert_eq!((p.larynx_height, p.pharynx_width), (Some(-0.4), Some(1.25)));
        }
        assert_eq!((part.abdomen, saved.abdomen), (Some(0.48), Some(0.48)));
        assert_eq!((part.fold_asymmetry, saved.fold_asymmetry), (Some(0.07), Some(0.07)));
        assert_eq!((part.tissue, part.upper_mass, part.fold_coupling, part.fold_damping, part.rest_gap),
                   (saved.tissue, saved.upper_mass, saved.fold_coupling, saved.fold_damping, saved.rest_gap));
        for (key, bad) in [("tissue", json!(0.5)), ("tissue", json!(false)), ("upperMass", Value::Null),
            ("foldCoupling", json!("1.0")), ("foldDamping", json!(1.21)), ("restGap", json!(0.69)),
            ("abdomen", json!(0.13)), ("abdomen", json!(0.56)),
            ("larynxHeight", json!(-0.81)), ("larynxHeight", json!(0.81)), ("larynxHeight", Value::Null),
            ("pharynxWidth", json!(0.74)), ("pharynxWidth", json!(1.31)), ("pharynxWidth", json!("1")),
            ("foldAsymmetry", json!(-0.01)), ("foldAsymmetry", json!(0.121))] {
            let mut invalid = voice.clone();
            invalid["source"][key] = bad;
            assert!(source_patch(Some(&invalid["source"])).unwrap_err().contains(key));
            assert!(saved_voice(&invalid.to_string()).unwrap_err().contains(key));
        }
    }

    #[test]
    fn a_source_with_a_parameter_nobody_has_is_an_error_naming_it() {
        let p = source_patch(Some(&serde_json::json!({ "growl": 0.4, "cheeks": 1.0 }))).unwrap();
        assert_eq!((p.growl, p.cheeks, p.falsetto), (Some(0.4), Some(1.0), None));
        assert_eq!((p.larynx_height, p.pharynx_width), (None, None));
        let e = source_patch(Some(&serde_json::json!({ "grwl": 0.4 }))).unwrap_err();
        assert!(e.contains("grwl") && e.contains("falsetto"), "{e}");
        assert!(source_patch(Some(&serde_json::json!(3))).is_err());
    }

    #[test]
    fn a_demo_song_whose_words_read_as_nothing_is_an_error_naming_it() {
        // review of #157: with a lexicon that has no entry for its characters, 送别 read as no
        // syllables and `render song` panicked dividing by their count
        let song = DEMO_SONGS.iter().find(|s| s.name == "送别").expect("送别");
        let syl = lyrics_in(song.lyrics, &EnglishG2P::new(), &MandarinLexicon::new(), Lang::En);
        assert!(syl.is_empty());
        let e = demo_song_notes(song, &syl, 0.0).unwrap_err();
        assert!(e.contains("送别"), "{e}");
    }

    #[test]
    fn every_demo_song_reads_with_the_dictionaries_loaded_once() {
        let g = g2p().unwrap();
        let lex = zh().unwrap();
        for song in DEMO_SONGS {
            let syl = lyrics_in(song.lyrics, &g, &lex, Lang::En);
            let notes = demo_song_notes(song, &syl, 0.0).unwrap();
            assert_eq!(notes.len(), song.notes.len(), "{}", song.name);
        }
    }
}
