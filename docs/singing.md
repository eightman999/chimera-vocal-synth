# Singing with CHIMERA

On **Sing**, choose a singer beside **Tune**. Changing singers recalls that
singer's settings and restarts a playing tune. A new browser starts on **Solo**.
Saved settings take precedence, including zero values from earlier versions.
Switch to another singer and back to reload the starting controls.

| Web | CLI preset | Starting sound |
| --- | --- | --- |
| Solo | `solo` | A projecting solo voice with room for the pitch to settle |
| Opera | `opera` | Lower larynx, stronger ring, wide vibrato on held notes |
| Classical | `classical` | Rounded vowels, less vibrato than Opera |
| Sacred | `sacred` | A sustained solo line with light accents and small changes of pitch |
| Choral | `choral` | One ensemble part, reduced ring and vibrato |
| Pop | `pop` | A lighter posture and stronger metrical accents |
| Anime | `anime` | Raised larynx, a short scoop and delayed vibrato |
| Kayō | `kayo` | A gentle turn with vibrato late in the vowel |
| Enka | `enka` | Shakuri on entry and a stronger kobushi where the phrase has room |
| Original | `speech` | The original source and neutral song controls |

The presets are suggestions for a performance. Body, key, tempo, basic vibrato
depth, breathiness and brightness are independent. For a choir, sing each part
separately. The web instrument plays one line at a time. The plugin keeps its
existing host controls.

**Style → Natural** blends in the pressure-responsive vocal folds. It also
controls the approach to each note, the swell within a sustained syllable
(with **Singer → Support**) and how much vibrato fits a short vowel (with
**Range → Vib shape**). Try the phrase below and listen to the join from
「り」 to 「あ」 and the final 「れ」. The comma still asks for a breath.
The voice leaves headroom for those swells, so match
levels when comparing with Original. Select Original to reset the other
preset controls too. Changes to a score take effect when you sing it again.
A live key has no known note length or next note, so it uses the selected
source and posture without the tune's look-ahead.

To hear the Japanese articulation, try 「わたしのうた」 and 「さくら さくら」.
With Natural on, a single /t/ between vowels within a kana word has a
shorter release. A connected /s/ takes less air, even across a space.
A new phrase, a catch breath, っ or ん keeps the ordinary attack. Try
「つちゅ ずじゅ すしゅ」 too. In つ, ず and す the lips hold back the
rounding of the following vowel through the hiss. The corresponding
ちゅ, じゅ and しゅ keep their usual lip movement. To listen to the folds
over a longer note, hold あ for three seconds with vibrato at zero.

## Voice types and a build of your own

**Voice type**, beside the tune and in Speak, starts you from a person: Soprano,
Mezzo, Boy soprano, Countertenor, Tenor, Baritone, Bass, Enka, Idol, Intimate
(a close, breathy voice) or Rasp. It sets the body, the use of the folds, the
singing style and the vibrato. Everything stays free to change afterwards.
Male, Female and Child bring back the average bodies. The types were chosen by
hand. They are not measurements of a singer.

**Voice → Person** holds the person's own dials, in Play and Sing (the last five in Sing only):

| Dial | Range | What it changes |
| --- | --- | --- |
| Size | 80–120 % | The whole head and neck. Every formant moves |
| Throat | 80–125 % | The pharynx alone. Long is darker |
| Folds | 60–150 % | The folds' length: the speaking pitch and where the registers change |
| Sinuses | 0–100 % | Three more cavities on the nose, beyond the maxillary pair everyone has. Heard when the soft palate is open: ん, or **Style → Nasal** |
| Falsetto | 0–100 % | The least head register, whatever the note |
| Growl | 0–100 % | The false folds swing at half the voice's rate (a third above 240 Hz) |
| Cheeks | 0–100 % | Slack cheeks move with the voice and sound through the skin. Heard most on い and う |
| Pressed | 0–100 % | How firmly the folds are held together |
| Lowest, Highest | notes | The range this person sings with ease. Until you set it, it follows the body and the folds: A2–E4 for the average man, G3–C♯5 for the woman. Move both and the change to head voice moves too; widen it, as training does, and it stays |
| Strain | 0–100 % | What a note outside that range costs. Above it the voice presses, the larynx climbs and the sound roughens. Below it the voice slackens and weakens |
| Raw | 0–100 % | How unsteady the voice is: rough starts and ends, no two alike, patches of hoarseness, more of it short of air. 50 % is about one untrained-sounding pop singer we measured, 100 % is husky. With Strain as well, high notes crack now and then |
| Inhale | 0–100 % | How loud the breath before the next phrase is. 0, silent, until you turn it up, whatever the style. 25 % is a little under a real singer's, 100 % is a gasp |

