//! Kana lyrics → sung syllables. One mora is one note, the convention of Japanese singing: each
//! kana (or a kana with a small ゃゅょ or small vowel) is one syllable whose text is the kana as
//! typed, and ん and a long vowel's second half get notes of their own. A vowel is one of あ a̠,
//! い i, う ɯ̠, え e, お o.
//!
//! The script this front end claims is hiragana, katakana (with ー) and half-width katakana. **It
//! claims no Han character:** kanji go to the Mandarin front end (docs/language-front-ends.md, "Not
//! yet": which language a Han text is needs a per-song setting), so Japanese lyrics are typed in
//! kana, as in most singing editors. There is no kanji dictionary.
//!
//! What the front end decides (docs/language-front-ends.md, "Japanese"):
//! - Consonants: し ɕ, ち tɕ, つ ts, ふ ɸ, ひ ç, じ/ぢ dʑ, ず/づ z, に ɲ, ら行 ɾ, わ w, や行 j. The
//!   ざ行 is dz at the start of a word and after ん, z between vowels. Yōon (きゃ = kʲ j a, the
//!   consonant palatalised, but not ぎゃ's g, whose closure it opens; しゃ ɕa, ちゃ tɕa, じゃ dʑa,
//!   にゃ ɲa, which already carry their palatal; ひゃ hʲ j a, louder than the palatal fricative) and the small-kana loanword sounds (ふぁ ɸa, てぃ ti, うぃ wi, ちぇ tɕe, ヴ v…).
//! - Aspiration: the voiceless stops say theirs (k 70 ms, p t 50), because English's positional
//!   rule only aspirates a stop right before a vowel, which would make the k of きゃ (k j a) differ
//!   from the k of か for no reason. ち and つ say nothing.
//! - ん is a mora, so it is a note: a hum for the whole note on the nasal of the sound after it
//!   (m before p b m, n before t d n ts z ɾ tɕ dʑ ɲ, ŋ before k g, a vowel, a glide, a fricative or
//!   at the end of a word), the note's nucleus. The note before closes into it (a short coda of the
//!   same nasal, its vowel nasalised over its end), so かん is one movement, [kãŋ] [ŋ].
//! - っ is a mora, so it is a note: the vowel before goes on into it, and it ends in the long
//!   consonant after it (the closure of a stop, the frication of a fricative or affricate, held
//!   longer out of that note). Before a vowel, a glide, ɾ, ん or the end of a word a glottal stop
//!   cuts the note before and is held, silent, through っ's note. At the start of a word there is
//!   no note to go on from and it is dropped.
//! - Long vowels sing as melisma notes that continue the previous vowel, one note per kana: ー (and
//!   〜 inside a word); a vowel kana that repeats the vowel of the mora before it (おお, ああ, きい,
//!   ゆう); and the spelling おう → oo (えい is sung e, i). The rule is wrong when the う is a real
//!   syllable of its own (the う of 思う, written おもう, would sing as a continued o): a hyphen
//!   between the kana ("おも-う") starts a note of its own, read as the kana is written.
//! - が行 is [g]. A singer who nasalises it inside a word (鼻濁音, [ŋ]) types か゚ き゚ く゚ け゚ こ゚ (か and ゜): which
//!   words take it is a choice of style, and many singers no longer do it.
//! - は and へ are read as written (ha, he); type わ and え for the particle readings (the
//!   greetings こんにちは and こんばんは are read wa). を is o.
//!
//! No pitch accent and no vowel devoicing in a song: a sung note carries its own pitch, and a devoiced
//! vowel would be a silent note. No pitch bends. Spoken kana have both ([`to_phrases`]).

use super::inventory::phoneme;
use super::syllables::FrontEnd;
use super::{Intonation, Phrase, Segment, Syllable};
use crate::anatomy::human::BodyMix;

const VOWELS: [&str; 5] = ["a̠", "i", "ɯ̠", "e", "o"];

/// Kana this front end reads: hiragana, katakana and half-width katakana letters.
pub fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | '\u{FF66}'..='\u{FF9D}')
}

/// Marks that only continue a word: the long-vowel marks ー and 〜, the voicing marks, the iteration
/// marks ゝ ゞ ヽ ヾ, and the hyphen that starts a note of its own.
fn is_mark(c: char) -> bool {
    matches!(c, '-' | '\u{30FC}' | '\u{FF70}' | '\u{301C}' | '\u{FF5E}' | '\u{3099}'..='\u{309E}' | '\u{30FD}' | '\u{30FE}' | '\u{FF9E}' | '\u{FF9F}')
}

/// Half-width katakana U+FF66.. as full-width.
const HALFWIDTH: &str = "ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";

/// A kana's voiced form (か → が, う → ゔ), or None.
fn voiced(c: char) -> Option<char> {
    let u = c as u32;
    let v = match u {
        0x304B..=0x3062 if (u - 0x304B) % 2 == 0 => u + 1,
        0x3064..=0x3069 if (u - 0x3064) % 2 == 0 => u + 1,
        0x306F..=0x307D if (u - 0x306F) % 3 == 0 => u + 1,
        0x3046 => 0x3094,
        _ => return None,
    };
    char::from_u32(v)
}

/// The small vowel after ゔ in the voiced form of わ ゐ ゑ を (ヷ ヸ ヹ ヺ, or the kana and a voicing
/// mark: [va] [vi] [ve] [vo]), or None.
fn voiced_w(c: char) -> Option<char> {
    match c {
        'わ' => Some('ぁ'),
        'ゐ' => Some('ぃ'),
        'ゑ' => Some('ぇ'),
        'を' => Some('ぉ'),
        _ => None,
    }
}

