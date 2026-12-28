//! Japanese: kana, one mora per note. The sounds each kana gets, ん as a note of its own (the vowel
//! before goes on into it, nasalised, and closes onto the nasal of what follows), っ as a note that ends in the
//! long consonant, long vowels as melisma, kanji left to the other front ends, and a kana phrase
//! sung through the planner and the voice.
use chimera::anatomy::human::{BODY_FEMALE, BODY_MALE, HumanBody};
use chimera::phonetics::english::{EnglishG2P, arpabet_to_segments};
use chimera::phonetics::japanese::{Japanese, to_phrases};
use chimera::phonetics::korean::Korean;
use chimera::phonetics::mandarin::{Mandarin, MandarinLexicon, Pinyin};
use chimera::phonetics::russian::Russian;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::phonetics::songs::DEMO_SONGS;
use chimera::phonetics::syllables::{English, FrontEnd, lyrics_to_syllables, lyrics_to_syllables_with, read_lyrics};
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

fn word(w: &str, _reduce: bool) -> Vec<Segment> {
    match w {
        "star" => arpabet_to_segments("S T AA1 R"),
        "hello" => arpabet_to_segments("HH AH0 L OW1"),
        _ => Vec::new(),
    }
}

fn syls(text: &str) -> Vec<Syllable> {
    lyrics_to_syllables(text, &word)
}

/// Each syllable as its sounds, aspiration marked ʰ, a melisma note as ~ and its vowel, joined by dots
fn sung(text: &str) -> String {
    let marked = |segs: &[Segment]| segs.iter().map(|s| format!("{}{}", s.ipa, if s.aspirated == Some(true) { "ʰ" } else { "" })).collect::<String>();
    let notes: Vec<String> = syls(text)
        .iter()
        .map(|s| if s.melisma == Some(true) { format!("~{}", s.nucleus.ipa) } else { format!("{}{}{}", marked(&s.onset), s.nucleus.ipa, marked(&s.coda)) })
        .collect();
    notes.join(".")
}

/// The text shown on each note
fn shown(text: &str) -> Vec<String> {
    syls(text).into_iter().map(|s| s.text).collect()
}

#[test]
fn the_basic_table_and_the_irregular_kana() {
    assert_eq!(sung("さくら"), "sa̠.kʰɯ̠.ɾa̠");
    assert_eq!(sung("かえる"), "kʰa̠.e̞.ɾɯ̠");
    assert_eq!(sung("あいうえお"), "a̠.i\u{31d}.ɯ̠.e̞.o\u{31d}");
    assert_eq!(sung("なにぬねの"), "na̠.ɲi\u{31d}.nɯ̠.ne̞.no\u{31d}");
    assert_eq!(sung("まみむめも らりるれろ"), "ma̠.mi\u{31d}.mɯ̠.me̞.mo\u{31d}.ɾa̠.ɾi\u{31d}.ɾɯ̠.ɾe̞.ɾo\u{31d}");
    // わ is w: sung as the tongue-only [ɰ] a listener heard ら
    assert_eq!(sung("やゆよ わを"), "ja̠.jɯ̠.jo\u{31d}.wa̠.o\u{31d}");
    // し ち つ ふ ひ and the rows around them
    assert_eq!(sung("さしすせそ"), "sa̠.ɕi\u{31d}.sɯ̠.se̞.so\u{31d}");
    assert_eq!(sung("たちつてと"), "tʰa̠.tɕi\u{31d}.tsɯ̠.tʰe̞.tʰo\u{31d}");
    assert_eq!(sung("はひふへほ"), "ha̠.çi\u{31d}.ɸɯ̠.he̞.ho\u{31d}");
    // voiced, and the じ/ぢ and ず/づ pairs; ざ行 is an affricate at the start of a word
    assert_eq!(sung("ざじずぜぞ"), "dza̠.dʑi\u{31d}.zɯ̠.ze̞.zo\u{31d}");
    assert_eq!(sung("ぞう かぜ"), "dzo\u{31d}.~o\u{31d}.kʰa̠.ze̞");
    assert_eq!(sung("だぢづでど"), "da̠.dʑi\u{31d}.zɯ̠.de̞.do\u{31d}");
    assert_eq!(sung("がぎぐげご ばびぶべぼ"), "ga̠.gi\u{31d}.gɯ̠.ge̞.go\u{31d}.ba̠.bi\u{31d}.bɯ̠.be̞.bo\u{31d}");
    // the p row
    assert_eq!(sung("ぱぴぷぺぽ"), "pʰa̠.pʰi\u{31d}.pʰɯ̠.pʰe̞.pʰo\u{31d}");
    // the text is the kana as typed
    assert_eq!(shown("さくら"), ["さ", "く", "ら"]);
}

#[test]
fn voiceless_stops_say_their_aspiration_everywhere() {
    let s = syls("かきゃたぱ");
    // each is aspirated (k 50 ms, t and p 35), even before a glide
    let vot: Vec<Option<f64>> = s.iter().map(|x| x.onset[0].vot).collect();
    assert_eq!(vot, [Some(0.05), Some(0.05), Some(0.035), Some(0.035)]);
    assert!(s.iter().all(|x| x.onset[0].aspirated == Some(true)));
    // affricates, voiced and fricative consonants say nothing
    for kana in ["ち", "つ", "が", "さ"] {
        assert_eq!((syls(kana)[0].onset[0].aspirated, syls(kana)[0].onset[0].vot), (None, None), "{kana}");
    }
}