The lungs are finite in Sing. **Singer → Lungs** sets how much of a real
person's air they hold (4.8 L for the man, 3.5 for the woman, 100 %). At 0 the
breath never ends. A voice that runs short loses pressure and, with Raw, turns
hoarse. Each singing style starts you with its own Strain and Raw: more
in pop, enka and anime, less in opera, sacred and choral.

A build dial rebuilds the voice when it rests, which stops the song. Speak uses
the Natural folds once a voice type is chosen. The plugin does not have these
controls yet.

## Render a melody

Save the following as `phrase.json`. Each pair gives a MIDI pitch and duration
in beats. Use pitch 0 for a rest. The example uses one note per Japanese mora.

```json
{
  "preset": "solo",
  "bpm": 88,
  "lyrics": "あおいそらに、ひかりあふれ。",
  "notes": [[66,1.5],[64,0.5],[62,2],[71,1],[69,1],[67,2],
            [66,1],[67,1],[69,2],[64,1.5],[61,0.5],[62,3]]
}
```

```sh
cargo run --release -p chimera-cli -- render notes phrase.json phrase.wav female
```

`preset` recalls the same singing controls as the web menu and defaults the
meter to 4. Explicit fields, including zeros, override the preset. For example,
`"vibrato": 0` keeps straight notes and `"kobushi": 0` removes turns. Existing
files without a preset retain their defaults. The older `style` field on its
own selects the style rules without enabling the new source. The CLI keeps
its own lung pressure and tension defaults, so its output can differ from the web app.

`"voice"` names a voice type (`soprano`, `mezzo`, `boysoprano`, `countertenor`,
`tenor`, `baritone`, `bass`, `enka`, `idol`, `intimate`, `rasp`), and `"body"`
and `"source"` set any of the dials over it:

```json
{ "voice": "enka", "body": { "female": 0, "size": 1.05, "folds": 1.2, "sinuses": 0.8 },
  "source": { "growl": 0.4, "cheeks": 0.5 }, "bpm": 72, "lyrics": "…", "notes": [[50, 2]] }
```

`"body"` replaces the type's whole body. An unknown name in `"source"` is an
error. `chimera render text out/hello "Good evening." intimate` speaks as one.

## What moves