/// The nasal が row, 鼻濁音, has no letters of its own: か゚ is か and a half-voicing mark, as pronunciation
/// dictionaries write it. Inside this file each is one private-use letter.
const NASAL_GA: &str = "\u{E000}\u{E001}\u{E002}\u{E003}\u{E004}";

/// A kana's half-voiced form (は → ぱ, か → か゚), or None.
fn semivoiced(c: char) -> Option<char> {
    let u = c as u32;
    if let Some(i) = "かきくけこ".chars().position(|k| k == c) {
        return NASAL_GA.chars().nth(i);
    }
    if (0x306F..=0x307D).contains(&u) && (u - 0x306F) % 3 == 0 { char::from_u32(u + 2) } else { None }
}

/// One kana as hiragana, with the characters it was typed as.
type Kana = (char, String);

/// The word as hiragana: katakana and half-width folded, voicing marks and iteration marks applied.
fn normalise(word: &str) -> Vec<Kana> {
    let mut out: Vec<Kana> = Vec::new();
    for ch in word.chars() {
        let full = match ch {
            '\u{FF66}'..='\u{FF9D}' => HALFWIDTH.chars().nth(ch as usize - 0xFF66).unwrap_or(ch),
            other => other,
        };
        let u = full as u32;
        match ch {
            '\u{3099}' | '\u{309B}' | '\u{FF9E}' | '\u{309A}' | '\u{309C}' | '\u{FF9F}' => {
                let semi = matches!(ch, '\u{309A}' | '\u{309C}' | '\u{FF9F}');
                let mut small = None;
                if let Some(last) = out.last_mut() {
                    if let Some(v) = if semi { semivoiced(last.0) } else { voiced(last.0) } {
                        last.0 = v;
                    } else if let (false, Some(vowel)) = (semi, voiced_w(last.0)) {
                        // ﾜﾞ and ワ + U+3099 read as ヷ does
                        last.0 = 'ゔ';
                        small = Some(vowel);
                    }
                    last.1.push(ch);
                }
                if let Some(vowel) = small {
                    out.push((vowel, String::new()));
                }
            }
            '\u{309D}' | '\u{30FD}' | '\u{309E}' | '\u{30FE}' => {
                if let Some(prev) = out.last().map(|k| k.0).filter(|&c| base(c).is_some()) {
                    let voicing = matches!(ch, '\u{309E}' | '\u{30FE}');
                    match (voicing, voiced(prev), voiced_w(prev)) {
                        // わゞ is わ then ヷ, as わゝ + U+3099 is (review of #148: it sang wa.wa)
                        (true, None, Some(vowel)) => {
                            out.push(('ゔ', ch.to_string()));
                            out.push((vowel, String::new()));
                        }
                        (true, Some(v), _) => out.push((v, ch.to_string())),
                        _ => out.push((prev, ch.to_string())),
                    }
                }
            }
            // ヷ ヸ ヹ ヺ: v + a small vowel, the reading of わ ゐ ゑ を with a voicing mark
            '\u{30F7}'..='\u{30FA}' => {
                let vowel = voiced_w(['わ', 'ゐ', 'ゑ', 'を'][(u - 0x30F7) as usize]).unwrap_or('ぁ');
                out.push(('ゔ', ch.to_string()));
                out.push((vowel, String::new()));
            }
            // 〜 and ～ hold a vowel like ー
            '\u{301C}' | '\u{FF5E}' => out.push(('ー', ch.to_string())),
            _ => {
                let hira = if (0x30A1..=0x30F6).contains(&u) { char::from_u32(u - 0x60).unwrap_or(full) } else { full };
                out.push((hira, ch.to_string()));
            }
        }
    }
    out
}

/// Consonant rows: the five kana of a row (a i u e o) and each one's consonant.
const ROWS: [(&str, [&str; 5]); 13] = [
    ("かきくけこ", ["k"; 5]),
    ("がぎぐげご", ["g"; 5]),
    // か゚ き゚ く゚ け゚ こ゚, the nasal が row (see `semivoiced`)
    (NASAL_GA, ["ŋ"; 5]),
    ("さしすせそ", ["s", "ɕ", "s", "s", "s"]),
    ("ざじずぜぞ", ["z", "dʑ", "z", "z", "z"]),
    ("たちつてと", ["t", "tɕ", "ts", "t", "t"]),
    ("だぢづでど", ["d", "dʑ", "z", "d", "d"]),
    ("なにぬねの", ["n", "ɲ", "n", "n", "n"]),
    ("はひふへほ", ["h", "ç", "ɸ", "h", "h"]),
    ("ばびぶべぼ", ["b"; 5]),
    ("ぱぴぷぺぽ", ["p"; 5]),
    ("まみむめも", ["m"; 5]),
    ("らりるれろ", ["ɾ"; 5]),
];

/// A base kana's consonant ("" for none) and vowel.
fn base(c: char) -> Option<(&'static str, &'static str)> {
    for (kana, cons) in &ROWS {
        if let Some(i) = kana.chars().position(|k| k == c) {
            return Some((cons[i], VOWELS[i]));
        }
    }
    Some(match c {
        'あ' => ("", "a̠"),
        'い' | 'ゐ' => ("", "i"),
        'う' => ("", "ɯ̠"),
        'え' | 'ゑ' => ("", "e"),
        'お' | 'を' => ("", "o"),
        'や' => ("j", "a̠"),
        'ゆ' => ("j", "ɯ̠"),
        'よ' => ("j", "o"),
        // わ is written [ɰa] (lips compressed, not rounded), but sung with the inventory's ɰ, the
        // tongue alone, a listener heard ら and the recogniser lost the word (わたし as 新): w
        'わ' | 'ゎ' => ("w", "a̠"),
        'ゔ' => ("v", "ɯ̠"),
        'ゕ' => ("k", "a̠"),
        'ゖ' => ("k", "e"),
        _ => return None,
    })
}