#[test]
fn a_yoon_palatalises_its_consonant() {
    // きゃ is [kʲja]: the tongue body is at the j while the k is made
    let s = syls("きゃ りょ びゅ ひゃ");
    assert!(s.iter().all(|x| x.onset.len() == 2 && x.onset[0].palatalized == Some(true) && x.onset[1].ipa == "j"));
    // ひゃ is h at the palate and its glide: as [ça] with no glide a listener heard no ひ
    assert_eq!(s[3].onset[0].ipa, "h");
    // but not ぎゃ's g: the tongue body is what closes a velar, and palatalised it let the voice
    // through, so a listener heard no ぎ. Its glide is short, so the release is next to the vowel
    let g = &syls("ぎゅ")[0].onset;
    assert_eq!((g[0].ipa.as_str(), g[0].palatalized, g[1].ipa.as_str(), g[1].dur), ("g", None, "j", Some(0.03)));
    // the consonants that are palatal themselves, and plain kana, say nothing
    for kana in ["しゃ", "ちゃ", "にゃ", "か", "や"] {
        assert!(syls(kana)[0].onset.iter().all(|c| c.palatalized.is_none()), "{kana}");
    }
}

#[test]
fn yoon_and_the_loanword_kana() {
    assert_eq!(sung("きょう"), "kʰjo\u{31d}.~o\u{31d}");
    assert_eq!(shown("きょう"), ["きょ", "う"]);
    assert_eq!(sung("しゃしん"), "ɕa̠.ɕi\u{31d}ŋ.ŋ");
    assert_eq!(sung("りょこう"), "ɾjo\u{31d}.kʰo\u{31d}.~o\u{31d}");
    assert_eq!(sung("ちゃ じゃ にゃ ひゃ みゃ ぎゅ びょ ぴゅ"), "tɕa̠.dʑa̠.ɲa̠.hja̠.mja̠.gjɯ̠.bjo\u{31d}.pʰjɯ̠");
    // small kana for loanwords
    assert_eq!(sung("ふぁ ふぃ ふぇ ふぉ"), "ɸa̠.ɸi\u{31d}.ɸe̞.ɸo\u{31d}");
    assert_eq!(sung("てぃ でぃ とぅ どぅ"), "tʰi\u{31d}.di\u{31d}.tʰɯ̠.dɯ̠");
    assert_eq!(sung("うぃ うぇ うぉ"), "wi\u{31d}.we̞.wo\u{31d}");
    assert_eq!(sung("ちぇ しぇ じぇ"), "tɕe̞.ɕe̞.dʑe̞");
    assert_eq!(sung("ゔぁ ゔぃ ゔ ゔぇ ゔぉ"), "va̠.vi\u{31d}.vɯ̠.ve̞.vo\u{31d}");
    assert_eq!(sung("つぁ くぁ いぇ でゅ ふゅ"), "tsa̠.kʰwa̠.je̞.djɯ̠.ɸjɯ̠");
    // one note for the kana and its small kana
    assert_eq!(shown("ファイト"), ["ファ", "イ", "ト"]);
    assert_eq!(sung("ファイト"), "ɸa̠.i\u{31d}.tʰo\u{31d}");
}

#[test]
fn n_is_a_note_of_its_own_a_hum_on_the_nasal_of_what_follows() {
    // a mora is a note: a hum, the nasal as the note's nucleus, and the note before closes into it
    // (a short coda of the same nasal)
    assert_eq!(sung("しんぶん"), "ɕi\u{31d}m.m.bɯ̠ŋ.ŋ"); // before b, and at the end of a word
    assert_eq!(sung("さんぽ"), "sa̠m.m.pʰo\u{31d}");
    assert_eq!(sung("もんもん"), "mo\u{31d}m.m.mo\u{31d}ŋ.ŋ");
    assert_eq!(sung("ぎんこう"), "gi\u{31d}ŋ.ŋ.kʰo\u{31d}.~o\u{31d}");
    assert_eq!(sung("まんが"), "ma̠ŋ.ŋ.ga̠");
    assert_eq!(sung("ほん"), "ho\u{31d}ŋ.ŋ");
    assert_eq!(sung("こんや"), "kʰo\u{31d}ŋ.ŋ.ja̠"); // before a glide
    assert_eq!(sung("れんあい"), "ɾe̞ŋ.ŋ.a̠.i\u{31d}"); // before a vowel
    assert_eq!(sung("せんせい"), "se̞ŋ.ŋ.se̞.i\u{31d}"); // before a fricative
    assert_eq!(sung("かんたん"), "kʰa̠n.n.tʰa̠ŋ.ŋ");
    assert_eq!(sung("ごりらんど"), "go\u{31d}.ɾi\u{31d}.ɾa̠n.n.do\u{31d}");
    assert_eq!(sung("さんま"), "sa̠m.m.ma̠");
    // before the palatals it is n
    assert_eq!(sung("こんにちわ"), "kʰo\u{31d}n.n.ɲi\u{31d}.tɕi\u{31d}.wa̠");
    assert_eq!(sung("はんちょう"), "ha̠n.n.tɕo\u{31d}.~o\u{31d}");
    // the ざ行 after ん is an affricate; between vowels it is not
    assert_eq!(sung("あんざい"), "a̠n.n.dza̠.i\u{31d}");
    assert_eq!(sung("かんずめ"), "kʰa̠n.n.dzɯ̠.me̞");
    assert_eq!(sung("あざ"), "a̠.za̠");
    // ん's note shows the kana, has no onset or coda, and hums the nasal for the whole note; the
    // note before closes into it in one movement (a closing rhyme), its vowel nasalised over the
    // last 60 %. A listener chose this over the vowel going on into ん's note, on long notes
    // (かん on two beats was heard as "ka...n") and short ones
    let s = syls("かん");
    assert_eq!(s.len(), 2);
    assert_eq!((s[1].text.as_str(), s[1].melisma, s[1].nucleus.ipa.as_str(), s[1].onset.len(), s[1].coda.len()), ("ん", None, "ŋ", 0, 0));
    assert_eq!((s[0].coda[0].ipa.as_str(), s[0].coda[0].dur, s[0].closing, s[0].nasal_lead), ("ŋ", Some(0.08), Some(0.2), Some(0.6)));
    // after a long vowel the chain closes into it (the planner reads a chain's coda from its first
    // note), and a second ん goes on with the hum
    assert_eq!(sung("ほーん"), "ho\u{31d}ŋ.~o\u{31d}.ŋ");
    assert_eq!(sung("あんん"), "a̠ŋ.ŋ.~ŋ");
    // with no vowel before it (the start of a word) it starts on its own, and a long mark after it
    // holds the hum
    assert_eq!(sung("んば"), "m.ba̠");
    assert_eq!(sung("んー"), "ŋ.~ŋ");
}