The score sets the pitch. Lung pressure makes small changes around it.
The lower and upper margins of each fold move out of phase. The model
also splits the opening along its length. The back opens first and closes
last. The two halves move more nearly together when the singer presses.
The contact responds most near its neutral setting and flattens out at
either extreme. Local contact follows its drive with a 45 ms time constant.
The delay between the two ends follows more slowly (80 ms). This lets
the closing edge change shape through a straight note even with vibrato
off. In mixed voice the folds keep more contact as the pitch rises.
The time constants and register curve are model choices. A [study of sustained notes
in one trained baritone](https://doi.org/10.1016/j.jvoice.2014.08.009)
motivated treating adduction separately from loudness.
Returning pressure moves a damped mode of the fold cover. The airway uses
the combined opening to calculate flow. When the folds are apart, the
steady jet can produce stronger frication. It still needs flow.

The mouth opens as a choir's does (`openness`, Open in the panel): at the Solo style's 0.65 the
teeth are 2.8 cm apart for あ and 1.2-1.6 cm for the others, the lips with them, and あ goes to about
three fingers (5 cm) on high notes with `pitchAdapt`. Consonants are made from a spoken mouth.

A sustained syllable has one pressure swell across tied notes. The jaw
and lips follow it, giving way to consonant closures. Between adjoining
vowels the score sends the articulators towards the next shape a little
early. This compensates for their inertia. The beat stays in place.
In quick runs, **Support** lets the pressure follow melodic peaks and
syllable stress. **Accent** adds weight on the beat and eases off between
beats. Set the meter to zero to remove this beat pattern. The extra
pressure change tapers off between 220 and 380 ms per syllable and
skips ties.
Between phrases the singer waits, then draws the breath just before the next
entry, for longer when the last phrase used more air. Gaps under 0.12 s go
without one.
With a light catch breath, a phrase just over six seconds can finish in
one breath. A full catch keeps the original six-second threshold.

The folds are still driven. This model cannot predict spontaneous changes
of register. The same physical model serves all styles. The instrument
uses no recorded audio or performance tracks.

- The scale of the phase offset comes from [Titze, Jiang and Hsiao (1993)](https://journals.sagepub.com/doi/10.1177/000348949310200111)
  on excised canine larynges. The exact lag, compliance and damping in the model
  are estimates. [Titze (2008)](https://pmc.ncbi.nlm.nih.gov/articles/PMC2811547/)
  describes acoustic feedback.
- [Orlikoff et al.](https://pubmed.ncbi.nlm.nih.gov/23059188/) observed several
  patterns of contact along the folds. We model one of them. The maximum
  delay of 5.5% of a cycle is an estimate. The small pitch response uses
  2 Hz per cm of water, the low end of the range discussed by
  [Titze (1989)](https://pubmed.ncbi.nlm.nih.gov/2926005/), capped at 1.8%
  of the current frequency. The model uses lung drive as a proxy for
  subglottal pressure.
- [Burk et al.](https://doi.org/10.1121/10.0022582) measured how singers
  moved the lips and jaw as they varied loudness on a single pitch.
  [Köberlein et al.](https://doi.org/10.1371/journal.pone.0325284) studied
  changes in the open phase during the same type of exercise. The amounts
  of motion here are model choices. Audio alone does not uniquely determine
  a singer's anatomy.
- For connected notes the planner uses [Saitou et al. (2009), table 1](https://www.isca-archive.org/interspeech_2009/saitou09_interspeech.pdf)
  as a scale for pitch preparation and overshoot. It limits the excursion on
  wide leaps and preserves written bends and breath boundaries.
- [Ogasawara (2011)](https://openurl.ebsco.com/contentitem/gcd%3A67470514?crl=c&id=ebsco%3Agcd%3A67470514&jrnl=18107478&sid=ebsco%3Aplink%3Acrawler-gcd)
  found a shorter voice onset time for Japanese voiceless stops inside
  spoken words. The sung releases (28 ms for k, 18 for p and t) and smaller
  glottal openings are estimates between spontaneous speech's bursts (25 and
  16 ms) and those of the singer of [PJS](https://sites.google.com/site/shinnosuketakamichi/research-topics/pjs_corpus)
  (20 and 14). The planner shortens the release to fit fast notes.
- [Yamakawa et al.](https://www.internationalphoneticassociation.org/icphs-proceedings/ICPhS2011/OnlineProceedings/RegularSession/Yamakawa/Yamakawa.pdf)
  studied Japanese sibilants. We compare the spectrum near release. The
  lip targets and 25 ms transition on either side are synthesis choices.
- [Measurements of mixed voice](https://pubmed.ncbi.nlm.nih.gov/33518476/)
  place its open quotient between chest and falsetto. The Natural source
  uses a quadratic rise in open time across registers at fixed drive.
- [Friberg's performance rules](https://www.speech.kth.se/publications/pdfs/friberg_a.pdf)
  informed the phrasing. The strength of short-note accents is a musical choice.
- [Rossing, Sundberg and Ternström (1986)](https://pubmed.ncbi.nlm.nih.gov/3722607/)
  informed the difference in ring between solo and ensemble parts. The style
  settings are musical choices. They have no listener rating.