fn small_vowel(c: char) -> Option<usize> {
    "ぁぃぅぇぉ".chars().position(|k| k == c)
}

fn small_y(c: char) -> Option<&'static str> {
    Some(match c {
        'ゃ' => "a̠",
        'ゅ' => "ɯ̠",
        'ょ' => "o",
        _ => return None,
    })
}

/// Consonants that already carry their palatalisation: a yōon after them has no j of its own.
fn is_palatal(c: &str) -> bool {
    matches!(c, "ɕ" | "tɕ" | "dʑ" | "ɲ" | "ç")
}

/// A mora, before notes are made of them.
enum Mora {
    /// onset consonants (IPA), the vowel, the kana typed, and which of あいうえお it is (a vowel kana
    /// may continue the vowel before it)
    Syl { onset: Vec<&'static str>, vowel: &'static str, src: String, plain: Option<usize> },
    /// ん
    Nasal(String),
    /// っ
    Sokuon(String),
    /// ー
    Long(String),
    /// a hyphen: the kana after it starts a note of its own
    Break,
}

fn moras(kana: &[Kana]) -> Vec<Mora> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < kana.len() {
        let (c, src) = &kana[i];
        let mut src = src.clone();
        i += 1;
        match c {
            'ん' => out.push(Mora::Nasal(src)),
            'っ' => out.push(Mora::Sokuon(src)),
            'ー' => out.push(Mora::Long(src)),
            '-' => out.push(Mora::Break),
            // small kana that follow no kana of their own are read like the full-size ones
            'ゃ' | 'ゅ' | 'ょ' => out.push(Mora::Syl { onset: vec!["j"], vowel: small_y(*c).unwrap(), src, plain: None }),
            'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' => {
                let k = small_vowel(*c).unwrap();
                out.push(Mora::Syl { onset: vec![], vowel: VOWELS[k], src, plain: Some(k) });
            }
            _ => {
                let Some((cons, vowel)) = base(*c) else { continue };
                let mut onset: Vec<&'static str> = if cons.is_empty() { vec![] } else { vec![cons] };
                let mut vowel = vowel;
                let plain = (cons.is_empty() && *c != 'を').then(|| VOWELS.iter().position(|v| *v == vowel).unwrap());
                if let Some((next, next_src)) = kana.get(i) {
                    if let Some(k) = small_vowel(*next) {
                        // ふぁ ɸa, てぃ ti, ちぇ tɕe, うぃ wi, くぁ kwa, いぇ je; あぁ is a lengthened あ
                        let joined = match c {
                            'う' if k != 2 => Some(vec!["w"]),
                            'い' if k == 3 => Some(vec!["j"]),
                            'く' | 'ぐ' => Some(vec![cons, "w"]),
                            'あ' | 'い' | 'う' | 'え' | 'お' | 'を' | 'ゐ' | 'ゑ' => None,
                            _ if cons.is_empty() => None,
                            _ => Some(onset.clone()),
                        };
                        if let Some(o) = joined {
                            onset = o;
                            vowel = VOWELS[k];
                            src.push_str(next_src);
                            i += 1;
                        }
                    } else if let Some(v) = small_y(*next) {
                        // きゃ k j a; しゃ ɕa carries its own palatal
                        let joined = match cons {
                            "" if *c == 'い' => Some(vec!["j"]),
                            "" | "j" => None,
                            // ひゃ: h at the palate and its glide. As [ça], with no glide, the
                            // fricative was 36 dB under the vowel and a listener heard no ひ
                            "ç" => Some(vec!["h", "j"]),
                            c if is_palatal(c) => Some(vec![c]),
                            c => Some(vec![c, "j"]),
                        };
                        if let Some(o) = joined {
                            onset = o;
                            vowel = v;
                            src.push_str(next_src);
                            i += 1;
                        }
                    }
                }
                let plain = plain.filter(|_| onset.is_empty());
                out.push(Mora::Syl { onset, vowel, src, plain });
            }
        }
    }
    out
}

/// How much longer than a single one the consonant after a っ is held (s), or as long as the っ's
/// note leaves it (the planner shortens it to fit). Twice a single consonant, 150 ms at least, as
/// it was first, is a geminate in speech, but inside a sung note of half a second it was not heard
/// as one (がっこう as 過去).
const GEMINATE_HOLD: f64 = 0.25;
/// ん is a hum for the whole of its note, and the vowel before closes into it: the note before
/// ends in a short coda of the same nasal (s), its vowel nasalised over this share of its end, in
/// one movement (`Syllable::closing`). A listener chose this, on long notes and short ones, over
/// the vowel going on into ん's note and closing onto the nasal at its end, which on a two-beat
/// ん was heard as "ka...n" (an ACE Studio singer hums ん the same way). At 0.6 s a mora the hum
/// had been heard as two sounds too: listen at a natural tempo.
const N_CODA: f64 = 0.08;
const N_CLOSING: f64 = 0.2;
const N_LEAD: f64 = 0.6;
/// the planner's factor for a sung consonant's spoken length (`sing.rs`)
const SUNG_CONSONANT: f64 = 0.8;
/// The glide of ぎゃ ぎゅ ぎょ (s).
const YOON_GLIDE_AFTER_G: f64 = 0.03;