#[test]
fn small_tsu_is_a_note_that_ends_in_the_long_consonant() {
    // がっこう: っ is a mora, so a note. The vowel before goes on into it, and the k after it is
    // held 0.25 s longer than a single one (0.064 s sung), out of that note
    assert_eq!(shown("がっこう"), ["が", "っ", "こ", "う"]);
    assert_eq!(sung("がっこう"), "ga̠.~a̠.kʰo\u{31d}.~o\u{31d}");
    assert!(syls("がこう")[1].onset[0].dur.is_none());
    let held = |text: &str| syls(text)[2].onset[0].dur.unwrap();
    assert!((held("がっこう") - 0.314).abs() < 1e-9);
    assert!(held("いっぱい") > 0.3 && held("いっぱい") < 0.35);
    assert!((held("ざっし") - 0.346).abs() < 1e-9);
    assert!((held("まっちゃ") - 0.362).abs() < 1e-9);
    assert_eq!(shown("きって"), ["き", "っ", "て"]);
    assert_eq!(sung("きって"), "kʰi\u{31d}.~i\u{31d}.tʰe̞");
    // with no consonant to hold (the end of a word, a vowel, a glide): a glottal stop cuts the note
    // before, and っ's own note is the stop held, silent
    assert_eq!(sung("あっ"), "a̠ʔ.ʔ");
    assert_eq!(shown("あっ"), ["あ", "っ"]);
    assert_eq!(sung("あっあ"), "a̠ʔ.ʔ.a̠");
    assert_eq!(sung("あっや"), "a̠ʔ.ʔ.ja̠");
    // at the start of a word there is no note to go on from, and it is dropped
    assert_eq!(sung("っか"), "kʰa̠");
}

#[test]
fn a_live_key_holds_the_consonant_before_its_release() {
    use chimera::control::singer::syllables_from;

    for text in ["あっか", "アッカ", "ｱｯｶ", "きって", "あっさ", "あっちゃ", "あっぎゃ"] {
        let syllables = syls(text);
        let live = syllables_from(&syllables);
        let onset = &syllables[2].onset;
        assert_eq!(syllables[1].melisma, Some(true));
        assert!(onset[0].dur.unwrap() > 0.25);
        assert!(!live[1].melisma);
        assert_eq!(live[1].nucleus.as_str(), onset[0].ipa);
        let mut parts = live[2].onset.iter();
        assert_eq!(parts.next().unwrap().dur, None);
        assert!(parts.map(|c| c.dur).eq(onset.iter().skip(1).map(|s| s.dur)));
    }
    assert!(syllables_from(&syls("あーか"))[1].melisma);
    assert_eq!(syllables_from(&syls("あっあ"))[1].nucleus.as_str(), "ʔ");
    let mut manual = syls("か");
    manual[0].onset[0].dur = Some(0.314);
    assert_eq!(syllables_from(&manual)[0].onset.iter().next().unwrap().dur, Some(0.314));
}

#[test]
fn long_vowels_continue_the_vowel_as_melisma() {
    assert_eq!(sung("コーヒー"), "kʰo\u{31d}.~o\u{31d}.çi\u{31d}.~i\u{31d}");
    assert_eq!(shown("コーヒー"), ["コ", "ー", "ヒ", "ー"]);
    assert_eq!(sung("おかあさん"), "o\u{31d}.kʰa̠.~a̠.sa̠ŋ.ŋ");
    assert_eq!(shown("おかあさん"), ["お", "か", "あ", "さ", "ん"]);
    assert_eq!(sung("とうきょう"), "tʰo\u{31d}.~o\u{31d}.kʰjo\u{31d}.~o\u{31d}"); // おう is oo
    assert_eq!(sung("せんせい"), "se̞ŋ.ŋ.se̞.i\u{31d}"); // えい is e and i: singers sing the い
    assert_eq!(sung("ええ"), "e̞.~e̞");
    assert_eq!(sung("おおきい"), "o\u{31d}.~o\u{31d}.kʰi\u{31d}.~i\u{31d}");
    assert_eq!(sung("ゆうき"), "jɯ̠.~ɯ̠.kʰi\u{31d}");
    // 〜 holds the vowel like ー
    assert_eq!(sung("さ〜くら"), "sa̠.~a̠.kʰɯ̠.ɾa̠");
    // a different vowel is a note of its own
    assert_eq!(sung("かい"), "kʰa̠.i\u{31d}");
    assert_eq!(sung("とおい"), "tʰo\u{31d}.~o\u{31d}.i\u{31d}");
    // every melisma note is a continuation of the vowel before it
    for s in syls("コーヒー おかあさん").iter().filter(|s| s.melisma == Some(true)) {
        assert!(s.onset.is_empty() && s.coda.is_empty());
    }
}