/// A consonant as the front end says it. Japanese voiceless stops are aspirated, less than
/// English's: k 50 ms, p and t 35 at the start of a word, and [`medial_stop`] inside one. They were 70
/// and 50, set when a recogniser lost shorter ones (ぱん as はん); a Japanese singer's are 18 and 13 even
/// after a rest (PJS, hill-climb log "Sung か came in late").
/// The affricates ち つ say nothing and are sung as the planner sings an affricate.
fn consonant(ipa: &str) -> Segment {
    let vot = match ipa {
        "k" => Some(0.05),
        "p" | "t" => Some(0.035),
        _ => None,
    };
    Segment { aspirated: vot.map(|_| true), vot, ..Segment::new(ipa) }
}

/// A voiceless stop between vowels: the folds part less, and shut as the closure opens. The voice follows the
/// burst by 21 ms for k and 9-13 for p and t with these; a singer's by 14-25 and 9-13 (PJS). At 28 and 18 it
/// took 33 and 20. It is held as long as his: the voice is off 84, 76 and 81 ms for k, t and p, and at the 40-60 a
/// sung stop has otherwise, a woman's ぱ stopped hers for half as long.
fn medial_stop(ipa: &str) -> Segment {
    let (dur, vot) = match ipa {
        "k" => (0.082, 0.018),
        "p" => (0.088, 0.012),
        _ => (0.076, 0.012),
    };
    Segment { aspirated: Some(true), dur: Some(dur), vot: Some(vot), short_ramp: Some(true), abduction_scale: Some(0.35), ..Segment::new(ipa) }
}

/// The consonant a singer makes between two vowels, where it isn't the one that starts a word: the voice hardly
/// stops for it. [ɣ] and [β], the usual が and ば between vowels, are nearer PJS's singer than the closed stops, and so
/// are [ʑ] for じ (his voice goes on through it; ours stopped) and a わ and や made with less of the lips and tongue.
/// ら keeps its tap, a light one: a short [l] measured nearer his (hill-climb log, "Sung か came in late"), but
/// the user chose the tap. The voiceless ones part the folds for less time: さ kept the voice off 138 ms to his 110, し 158 to 114,
/// ふ 150 to 82.
fn between_vowels(ipa: &str) -> Option<Segment> {
    let (say, dur, abduction_scale) = match ipa {
        "t" => return Some(medial_stop("t̪")),
        "k" | "p" => return Some(medial_stop(ipa)),
        "h" => ("ɦ", None, None),
        "g" => return Some(Segment { dur: Some(0.05), short_ramp: Some(true), ..Segment::new("ɣ") }),
        "b" => return Some(Segment { dur: Some(0.045), short_ramp: Some(true), ..Segment::new("β") }),
        "s" => ("s", Some(0.065), Some(0.7)),
        "ɕ" => ("ɕ", Some(0.07), Some(0.8)),
        "ɸ" => ("ɸ", Some(0.05), Some(0.8)),
        "ts" => ("ts", Some(0.085), None),
        "tɕ" => ("tɕ", Some(0.085), None),
        "dʑ" => ("ʑ", Some(0.06), None),
        "w" => ("w\u{31c}", None, None),
        "j" => ("j\u{31e}", None, None),
        "d" | "ɾ" => return Some(Segment { short_ramp: Some(true), ..Segment::new(ipa) }),
        _ => return None,
    };
    Some(Segment { dur, abduction_scale, ..Segment::new(say) })
}

/// The most of a short note's time its next consonant may take, the wait for the voice included. A consonant's own
/// length leaves a sixteenth (0.12 s) so little vowel that its pitch is already the next note's. Between vowels
/// 0.15-0.2 s apart PJS's singer gives voiceless consonants 0.49 of the time and voiced ones 0.32.
const ONSET_SHARE: f64 = 0.45;

/// How long the voice comes in after a consonant is over (s, `Syllable::voice_lag`), so that it can come in on
/// the beat: with none, か's came in 80 ms late and さ's 35. A Japanese singer's vowels start on the beat within
/// 13 ms, whatever the consonant and however long it is (PJS).
fn voice_lag(onset: &[Segment]) -> Option<f64> {
    let last = onset.last()?;
    last.vot.or(match last.ipa.as_str() {
        "s" | "ɕ" => Some(0.034),
        "h" | "ç" | "ɸ" => Some(0.027),
        "tɕ" | "ts" => Some(0.018),
        "ɾ" => Some(0.02),
        "b" | "d" | "g" => Some(0.015),
        _ => None,
    })
}

/// A mora's onset. ざ行 is an affricate at the start of a word and after ん, a fricative between vowels.
fn onset_segments(onset: &[&str], affricate: bool) -> Vec<Segment> {
    let mut segs: Vec<Segment> = onset.iter().map(|c| consonant(if affricate && *c == "z" { "dz" } else { c })).collect();
    // a yōon's consonant is palatalised: the tongue body is at the j while it is made
    if segs.len() == 2 && segs[1].ipa == "j" {
        if matches!(segs[0].ipa.as_str(), "g" | "ŋ") {
            // but not ぎゃ's: the tongue body is what closes a velar, and
            // palatalised it let the voice through (the closure 15-20 dB under
            // the vowel, where が's is silent), so a listener heard no ぎ. The
            // glide is short, so the release is next to the vowel
            segs[1].dur = Some(YOON_GLIDE_AFTER_G);
        } else {
            segs[0].palatalized = Some(true);
        }
    }
    segs
}