#[test]
fn a_hyphen_starts_a_note_of_its_own_where_a_long_vowel_would_be_read() {
    // 思う is おもう, but its う is a syllable of its own
    assert_eq!(sung("おもう"), "o\u{31d}.mo\u{31d}.~o\u{31d}");
    assert_eq!(sung("おも-う"), "o\u{31d}.mo\u{31d}.ɯ̠");
    assert_eq!(shown("おも-う"), ["お", "も", "う"]);
    assert_eq!(sung("お-おきい"), "o\u{31d}.o\u{31d}.kʰi\u{31d}.~i\u{31d}");
    // and a hyphen at the end of a word, or between words, changes nothing
    assert_eq!(sung("さくら-"), "sa̠.kʰɯ̠.ɾa̠");
    assert_eq!(syls("さくら-さくら").len(), 6);
}

#[test]
fn katakana_and_half_width_katakana_read_like_hiragana() {
    assert_eq!(sung("コーヒー"), sung("こーひー"));
    assert_eq!(sung("ヴァイオリン"), "va̠.i\u{31d}.o\u{31d}.ɾi\u{31d}ŋ.ŋ");
    assert_eq!(sung("ガッコウ"), sung("がっこう"));
    // half-width: voicing marks join the kana before them and stay in its text
    assert_eq!(sung("ｶﾞｯｺｳ"), "ga̠.~a̠.kʰo\u{31d}.~o\u{31d}");
    assert_eq!(shown("ｶﾞｯｺｳ"), ["ｶﾞ", "ｯ", "ｺ", "ｳ"]);
    assert_eq!(sung("ﾊﾟﾝ ｺｰﾋｰ"), "pʰa̠ŋ.ŋ.kʰo\u{31d}.~o\u{31d}.çi\u{31d}.~i\u{31d}");
    // a combining mark does too (text typed as か + U+3099)
    assert_eq!(sung("か\u{3099}"), "ga̠");
    // iteration marks repeat the kana before them
    assert_eq!(sung("ここゝ"), "kʰo\u{31d}.kʰo\u{31d}.kʰo\u{31d}");
    assert_eq!(sung("はゞ"), "ha̠.ba̠");
}

#[test]
fn particles_read_as_written() {
    assert_eq!(sung("わたしは"), "wa̠.tʰa̠.ɕi\u{31d}.ha̠");
    assert_eq!(sung("へや"), "he̞.ja̠");
    assert_eq!(sung("わたしわ"), "wa̠.tʰa̠.ɕi\u{31d}.wa̠");
    // but the two greetings that end in the particle は are read wa, and show the kana typed
    assert_eq!(sung("こんにちは"), "kʰo\u{31d}n.n.ɲi\u{31d}.tɕi\u{31d}.wa̠");
    assert_eq!(sung("こんばんは"), "kʰo\u{31d}m.m.ba̠ŋ.ŋ.wa̠");
    assert_eq!(shown("こんにちは").last().unwrap(), "は");
}

#[test]
fn kana_mix_with_english_and_hangul_keeping_word_and_phrase_ends() {
    let s = syls("star さくら、빵야 hello");
    let got: Vec<(&str, bool, bool)> = s.iter().map(|s| (s.text.as_str(), s.word_end, s.phrase_end)).collect();
    assert_eq!(
        got,
        [("star", true, false), ("さ", false, false), ("く", false, false), ("ら", true, true), ("빵", false, false), ("야", true, false), ("hel", false, false), ("lo", true, false)]
    );
    // kana and English next to each other, with no space, are two words
    let t: Vec<(String, bool)> = syls("starさく").into_iter().map(|s| (s.text, s.word_end)).collect();
    assert_eq!(t, [("star".to_string(), true), ("さ".to_string(), false), ("く".to_string(), true)]);
    // ・ separates words
    let n: Vec<bool> = syls("コーヒー・ブレイク").iter().map(|s| s.word_end).collect();
    assert_eq!(n.iter().filter(|w| **w).count(), 2);
}

const LEX: &str = "你\tni3\n好\thao3\n我\two3\n爱\tai4\n";

#[test]
fn kanji_are_not_claimed_and_stay_with_the_other_front_ends() {
    // the Japanese front end starts on no Han character, and reads none
    assert!(!Japanese.starts('日') && !Japanese.starts('本') && !Japanese.continues('私'));
    assert_eq!(read_lyrics("日本", &[&Japanese]).len(), 0);
    // kanji inside a kana line are skipped (no Mandarin loaded) and the kana around them are sung
    assert_eq!(sung("さ私く"), "sa̠.kʰɯ̠");
    // with Mandarin loaded, Han characters are Mandarin's and the kana beside them Japanese's
    let mut lex = MandarinLexicon::new();
    lex.load(LEX);
    let g = EnglishG2P::new();
    let texts: Vec<String> = lyrics_to_syllables_with("你好さくら", &g, &lex).into_iter().map(|s| s.text).collect();
    assert_eq!(texts, ["你", "好", "さ", "く", "ら"]);
}