/// The nasal a ん hums before this mora: that of a stop, affricate, nasal or tap after it, else
/// (a vowel, a glide, a fricative, the end of a word) a velar one. One of m n ŋ, the nasals the
/// planner closes a rhyme onto.
fn nasal_before(next: Option<&Mora>) -> &'static str {
    let Some(Mora::Syl { onset, .. }) = next else { return "ŋ" };
    match onset.first().copied().unwrap_or("") {
        "p" | "b" | "m" => "m",
        "t" | "d" | "n" | "ts" | "z" | "dz" | "ɾ" | "tɕ" | "dʑ" | "ɲ" => "n",
        _ => "ŋ",
    }
}

/// Whether the consonant after a っ can be held (a stop, fricative or affricate; not a glide or tap).
fn can_geminate(next: Option<&Mora>) -> bool {
    matches!(next, Some(Mora::Syl { onset, .. }) if onset.first().is_some_and(|c| !matches!(*c, "j" | "w" | "ɾ")))
}

/// The greetings こんにちは and こんばんは end in the particle は, read wa.
fn greeting(kana: &mut [Kana]) {
    let hira: String = kana.iter().map(|k| k.0).collect();
    if let (true, Some(last)) = (hira == "こんにちは" || hira == "こんばんは", kana.last_mut()) {
        last.0 = 'わ';
    }
}

/// One word of kana → its sung syllables, the last marked as the word's end.
pub fn word_syllables(word: &str) -> Vec<Syllable> {
    let mut kana = normalise(word);
    greeting(&mut kana);
    let ms = moras(&kana);
    let mut out: Vec<Syllable> = Vec::with_capacity(ms.len());
    // the chain's first note (a coda is sung after the chain, and the planner reads it from here),
    // and the vowel the last mora sang (what a vowel kana may continue)
    let mut head: Option<usize> = None;
    let mut last_vowel: Option<&str> = None;
    let mut geminate = false;
    let mut after_nasal = false;
    // whether the last note sings a vowel that ん or っ can go on from
    let mut sings_vowel = false;
    for (k, m) in ms.iter().enumerate() {
        let next = ms.get(k + 1);
        match m {
            Mora::Syl { onset, vowel, src, plain } => {
                let continues = plain.is_some_and(|p| last_vowel.is_some_and(|l| l == *vowel || (p == 2 && l == "o")));
                if continues {
                    let nucleus = out.last().map(|s| s.nucleus.clone()).unwrap_or_default();
                    out.push(Syllable { text: src.clone(), nucleus, melisma: Some(true), ..Default::default() });
                } else {
                    let mut segs = onset_segments(onset, after_nasal || out.is_empty());
                    if let (true, Some(first), Some(hold)) = (geminate, segs.first_mut(), out.last_mut()) {
                        // The song can close before the beat. A live key has no
                        // lookahead, so begin closing on っ and release on か.
                        let spoken = phoneme(&first.ipa, BodyMix::MALE).map_or(0.07, |d| d.dur);
                        first.dur = Some(spoken * SUNG_CONSONANT + GEMINATE_HOLD);
                        hold.live_hold = Some(first.ipa.clone());
                    }
                    // Word-medial voiceless stops can have a much shorter
                    // lag (Ogasawara 2011), and the other consonants are
                    // weaker between vowels too. Keep the long closure of
                    // っ, a post-nasal attack and a yōon as they are. /s/
                    // also links across word spaces.
                    let linked_onset = match onset.as_slice() {
                        [c] if last_vowel.is_some() && !geminate && !after_nasal => between_vowels(c).map(Box::new),
                        ["s"] if !geminate && !after_nasal => Some(Box::new(Segment { abduction_scale: Some(0.5), ..Segment::new("s") })),
                        _ => None,
                    };
                    let voice_lag = voice_lag(&segs);
                    // (not after っ: its closure is meant to be long, and っ's own note is before it)
                    let onset_share = (!geminate && !segs.is_empty()).then_some(ONSET_SHARE);
                    out.push(Syllable { text: src.clone(), onset: segs, linked_onset, voice_lag, onset_share, held_onset: geminate, nucleus: Segment::new(sung_vowel(vowel)), ..Default::default() });
                    head = Some(out.len() - 1);
                    last_vowel = Some(vowel);
                    sings_vowel = true;
                }
                geminate = false;
                after_nasal = false;
            }
            Mora::Long(src) => {
                if let Some(prev) = out.last() {
                    let nucleus = prev.nucleus.clone();
                    out.push(Syllable { text: src.clone(), nucleus, melisma: Some(true), ..Default::default() });
                }
                geminate = false;
                after_nasal = false;
            }
            Mora::Nasal(src) => {
                // a hum, the nasal as the note's nucleus, held for the whole note
                let hum = nasal_before(next);
                let humming = out.last().is_some_and(|p| matches!(p.nucleus.ipa.as_str(), "m" | "n" | "ŋ"));
                if humming {
                    // a second ん goes on with the hum
                    let nucleus = out.last().map(|p| p.nucleus.clone()).unwrap_or_default();
                    out.push(Syllable { text: src.clone(), nucleus, melisma: Some(true), ..Default::default() });
                } else {
                    // the chain before closes into it (the planner reads a chain's coda from its
                    // first note); with no vowel before it (the start of a word) it starts on its own
                    if let (Some(h), true) = (head, sings_vowel) {
                        out[h].coda = vec![Segment { dur: Some(N_CODA), ..Segment::new(hum) }];
                        out[h].closing = Some(N_CLOSING);
                        out[h].nasal_lead = Some(N_LEAD);
                    }
                    out.push(Syllable { text: src.clone(), nucleus: Segment::new(hum), ..Default::default() });
                    head = Some(out.len() - 1);
                    sings_vowel = false;
                }
                last_vowel = None;
                geminate = false;
                after_nasal = true;
            }
            Mora::Sokuon(src) => {
                if let (Some(h), Some(prev)) = (head, out.last()) {
                    if can_geminate(next) {
                        // the note before goes on into っ's note, which ends in the long consonant
                        let nucleus = prev.nucleus.clone();
                        out.push(Syllable { text: src.clone(), nucleus, melisma: Some(true), ..Default::default() });
                        geminate = true;
                    } else {
                        // nothing to hold: a glottal stop cuts the voice, and holds through っ's note
                        if out[h].coda.is_empty() {
                            out[h].coda.push(Segment::new("ʔ"));
                        }
                        out.push(Syllable { text: src.clone(), nucleus: Segment::new("ʔ"), ..Default::default() });
                        head = Some(out.len() - 1);
                        sings_vowel = false;
                    }
                }
                last_vowel = None;
                after_nasal = false;
            }
            Mora::Break => {
                last_vowel = None;
                geminate = false;
                after_nasal = false;
            }
        }
    }
    out
}