#[test]
fn other_languages_read_exactly_as_before() {
    let mut lex = MandarinLexicon::new();
    lex.load(LEX);
    let g = EnglishG2P::new();
    // "в ｰ лесу́": review of #148, a stray half-width ｰ started a Japanese word with no notes and the
    // router gave лесу́ the в's place
    for text in ["twinkle twinkle little star, how I wonder", "빵야 좋다 먹어, 국물", "молоко́ в лесу́ я́блоко", "nǐhǎo xièxie, café", "你好 我爱你, hello 빵야 nǐhǎo", "Zürich über ~ star - are", "в ｰ лесу́", "hello ｰ star"] {
        let before = read_lyrics(text, &[&Pinyin, &English(&g), &Korean, &Russian, &Mandarin(&lex)]);
        assert_eq!(lyrics_to_syllables_with(text, &g, &lex), before, "{text}");
    }
}

#[test]
fn full_width_punctuation_ends_phrases() {
    let phrases = |t: &str| syls(t).iter().filter(|s| s.phrase_end).count();
    assert_eq!(phrases("さくら、さくら。"), 2);
    assert_eq!(phrases("やよいの！そらは？ みわたす；"), 3);
    // the break lands on the last note of the word before it
    let s = syls("かん、あっ。");
    assert!(s[1].phrase_end && s[3].phrase_end && s[2].coda[0].ipa == "ʔ");
    assert_eq!(s[3].text, "っ");
}

#[test]
fn syllables_round_trip_through_json_with_the_format_the_back_end_reads() {
    let s = syls("きょう がっ かん");
    let json = serde_json::to_string(&s).unwrap();
    let back: Vec<Syllable> = serde_json::from_str(&json).unwrap();
    assert_eq!(s, back);
}

/// RMS of `x` between two times (s)
fn rms(x: &[f32], fs: f64, a: f64, b: f64) -> f64 {
    let (i, j) = ((a * fs) as usize, ((b * fs) as usize).min(x.len()));
    (x[i..j].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (j - i).max(1) as f64).sqrt()
}

fn sing_it(text: &str, name: &str, body: HumanBody, f0: f64) -> (Vec<f32>, Plan, Vec<f64>) {
    const FS: f64 = 48000.0;
    let notes: Vec<SungNote> = syls(text).into_iter().enumerate().map(|(i, syl)| SungNote { midi: [60.0, 62.0, 64.0, 62.0][i % 4], beats: 1.0, syl }).collect();
    let o = SongOptions { body: name.into(), bpm: 100.0, t0: 0.4, vibrato: 0.0, ..Default::default() };
    let plan = plan_song(&notes, &o);
    let mut voice = HumanVoice::new(FS, body, 2);
    voice.set_source(&SourcePatch::f0(f0));
    voice.schedule(&plan.gestures);
    let mut out = vec![0f32; (FS * (plan.end + 0.3)) as usize];
    for block in out.chunks_mut(128) {
        voice.render(block);
    }
    let beats: Vec<f64> = (0..notes.len()).map(|i| 0.4 + i as f64 * 0.6).collect();
    (out, plan, beats)
}

#[test]
fn a_kana_phrase_sings_through_the_planner_and_the_voice() {
    // every kind of mora: plain, yōon, a hum, っ before a stop, glottal stop, long vowel, loanword
    let text = "さくら さくら やよいの そらは んー がっこう きょう しゃしん ふぁいと こんにちは あっ コーヒー";
    for (name, body, f0) in [("male", BODY_MALE, 110.0), ("female", BODY_FEMALE, 200.0)] {
        let (out, plan, beats) = sing_it(text, name, body, f0);
        assert!(out.iter().all(|x| x.is_finite()), "{name}: the voice went NaN");
        assert!(plan.gestures.iter().all(|g| g.t0.is_finite() && g.t1.is_finite() && g.t0 <= g.t1 + 1e-9), "{name}: a gesture is not a span");
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
        assert!(peak > 0.05, "{name}: silence (peak {peak})");
        // every note sounds: its vowel (or hum), a tenth of a second after the beat, is audible.
        // Not a っ: its note ends in the next consonant's closure, or is a glottal stop held
        let mut quietest = f64::MAX;
        let texts = shown(text);
        for (k, &t) in beats.iter().enumerate() {
            let r = rms(&out, 48000.0, t + 0.1, t + 0.3);
            if texts[k] == "っ" {
                continue;
            }
            quietest = quietest.min(r / peak);
            assert!(r > 0.01 * peak, "{name}: note {k} is silent (RMS {r:.5}, peak {peak:.3})");
        }
        println!("{name}: peak {peak:.3}, quietest note RMS {:.3} of peak", quietest);
    }
}

#[test]
fn a_geminate_is_a_silent_closure_before_the_release_and_a_hum_is_voiced_for_its_whole_note() {
    // いっぱい at 60 bpm: a one-second note each. The closure before ぱ is silent for about 300 ms
    // (a single stop's is 60), and the ん of かんぱい is voiced all note long: the vowel, then the nasal
    const FS: f64 = 48000.0;
    let sing_one = |text: &str| {
        let notes: Vec<SungNote> = syls(text).into_iter().map(|syl| SungNote { midi: 64.0, beats: 1.0, syl }).collect();
        let plan = plan_song(&notes, &SongOptions { body: "female".into(), bpm: 60.0, t0: 0.4, vibrato: 0.0, ..Default::default() });
        let mut voice = HumanVoice::new(FS, BODY_FEMALE, 2);
        voice.set_source(&SourcePatch::f0(330.0));
        voice.schedule(&plan.gestures);
        let mut out = vec![0f32; (FS * (plan.end + 0.3)) as usize];
        for block in out.chunks_mut(128) {
            voice.render(block);
        }
        out
    };
    let out = sing_one("いっぱい");
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    // ぱ is the third note, its beat at 2.4 s; count the 10 ms windows before it that are silent
    let silent = (0..50).filter(|k| rms(&out, FS, 2.4 - 0.01 * (*k as f64 + 1.0), 2.4 - 0.01 * *k as f64) < 0.02 * peak).count();
    assert!((24..=36).contains(&silent), "{silent} silent windows of 10 ms before the release");
    // and っ's own note starts with the vowel before, still sounding
    assert!(rms(&out, FS, 1.45, 1.75) > 0.1 * peak, "the vowel does not go on into っ's note");
    // あっ: the vowel is cut and っ's note is silent
    let out = sing_one("あっ");
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    assert!(rms(&out, FS, 1.6, 2.2) < 0.01 * peak, "あっ: the っ is not silent");
    let out = sing_one("かんぱい");
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    // ん is the second note, 1.4 s to 2.4 s: between 0.2 s and 0.8 s into it every 100 ms window
    // hums, quieter than か's vowel but steady
    let vowel = rms(&out, FS, 0.8, 1.1);
    for k in 2..8 {
        let a = 1.4 + 0.1 * k as f64;
        let r = rms(&out, FS, a, a + 0.1);
        assert!(r > 0.15 * vowel && r < 0.9 * vowel, "the hum at {a:.1} s: RMS {r:.4}, か's vowel {vowel:.4}, peak {peak:.3}");
    }
}

#[test]
fn the_demo_song_has_a_note_per_mora_and_sings_on_both_bodies() {
    let song = DEMO_SONGS.iter().find(|s| s.name == "さくら さくら").expect("a Japanese demo song");
    let syl = syls(song.lyrics);
    assert_eq!(syl.len(), song.notes.len(), "one sung syllable per note");
    // each line of the song is a phrase of its own
    assert_eq!(syl.iter().filter(|s| s.phrase_end).count(), 7);
    // the held vowels are melisma notes, and the last two notes are か and ん (a hum)
    assert_eq!(syl.iter().filter(|s| s.melisma == Some(true)).count(), 5);
    assert_eq!((syl[syl.len() - 2].text.as_str(), syl[syl.len() - 1].text.as_str()), ("か", "ん"));
    const FS: f64 = 48000.0;
    std::thread::scope(|scope| {
        let jobs: Vec<_> = [("male", BODY_MALE, song.octave.male, 110.0), ("female", BODY_FEMALE, song.octave.female, 220.0)]
            .map(|(name, body, shift, f0)| {
                let syl = syl.clone();
                scope.spawn(move || {
                    let notes: Vec<SungNote> = song.notes.iter().zip(syl).map(|(n, syl)| SungNote { midi: n[0] + shift * 12.0, beats: n[1], syl }).collect();
                    let plan = plan_song(&notes, &SongOptions { body: name.into(), bpm: song.bpm, t0: 0.35, vibrato: 0.0, ..Default::default() });
                    let mut voice = HumanVoice::new(FS, body, 2);
                    voice.set_source(&SourcePatch::f0(f0));
                    voice.schedule(&plan.gestures);
                    let mut out = vec![0f32; (FS * (plan.end + 0.3)) as usize];
                    for block in out.chunks_mut(128) {
                        voice.render(block);
                    }
                    assert!(out.iter().all(|x| x.is_finite()), "{name}: the voice went NaN");
                    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
                    assert!(peak > 0.05, "{name}: silence");
                    // every note sounds: the stretch a tenth of a second after its beat is audible
                    let (mut t, beat) = (0.35, 60.0 / song.bpm);
                    for (k, n) in song.notes.iter().enumerate() {
                        let r = rms(&out, FS, t + 0.1, t + 0.25);
                        assert!(r > 0.01 * peak, "{name}: note {k} is silent (RMS {r:.5}, peak {peak:.3})");
                        t += n[1] * beat;
                    }
                })
            })
            .into_iter()
            .collect();
        for j in jobs {
            j.join().unwrap();
        }
    });
}

#[test]
fn a_half_width_long_mark_continues_a_word_and_never_starts_one() {
    // review of #148: `в ｰ лесу́` sang ле су́, the в gone
    assert!(!Japanese.starts('\u{FF70}') && Japanese.continues('\u{FF70}'));
    // (the Russian front end sings a vowelless preposition with the word after it, as on main)
    assert_eq!(shown("в ｰ лесу́"), shown("в лесу́"));
    assert_eq!(shown("в ｰ лесу́"), ["в ле", "су́"]);
    // inside a word it still holds the vowel, as ー does
    assert_eq!(sung("ｺｰﾋｰ"), sung("コーヒー"));
}