/// The Japanese front end: kana, by the rules above (no data needed).
pub struct Japanese;

impl FrontEnd for Japanese {
    fn starts(&self, c: char) -> bool {
        // the half-width long-vowel mark ｰ sits among the half-width kana, but like ー it only
        // continues a word: a stray one started a word that gave no notes, and the next word was
        // read in its place ("в ｰ лесу́" lost the в)
        is_kana(c) && c != '\u{FF70}'
    }
    fn continues(&self, c: char) -> bool {
        is_kana(c) || is_mark(c)
    }
    fn word(&self, word: &str) -> Vec<Syllable> {
        word_syllables(word)
    }
}

// ---------------------------------------------------------------- speech

/// One mora of read speech (s): words of three last 418 ms at an ordinary rate (Hirata & Amano 2010), from the
/// first closure's end.
const MORA: f64 = 0.15;
/// A consonant's length against its median in spontaneous speech, whose morae last about 105 ms.
const READ: f64 = MORA / 0.105;
/// The least closure the tongue and lips finish in (s).
const LEAST_CLOSURE: f64 = 0.045;
/// The least a voiced vowel is left (s).
const LEAST_VOWEL: f64 = 0.07;
/// What っ adds to the closure or frication after it (s): long stops are 2.4 to 2.8 times short ones ...
const SPOKEN_GEMINATE: f64 = 0.1;
/// ... and the vowel before one is this much longer (73.5 against 58.1 ms).
const BEFORE_GEMINATE: f64 = 1.25;
/// ん's share of a mora.
const SPOKEN_N: f64 = 0.85;
/// A devoiced vowel after a fricative or an affricate is that consonant held on, this share of the vowel's length; the
/// rest is whispered.
const HISS_ON: f64 = 0.85;
/// How much longer a voiceless fricative sounds than its span (s): the folds are still parting before it and closing after.
const SPILL: f64 = 0.02;

/// The pitch, in semitones from the speaker's: a high mora at the start of a sentence, a phrase's first low mora and
/// the morae after an accent under it, how far the next phrase starts lower after an accented word and
/// after a flat one, how much each mora falls, the lowest a high goes, a statement's last mora, and a
/// question's rise. Guesses, by the shape of Tokyo pitch, not fitted to speakers.
const HIGH: f64 = 3.0;
const INITIAL_LOW: f64 = -3.0;
const ACCENT_FALL: f64 = -5.0;
const DOWNSTEP: f64 = 1.5;
const FLAT_STEP: f64 = 0.5;
const MORA_FALL: f64 = 0.1;
const LOWEST_HIGH: f64 = -0.5;
const FINAL_LOW: f64 = -1.5;
const QUESTION_RISE: f64 = 6.0;

/// A consonant's median length in spontaneous speech (ms): the Corpus of Spontaneous Japanese's singletons
/// (ICPhS 2019). ち つ じ there are closures alone; here with their frication. The glides and the tap are guesses.
fn spoken_ms(ipa: &str) -> f64 {
    match ipa {
        "p" | "t" | "t̪" => 49.0,
        "k" => 44.0,
        "b" => 39.0,
        "d" => 26.0,
        "g" => 21.0,
        "ɸ" => 58.0,
        "s" | "ɕ" | "h" | "ç" => 55.0,
        "z" | "v" => 49.0,
        "tɕ" | "ts" => 72.0,
        "dʑ" | "dz" => 58.0,
        "m" => 52.0,
        "n" | "ɲ" | "ŋ" => 44.0,
        "ɾ" => 20.0,
        _ => 40.0,
    }
}

fn spoken_dur(ipa: &str) -> f64 {
    let d = spoken_ms(ipa) * 0.001 * READ;
    match ipa {
        "b" | "d" | "g" => d.max(LEAST_CLOSURE),
        "s" | "ɕ" | "h" | "ç" | "ɸ" | "tɕ" | "ts" => d - SPILL,
        _ => d,
    }
}

fn is_voiceless(ipa: &str) -> bool {
    matches!(ipa, "p" | "t" | "t̪" | "k" | "s" | "ɕ" | "h" | "ç" | "ɸ" | "ts" | "tɕ")
}

/// The vowels as sung: い, え and お are Japanese's own. On [i e o] a song had an い as open as an American's,
/// and an お opened toward [ɔ] (the English rule, `planner::open_neighbour`) until it was half-way to あ.
fn sung_vowel(v: &str) -> &str {
    match v {
        "i" => "i\u{31d}",
        "e" => "e̞",
        "o" => "o\u{31d}",
        _ => v,
    }
}