#[test]
fn a_voiced_wa_row_kana_reads_alike_however_it_is_typed() {
    // review of #148: ヷ sang [v], ﾜﾞ and ワ + U+3099 sang [w]
    for (pre, half, combining, ipa) in [("ヷ", "ﾜﾞ", "ワ\u{3099}", "va̠"), ("ヺ", "ｦﾞ", "ヲ\u{3099}", "vo\u{31d}"), ("ヸ", "ヸ", "ヰ\u{3099}", "vi\u{31d}"), ("ヹ", "ヹ", "ヱ\u{3099}", "ve̞")] {
        assert_eq!(sung(pre), ipa, "{pre}");
        assert_eq!(sung(half), ipa, "{half}");
        assert_eq!(sung(combining), ipa, "{combining}");
    }
    // the hiragana and the spacing mark ゛ too, and the text keeps what was typed
    assert_eq!(sung("わ゛"), "va̠");
    // and an iteration mark that voices: わゞ is わ then ヷ, as わゝ + U+3099 is (follow-up to #148:
    // it sang wa.wa); ヲヾ likewise, and a plain ゝ only repeats
    assert_eq!(sung("わゞ"), "wa̠.va̠");
    assert_eq!(sung("わゞ"), sung("わゝ\u{3099}"));
    assert_eq!(sung("ヲヾ"), "o\u{31d}.vo\u{31d}");
    assert_eq!(sung("わゝ"), "wa̠.wa̠");
    assert_eq!(shown("わゞ"), ["わ", "ゞ"]);
    assert_eq!(shown("ﾜﾞｲﾝ"), ["ﾜﾞ", "ｲ", "ﾝ"]);
}

#[test]
fn half_width_punctuation_ends_phrases_as_the_full_width_does() {
    // review of #148: ｻｸﾗ､ｻｸﾗ｡ gave no phrase end
    let ends = |t: &str| syls(t).iter().map(|s| s.phrase_end).collect::<Vec<_>>();
    assert_eq!(ends("ｻｸﾗ､ｻｸﾗ｡"), ends("サクラ、サクラ。"));
    assert_eq!(ends("ｻｸﾗ､ｻｸﾗ｡").iter().filter(|e| **e).count(), 2);
    assert_eq!(sung("ｻｸﾗ､ｻｸﾗ｡"), sung("サクラ、サクラ。"));
}

#[test]
fn a_half_voicing_mark_on_the_ka_row_is_the_nasal_ga() {
    // 鼻濁音, as pronunciation dictionaries write it; it used to read as か with the mark dropped
    assert_eq!(sung("か゚き゚く゚け゚こ゚"), "ŋa̠.ŋi\u{31d}.ŋɯ̠.ŋe̞.ŋo\u{31d}");
    assert_eq!(sung("かか゜み カカ゜ミ"), "kʰa̠.ŋa̠.mi\u{31d}.kʰa̠.ŋa̠.mi\u{31d}");
    assert_eq!(sung("ｶｶﾟﾐ"), "kʰa̠.ŋa̠.mi\u{31d}");
    assert_eq!(sung("おんか゜く"), "o\u{31d}ŋ.ŋ.ŋa̠.kʰɯ̠");
    assert_eq!(sung("にんき゜ょ"), "ɲi\u{31d}ŋ.ŋ.ŋjo\u{31d}");
    // the plain が row and the は row's marks are as they were
    assert_eq!(sung("がぱ"), "ga̠.pʰa̠");
}

#[test]
fn a_is_japanese_not_french() {
    // あ was sung on the front [a], F2 1450 Hz in a man, where Japanese men have 1251 (Nakagawa et al. 1980)
    use chimera::airway::frequency::{find_peaks, transfer_function};
    use chimera::anatomy::human::{ArticKey, BodyMix, NEUTRAL, rest_tip};
    use chimera::phonetics::planner::vowel_artic;
    use chimera::voice::human_airway::HumanAirway;
    let a = syls("あ")[0].nucleus.ipa.clone();
    for (body, f2) in [(BodyMix::MALE, 1251.0), (BodyMix::FEMALE, 1586.0)] {
        let mut p = vowel_artic(&a, body).unwrap();
        let x = p.apply_to(&NEUTRAL);
        let tip = rest_tip(x.jaw, x.tb_x, x.tb_y);
        p.set(ArticKey::TtX, tip.x);
        p.set(ArticKey::TtY, tip.y);
        let mut air = HumanAirway::new(96000.0, body.body());
        air.apply(&p.apply_to(&NEUTRAL), 0.0);
        let freqs: Vec<f64> = (0..400).map(|i| 100.0 + 10.0 * i as f64).collect();
        let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
        let got = find_peaks(&freqs, &tf.mag, 150.0)[1].freq;
        println!("あ: F2 {got:.0} Hz, measured {f2:.0}");
        assert!((got / f2 - 1.0).abs() < 0.05, "あ: F2 {got:.0} Hz, measured {f2:.0}");
    }
}

/// Speech as its sounds: a devoiced vowel in brackets, "|" after a word.
fn spoken(text: &str) -> String {
    let mut out = String::new();
    for s in to_phrases(text).iter().flat_map(|p| &p.segments) {
        if s.devoiced == Some(true) { out.push_str(&format!("({})", s.ipa)) } else { out.push_str(&s.ipa) }
        if s.word_end == Some(true) {
            out.push('|');
        }
    }
    out
}

/// The pitch of each mora with a sound of its own, high or low
fn heights(word: &str) -> String {
    to_phrases(word)[0].segments.iter().filter_map(|s| s.tone).map(|t| if t > 1.0 { 'H' } else { 'L' }).collect()
}

#[test]
fn spoken_kana_are_read_as_tokyo_says_them() {
    // え and お as said, not as sung; い after え and う after お lengthen them
    assert_eq!(spoken("せんせい"), "se̞ŋse̞e̞|");
    assert_eq!(spoken("とうきょう"), "to̞o̞kjo̞o̞|");
    // い and う devoice between voiceless consonants and at the end of a statement
    assert_eq!(spoken("くさ です。"), "k(ɯ̠)sa̠|de̞s(ɯ̠)|");
    assert_eq!(spoken("した"), "ɕ(i\u{31d})t̪a̠|");
    // but not at the end of a question, before a voiced sound, or in two morae running
    assert_eq!(spoken("です？"), "de̞sɯ̠ɯ̠|");
    assert_eq!(spoken("すず"), "sɯ̠zɯ̠|");
    assert_eq!(spoken("きくち"), "k(i\u{31d})kɯ̠tɕ(i\u{31d})|");
    // nor in a song
    assert!(syls("くさ").iter().all(|s| s.nucleus.devoiced.is_none()));
    assert_eq!(spoken("こんにちは"), "ko̞nɲi\u{31d}tɕi\u{31d}wa̠|");
    // kanji have no reading here; what is around them is said
    assert_eq!(spoken("私 です"), "de̞s(ɯ̠)|");
    assert!(to_phrases("私。 hello").is_empty());
}

#[test]
fn a_spoken_word_is_flat_unless_its_accent_is_marked() {
    assert_eq!(heights("は'しが"), "HLL"); // chopsticks
    assert_eq!(heights("はし'が"), "LHL"); // bridge
    assert_eq!(heights("はしが"), "LHH"); // edge
    assert_eq!(heights("がっこう"), "LHH"); // っ is a mora but has no pitch of its own
    assert_eq!(heights("とうきょう"), "HHHH"); // a long first syllable starts high
    assert_eq!(heights("きょ'うわ"), "HLL");
    // the mark isn't a sound or a word
    let p = &to_phrases("は'しです。")[0];
    assert_eq!(p.words, ["はしです"]);
}

#[test]
fn a_spoken_geminate_is_a_long_closure_after_a_longer_vowel() {
    // Corpus of Spontaneous Japanese: t 49 -> 117 ms, k 44 -> 125 (2.4 and 2.8 times), the vowel before 58 -> 74
    let dur = |w: &str, i: usize| to_phrases(w)[0].segments[i].dur.unwrap();
    for (single, double) in [("はと", "はっと"), ("かこ", "かっこ")] {
        let (c, v) = (dur(double, 2) / dur(single, 2), dur(double, 1) / dur(single, 1));
        println!("{double}: closure x{c:.2}, vowel before x{v:.2}");
        assert!((2.2..3.0).contains(&c) && (1.15..1.4).contains(&v), "{double}: closure x{c:.2}, vowel x{v:.2}");
    }
}

#[test]
fn spoken_kana_keep_their_vowels_and_whisper_the_devoiced_ones() {
    // は and た lost their vowels when a mora was a consonant's span and what was left: the breath of the
    // consonants on both sides took it
    use chimera::phonetics::planner::{PhraseInput, PlanOptions, plan_phrases};
    let phrases = to_phrases("はした です。");
    let input: Vec<PhraseInput> = phrases.iter().map(|p| PhraseInput { segments: p.segments.clone(), intonation: Some(p.intonation), pause: Some(p.pause) }).collect();
    let fs = 48000.0;
    for (body, name, f0) in [(BODY_MALE, "male", 112.0), (BODY_FEMALE, "female", 205.0)] {
        let plan = plan_phrases(&input, &PlanOptions { body: name.into(), t0: 0.05, f0: Some(f0), ..Default::default() });
        let mut voice = HumanVoice::new(fs, body, 2);
        voice.set_source(&SourcePatch::f0(f0));
        voice.schedule(&plan.gestures);
        let mut out = vec![0f32; ((plan.end + 0.2) * fs) as usize];
        for b in out.chunks_mut(128) {
            voice.render(b);
        }
        // the voice: what is under 500 Hz (two one-pole filters), the loudest 20 ms of each vowel
        let (mut a, mut b) = (0.0f64, 0.0f64);
        let k = 1.0 - (-2.0 * std::f64::consts::PI * 500.0 / fs).exp();
        let low: Vec<f64> = out.iter().map(|x| { a += k * (f64::from(*x) - a); b += k * (a - b); b }).collect();
        let n = (0.02 * fs) as usize;
        let levels: Vec<(String, f64)> = plan.segments.iter().filter(|s| s.kind == "vowel").map(|s| {
            let (i, j) = ((s.t0 * fs) as usize, ((s.t1 * fs) as usize).max((s.t0 * fs) as usize + n + 1));
            let e = low[i..j].windows(n).step_by(48).map(|w| w.iter().map(|x| x * x).sum::<f64>() / n as f64).fold(0.0, f64::max);
            (s.ipa.clone(), 10.0 * e.log10())
        }).collect();
        let top = levels.iter().map(|l| l.1).fold(f64::MIN, f64::max);
        println!("{name}: {}", levels.iter().map(|(v, l)| format!("{v} {:.0}", l - top)).collect::<Vec<_>>().join(", "));
        // は し た で す: し and す have no voice, the others do
        for (i, voiced) in [(0, true), (1, false), (2, true), (3, true), (4, false)] {
            let l = levels[i].1 - top;
            assert!(if voiced { l > -9.0 } else { l < -18.0 }, "{name}: vowel {i} ({}) is at {l:.1} dB", levels[i].0);
        }
    }
}