/// The vowels as said. え and お are more open than [e o], お more than the sung one.
fn spoken_vowel(v: &str) -> &str {
    match v {
        "i" => "i\u{31d}",
        "e" => "e̞",
        "o" => "o̞",
        _ => v,
    }
}

/// A voiceless stop's release as spoken: far less breath than a sung one, and least inside a word, where the median
/// burst is 16 ms for t and 25 for k (the same corpus).
fn speak_stop(s: &mut Segment, initial: bool, geminate: bool) {
    let k = match s.ipa.as_str() {
        "k" => true,
        "p" | "t" => false,
        _ => return,
    };
    if initial {
        s.vot = Some(if k { 0.05 } else { 0.035 });
        return;
    }
    s.vot = Some(if k { 0.028 } else { 0.018 });
    s.short_ramp = Some(true);
    s.abduction_scale = Some(if geminate { 0.6 } else { 0.42 });
    if s.ipa == "t" && s.palatalized != Some(true) {
        s.ipa = "t̪".into();
    }
}

/// A mora as said.
struct Said {
    onset: Vec<Segment>,
    /// the vowel, ん's nasal or っ's glottal stop
    rhyme: Segment,
    /// a mora with no start of its own: a long vowel's second half, or ん
    second_half: bool,
    high: bool,
    word_end: bool,
}

/// Marks after the mora the pitch falls after (は'し): the apostrophe of kana for Japanese synthesizers and the IPA's ꜜ.
fn is_accent(c: char) -> bool {
    matches!(c, '\'' | '’' | 'ꜜ')
}

/// One word, or a word and its particles, said as one accent phrase; and whether it has an accent.
fn say_word(typed: &str) -> (Vec<Said>, bool) {
    let word: String = typed.chars().filter(|c| !is_accent(*c)).collect();
    // the morae before the mark; nothing before it is no accent
    let accent = typed.char_indices().find(|(_, c)| is_accent(*c)).map_or(0, |(i, _)| {
        moras(&normalise(&typed[..i])).iter().filter(|m| !matches!(m, Mora::Break)).count()
    });
    let mut kana = normalise(&word);
    greeting(&mut kana);
    let ms = moras(&kana);
    let mut out: Vec<Said> = Vec::with_capacity(ms.len());
    let mut last_vowel: Option<&str> = None;
    let mut after_nasal = false;
    let mut geminate = false;
    // the mora said, counting っ, which has no sound of its own to put a pitch on
    let mut n = 0;
    for (k, m) in ms.iter().enumerate() {
        let next = ms.get(k + 1);
        if !matches!(m, Mora::Break) {
            n += 1;
        }
        let high = |second_half: bool| (n > 1 || accent == 1 || second_half) && (accent == 0 || n <= accent);
        match m {
            Mora::Syl { onset, vowel, plain, .. } => {
                // おう is oo and えい is ee when spoken (せんせい), where a song sings the い
                let continues = plain.is_some_and(|p| last_vowel.is_some_and(|l| l == *vowel || (p == 2 && l == "o") || (p == 1 && l == "e")));
                if continues {
                    let v = last_vowel.unwrap();
                    out.push(Said { onset: Vec::new(), rhyme: Segment { dur: Some(MORA), ..Segment::new(spoken_vowel(v)) }, second_half: true, high: high(false), word_end: false });
                } else {
                    let mut segs = onset_segments(onset, after_nasal || out.is_empty());
                    if let Some(s) = segs.first_mut() {
                        speak_stop(s, out.is_empty(), geminate);
                    }
                    for s in &mut segs {
                        s.dur = Some(s.dur.unwrap_or_else(|| spoken_dur(&s.ipa)));
                    }
                    if let (true, Some(s)) = (geminate, segs.first_mut()) {
                        s.dur = s.dur.map(|d| d + SPOKEN_GEMINATE);
                    }
                    let taken: f64 = onset.iter().map(|c| spoken_dur(c)).sum();
                    let mut dur = (MORA - taken).max(LEAST_VOWEL);
                    if matches!(next, Some(Mora::Sokuon(_))) {
                        dur *= BEFORE_GEMINATE;
                    }
                    // the folds part this much before a voiceless fricative's span, out of the vowel
                    if matches!(next, Some(Mora::Syl { onset, .. }) if onset.first().is_some_and(|c| is_voiceless(c) && !matches!(*c, "p" | "t" | "k"))) {
                        dur += SPILL;
                    }
                    last_vowel = Some(vowel);
                    out.push(Said { onset: segs, rhyme: Segment { dur: Some(dur), ..Segment::new(spoken_vowel(vowel)) }, second_half: false, high: high(false), word_end: false });
                }
                after_nasal = false;
                geminate = false;
            }
            Mora::Long(_) => {
                if let Some(v) = last_vowel {
                    out.push(Said { onset: Vec::new(), rhyme: Segment { dur: Some(MORA), ..Segment::new(spoken_vowel(v)) }, second_half: true, high: high(false), word_end: false });
                }
                geminate = false;
            }
            Mora::Nasal(_) => {
                out.push(Said { onset: Vec::new(), rhyme: Segment { dur: Some(MORA * SPOKEN_N), ..Segment::new(nasal_before(next)) }, second_half: true, high: high(false), word_end: false });
                last_vowel = None;
                after_nasal = true;
                geminate = false;
            }
            Mora::Sokuon(_) => {
                if can_geminate(next) {
                    geminate = true;
                } else if !out.is_empty() {
                    out.push(Said { onset: Vec::new(), rhyme: Segment { dur: Some(SPOKEN_GEMINATE), ..Segment::new("ʔ") }, second_half: false, high: high(false), word_end: false });
                }
                last_vowel = None;
                after_nasal = false;
            }
            Mora::Break => last_vowel = None,
        }
    }
    // a word whose first syllable is long or closes on ん starts nearly high
    if accent != 1 && out.get(1).is_some_and(|m| m.second_half && m.high) {
        out[0].high = true;
    }
    if let Some(m) = out.last_mut() {
        m.word_end = true;
    }
    (out, accent > 0)
}

/// い and う lose their voice between voiceless consonants, and after one at the end of a statement (です, ます): the
/// Tokyo rule, not in two morae running, nor on the mora the pitch falls after.
fn devoice(ms: &mut [Said], accents: &[bool], question: bool) {
    for i in 0..ms.len() {
        let close = matches!(ms[i].rhyme.ipa.as_str(), "i\u{31d}" | "ɯ̠");
        let before = ms[i].onset.last().is_some_and(|c| is_voiceless(&c.ipa));
        let after = match ms.get(i + 1) {
            Some(m) => m.onset.first().is_some_and(|c| is_voiceless(&c.ipa)),
            None => !question && i > 0,
        };
        if !(close && before && after) || accents[i] || i > 0 && ms[i - 1].rhyme.devoiced == Some(true) {
            continue;
        }
        let m = &mut ms[i];
        m.rhyme.devoiced = Some(true);
        // す is a long [s], not [s] and a whispered vowel; く is its release, whispered
        let hiss = m.onset.last_mut().filter(|c| !matches!(c.ipa.as_str(), "p" | "t" | "t̪" | "k"));
        if let (Some(c), Some(v)) = (hiss, m.rhyme.dur) {
            c.dur = c.dur.map(|d| d + HISS_ON * v);
            m.rhyme.dur = Some((1.0 - HISS_ON) * v);
        }
        // the folds stay apart into the stop after it (した); narrowed as between vowels, they buzzed through it
        if let Some(c) = ms.get_mut(i + 1).and_then(|m| m.onset.first_mut()) {
            c.abduction_scale = None;
        }
    }
}

/// Kana text → phrases of speech: mora-timed, with え and お as said, long vowels, devoiced い and う, and Tokyo pitch.
/// There is no dictionary, so a word is flat (low, then high) unless an apostrophe marks the mora its pitch falls after:
/// は'し chopsticks, はし' bridge, はし edge. Spaces divide the accent phrases, best a word with its
/// particles ("わたしわ がくせいです"); は and へ are read as written, as in a song. Kanji are skipped.
pub fn to_phrases(text: &str) -> Vec<Phrase> {
    let mut phrases = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    // the pitch a high mora is at, falling through a sentence
    let mut top = HIGH;
    for c in text.chars().chain(['\n']) {
        if is_kana(c) || is_mark(c) || is_accent(c) {
            word.push(c);
            continue;
        }
        if word.chars().any(is_kana) {
            words.push(std::mem::take(&mut word));
        }
        word.clear();
        let (pause, ends, question) = match c {
            '、' | '，' | '､' | ',' | ';' | ':' => (0.2, false, false),
            '。' | '．' | '｡' | '.' | '!' | '！' | '\n' => (0.4, true, false),
            '?' | '？' => (0.4, true, true),
            _ => continue,
        };
        if words.is_empty() {
            continue;
        }
        let mut ms: Vec<Said> = Vec::new();
        // the mora each word's pitch falls after, and the pitch its high morae start at
        let mut falls: Vec<bool> = Vec::new();
        let mut tops: Vec<f64> = Vec::new();
        for w in &words {
            let (said, accented) = say_word(w);
            for (i, m) in said.iter().enumerate() {
                falls.push(accented && m.high && !said.get(i + 1).is_some_and(|n| n.high));
                tops.push(top);
                top = (top - MORA_FALL).max(LOWEST_HIGH);
            }
            top = (top - if accented { DOWNSTEP } else { FLAT_STEP }).max(LOWEST_HIGH);
            ms.extend(said);
        }
        devoice(&mut ms, &falls, question);
        let n = ms.len();
        let mut fallen = false;
        let mut segments = Vec::new();
        for (i, mut m) in ms.into_iter().enumerate() {
            let last = i + 1 == n;
            let st = tops[i] + if m.high { 0.0 } else if fallen { ACCENT_FALL } else { INITIAL_LOW } + if last && ends && !question { FINAL_LOW } else { 0.0 };
            fallen = !m.word_end && (fallen || falls[i]);
            segments.append(&mut m.onset);
            m.rhyme.tone = Some(st);
            m.rhyme.word_end = m.word_end.then_some(true);
            if last && question {
                // the question's rise is in its last mora, on the same vowel
                let half = m.rhyme.dur.map(|d| 0.5 * d.max(MORA));
                segments.push(Segment { dur: half, word_end: None, ..m.rhyme.clone() });
                m.rhyme = Segment { dur: half, tone: Some(st + QUESTION_RISE), ..m.rhyme };
            }
            segments.push(m.rhyme);
        }
        if !segments.is_empty() {
            let intonation = if question { Intonation::Question } else if ends { Intonation::Statement } else { Intonation::Flat };
            let said = words.iter().map(|w| w.chars().filter(|c| !is_accent(*c)).collect()).collect();
            phrases.push(Phrase { segments, intonation, pause, words: said });
        }
        words.clear();
        top = if ends { HIGH } else { (top + 1.0).min(HIGH) };
    }
    phrases
}
