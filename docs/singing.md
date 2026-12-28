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

For a wider, slower vibrato, select **Solo** and hold a vowel for two
seconds. In **Voice → Song**, start with **Vibrato** at 74 cents and
**Rate** at 5.4 Hz. Set **Range → Vib shape** and **Ornament → Late vib**
to zero to hear the swing early. Raise **Vib shape** to let the note
develop, or turn down **Vibrato** if short notes start to wobble. The
depth dial sets a target. The actual pitch excursion depends on the
note, the singer and the take.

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

Open **Voice → Person** in Play or Sing. **Build**, **Colour** and **Anatomy**
shape the person. Sing adds **Range** and **Life** for the performance.

| Dial | Range | What it changes |
| --- | --- | --- |
| Size | 80–120 % | The whole head and neck. Every formant moves |
| Throat | 80–125 % | The pharynx alone. Long is darker |
| Folds | 60–150 % | The folds' length: the speaking pitch and where the registers change |
| Thickness | 70–130 % | The depth of the vibrating edge of the folds. Thicker edges stay in contact longer. Try a held vowel at one pitch |
| Tube | 85–115 % | Length of the narrow passage just above the folds. Turn up to lower the singer's ring |
| Fossa | 80–120 % | Depth of the two pockets beside the larynx. Deeper pockets move a dip in the upper harmonics down in frequency |
| Take | 0–99 | Choose a repeatable pattern of small changes in breath, pitch and vocal fold motion. A larger number does not make the changes stronger |
| Sinuses | 0–100 % | Three more cavities on the nose, beyond the maxillary pair everyone has. Heard when the soft palate is open: ん, or **Style → Nasal** |
| Falsetto | 0–100 % | The least head register, whatever the note |
| Growl | 0–100 % | Bring the false folds together. With Tissue on, the air can set them vibrating. The pulse source uses half the voice's rate, or a third above 240 Hz |
| Cheeks | 0–100 % | Slack cheeks move with the voice and sound through the skin. Heard most on い and う |
| Pressed | 0–100 % | How firmly the folds are held together |
| Lowest, Highest | notes | The range this person sings with ease. Until you set it, it follows the body and the folds: A2–E4 for the average man, G3–C♯5 for the woman. Move both and the change to head voice moves too; widen it, as training does, and it stays |
| Strain | 0–100 % | What a note outside that range costs. Above it the voice presses, the larynx climbs and the sound roughens. Below it the voice slackens and weakens |
| Raw | 0–100 % | How unsteady the voice is: rough starts and ends, no two alike, patches of hoarseness, more of it short of air. 50 % is about one untrained-sounding pop singer we measured, 100 % is husky. With Strain as well, high notes crack now and then |
| Inhale | 0–100 % | How loud the breath before the next phrase is. 0, silent, until you turn it up, whatever the style. 25 % is a little under a real singer's, 100 % is a gasp |
| Onset | −100–100 % | At the start of an outbreath, move from air before the note through a balanced onset at zero to a firmer attack. Playing legato keeps the breath going |
| Chest | 0–100 % | Hold on to more chest voice when singing high and strongly. Ease the pressure to return to head voice. Falsetto still sets the minimum |

The lungs are finite in Sing. At 100 % **Singer → Lungs** gives the man
4.8 L and the woman about 3.5 L. At 50 % they hold twice as much. At 0 the
breath never ends. A voice that runs short loses pressure and, with Raw, turns
hoarse. Each singing style starts you with its own Strain and Raw: more
in pop, enka and anime, less in opera, sacred and choral.

A build change, including **Take**, rebuilds the voice and stops the song.
Start another note or tune immediately to use the new body. The browser
remembers Onset and Chest like Inhale. The build belongs to the current
session. A fresh engine and the same inputs reproduce a take. A running
instrument keeps its own clock between notes. Speak uses the Natural folds
once a voice type is chosen. The plugin keeps its existing host controls.

## Move the larynx and change throat width

Open **Sing → Voice → Person → Shape**. These controls work with either source.
Hold the same vowel at the same pitch. Try the following changes one at a time.

- **Larynx** moves the resting height up or down by up to 8 mm in the reference
  head. A smaller head scales the distance down. Lowering the larynx usually
  lengthens the tract. Vowels, effort and the singer's own motion still move
  the larynx around that position, within the usual articulation limits.
- **Pharynx** changes the width of the lower throat from 75% to 130%. Try 122%
  with the larynx at zero, then turn the larynx down. This width acts sideways.
  The section diagram can change even with the tongue stationary in the side view.
- **Song → Ring** adjusts the narrow tube just above the vocal folds. Compare
  40% with 70% to hear a change in constriction at constant tube length.
  With **Style → Posture** at zero, the vowel keeps the live Ring setting.
  At 50% the target is halfway from that setting to the style's narrowing.
  Even at 100% the resting shape keeps a small influence, like the other
  vowel controls. The face and spectrum mark **Ring on** when the current
  narrowing reaches 80%. This is a measure of shape, not a loudness meter.

The amber outline spans the pharynx and the white one follows the mouth to the
lips. The outline is the equivalent radius calculated from each section's area.
The length above it is measured along the tract. The dials give resting settings,
so the readout can keep moving on a held note.

**Save voice** remembers both controls. Older voices use 0 mm and 100%.
Fit starts with the current shape. The two dials stay fixed unless you
choose **Fit throat shape** with **Tissue** on. In a notes
file, `"larynxHeight": -0.4` lowers the larynx by 4 reference mm and
`"pharynxWidth": 1.1` widens the lower pharynx by 10%. Both go inside `source`.

## Sing with self-oscillating folds

Open **Sing → Voice → Person** and turn on **Tissue**. Hold a vowel and
vary **Breath**. The two margins of the folds move under the air load.
The pitch command changes the mechanical time scale, and the next pulse
has to come from the movement itself. At low pressure the folds can stop.
If a note only breathes, start at 8–9 cm H₂O, reduce **Breathy** and set
the four **Mechanics** dials back to 100%. Set **Balance → Asymmetry**
to 0%. Then change one setting at a time.

| Dial | Range | What changes in the simulation |
| --- | --- | --- |
| Mass | 80–120% | The inertia of the upper edge |
| Coupling | 80–120% | The spring between the two edges |
| Damping | 80–120% | The viscous loss in both edges |
| Rest gap | 70–130% | The opening of the vibrating part before air moves it |
| Asymmetry | 0–12% | Opposing shifts in left and right tension, with reciprocal mass changes |
| Abdomen | 14–55% | The abdominal share of passive chest wall compliance |

For example, 3% gives the two sides spring strengths of 103% and 97%.
They share a single air column and collide with one another. A difference
of a few percent can change the sound of the attack. Try this on a soft
vowel, then on a louder one. Large differences can make quiet notes harder
to start or sustain.

To hear the second pair, try a sustained **ɑ** with the male body,
**Tissue** on, **Natural** at 100%, 150 Hz and 9 cm of water. Turn
**Growl** slowly from zero to full. Listen for a lower buzz that comes
and goes as the pressure and vowel change. The extra resistance can
quieten the voice. The pitch reading still follows the true folds.
With a different body or a higher note the two pairs can run at
different rates. [How the false folds get their drive](tissue.md#the-false-folds)

Hold a key on **Balance**. Each dot pairs simultaneous displacements,
with the left fold on the horizontal axis and the right on the vertical.
**Lower** and **Upper** share a scale in the model's reference millimetres.
The dots lie on the diagonal for equal motion and can fan out or form a
loop as the two sides move differently. They cover the last 320 ms at
most. The display samples once per audio block, so it cannot show every
cycle or measure the vibration rate.

With **Tissue** on and **Lungs** and **Natural** above zero, open **Ribs**.
The amber and white traces cover three seconds. They show how much air
each compartment contributes above or below relaxed expiration in percent
of vital capacity. At rest the display reads zero on both traces, with
35% of vital capacity still in the model's lungs. The **Abdomen** dial
changes the way the two compartments move under the same pressure.
The muscles can move one out while the other moves in. Try a connected
downward leap and watch **Check** for a brief rise in inspiratory pressure.

You can play the same notes, lyrics, vibrato, onsets and ornaments with
either source. A mechanical attack may arrive later, and changes in
pressure and mouth shape can pull a note away from the requested pitch.
**Tissue** applies to singing in the web app. It stays off for Play,
Speak and the plugin. Saving a voice keeps the switch, four **Mechanics**
settings, **Asymmetry** and **Abdomen**, even with the switch off. Missing
settings in old voices default to the original source, 100% for the
multipliers, 0% for asymmetry and 35% for abdominal compliance.

For the CLI, add this member to an existing notes file, merging the keys
into its existing `source` if present.

```json
{ "source": { "tissue": 1, "upperMass": 1, "foldCoupling": 1, "foldDamping": 1, "restGap": 1, "foldAsymmetry": 0.03, "abdomen": 0.35 } }
```

[How the folds move and how to test them](tissue.md)

## Find a starting voice from vowels

In the web app, choose a voice near the one you want and set its style.
Open **Sing → Voice → Person → Fit**. Try **A**, **I** and **U** from the
same person. Use one steady, unaccompanied vowel per file, ideally in a
comfortable part of the range. One to five clips work, each 0.45–8 seconds,
up to 8 MiB and 80–600 Hz. A mono PCM WAV is a good first choice.
If the lyrics contain kana, **Japanese vowels** starts on. It sends
あいうえお through Sing's pronunciation rules. Switch it off to use
the IPA targets /a i u e o/ instead.

**Find settings** compares each clip with CHIMERA singing the vowel at
that pitch. Files stay in the browser. The search runs in a worker,
separate from the audio thread. Cancel to stop the search. Close the
dialog to release the selected files. Singing always uses the physical
model, including after a fit.

You can include the four **Mechanics** dials in a second pass with Tissue on.
Fit leaves **Asymmetry** and **Abdomen** as you set them. While the panel
is open, **Try again** measures the selected vowels afresh. If the measurements
and starting voice match, it reuses the completed trials, including any
throat or tissue refinement you already tried. It keeps the numbers in
memory only. Replacing a clip or closing the panel discards them.

The table shows changes to Size, Throat, Thickness, Tube, Fossa, Pressed,
Breathy and Bright. The RMS gap in dB measures the difference in relative
harmonic levels on the chosen clips. **Apply** stops singing and cancels
any recording in progress. **Undo** works until the dialog closes.
Listen to words and notes outside the recording before deciding. A single
high vowel gives little information about the shape of the throat.

**Save voice** downloads the current settings, including any manual edits.
To keep a suggestion, apply it first. **Load voice** previews the differences
before applying. The JSON contains the body, voice source controls, range,
Strain, Raw, Inhale, Onset and Chest. It leaves out recordings, file names,
pitch, lyrics, tune and style. Choose the same style separately to reproduce
the way the part is sung. A saved voice type restores the menu and the
choice of source in Speak. If Fry is on, the search leaves it off for the
comparison because it can pull the fundamental below the target pitch.

To sing a score with a saved person, keep the files separate.

```sh
cargo run --release -p chimera-cli -- render notes phrase.json take.wav --voice-file chimera-voice.json
```

The file overrides the body, tone, range and Life controls. The score
still sets the words, notes, style, vibrato and timing. The optional voice
type in the second file does not recall its style over the score. Both
**Load voice** and `--voice-file` can also read a score containing all the
saved fields. The two range limits can be omitted for the automatic range.

### How Fit compares voices

This is a small [analysis-by-synthesis search](https://pubmed.ncbi.nlm.nih.gov/21476670/).
The worker takes a stable 200 ms from each clip. It renders separate trials
at 48 kHz, without vibrato, skips 250 ms for the attack and compares 200 ms.
Four overlapping windows measure harmonics through 6 kHz. The search removes
the mean level in dB, smooths neighbouring upper harmonics and gives each
vowel equal weight. Two passes try smaller steps along eight controls, with
at most 33 renders per vowel. Large changes carry a penalty, separate from
the displayed RMS gap. The current settings win ties.

With **Tissue** on, the usual fit keeps the four tissue dials and both
throat shape dials fixed. You can choose one refinement for up to eight
more trials per vowel. The results show only the dials that changed.

- **Fit throat shape** tries combinations of three larynx heights and
  three lower pharynx widths centred on the current settings. The steps
  are 2 reference mm and 8 percentage points on the width dial.
- **Fit 4 tissue dials** tries small changes of upper mass, coupling,
  damping and rest gap, one at a time.

**Try again** lets you compare these options with the same clips and
starting settings. All modes preserve **Asymmetry** and **Abdomen**.
Try at least three different vowels and check a new word or pitch
before keeping a result.

The worker checks the measured cycles and radiated power every 20 ms.
A slow or irregular attack gets a further 500 ms to find a steady
200 ms interval within 6% of the reference pitch. The worker skips
unsustained candidates and reports an error if the starting voice
cannot sustain the reference.

Many different builds can produce similar levels. On high notes the
[widely spaced harmonics can miss a resonance](https://newt.phys.unsw.edu.au/~jw/reprints/Joliveauetal.pdf).
Microphone and room colour also affect the result. The estimates are
settings for this instrument. They cannot identify a singer or recover
the dimensions of that person's vocal tract.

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

`"body"` replaces the type's whole body. For example, the following is a
complete two-note exercise. Try setting `onset` to 0.4 and then `chest` to
0.8 to hear the start and the higher note separately. Most dials take
fractions in JSON (100 % is 1). `take` takes a whole number.

```json
{
  "preset": "solo", "bpm": 80, "lyrics": "あお",
  "body": { "female": 1, "child": 0, "thickness": 0.94, "tube": 1.06, "fossa": 1.1, "take": 7 },
  "source": { "onset": -0.35, "chest": 0.15 },
  "notes": [[64, 2], [73, 2]]
}
```

An unknown name in `"source"` is an error.
`chimera render text out/hello "Good evening." intimate` speaks as one.

## What moves

With **Tissue** off, the score sets the pitch. Lung pressure makes small changes around it.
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
one breath. On a long run Natural estimates how much air each catch can
replace, allowing for the next consonant. Before a voiceless stop such
as /k/, a short catch can use up to 40 ms more by building pressure
during the closure. The release stays on time. The sound uses the
simulated airflow. A comma can give the singer very little time to breathe. If
**Air** keeps falling through a fast passage, leave a rest between phrases
or turn down Lungs. At eight syllables a second there may be no vowel
long enough to borrow time from. Automatic catches leave tied notes intact.

At the beginning of a phrase the folds approach the first pitch while
still quiet. On a long final vowel the singer carries some pressure into
the release. Changing vibrato speed with depth at zero leaves the fold
irregularity alone. On a held syllable played across keys, the direction
of the pitch change also affects the blend of registers.

The folds are still driven. This model cannot predict spontaneous changes
of register. The same physical model serves all styles. The instrument
uses no recorded audio or performance tracks.

- [Hirano et al. (1971)](https://www.jstage.jst.go.jp/article/jibiinkoka1947/74/7/74_7_1189/_article/-char/ja)
  observed changes in the thickness of a tenor's folds with register.
  [Zhang (2016)](https://pmc.ncbi.nlm.nih.gov/articles/PMC4818279/)
  varied thickness and glottal opening independently in a model. Here
  Thickness changes the glottal depth, the lag between the lower and
  upper edges and the time spent open. The amounts are estimates.
- [Kitamura et al. (2005)](https://www.jstage.jst.go.jp/article/ast/26/1/26_1_16/_article/-char/en)
  found individual differences in the lower throat across vowels.
  [Dang and Honda (1997)](https://www.jaist.ac.jp/~jdang/DangLabHomePage/JAS00456.pdf)
  measured how the piriform fossae affect the spectrum. Tube and Fossa
  change the lengths of these airways independent of the whole tract.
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
- [NINJAL's comparison of ダ and ラ](https://kotoba.ninjal.ac.jp/qa/yokuaru/qa-246/)
  shows a longer contact farther forward for ダ in speech. In connected
  Japanese singing the tongue tip reaches the teeth for だ, で and ど.
  The tap keeps its brief contact farther back. The note times stay put.
- [Yamakawa et al.](https://www.internationalphoneticassociation.org/icphs-proceedings/ICPhS2011/OnlineProceedings/RegularSession/Yamakawa/Yamakawa.pdf)
  studied Japanese sibilants. We compare the spectrum near release. The
  lip targets and 25 ms transition on either side are synthesis choices.
- In sung し, Natural brings the tongue tip closer to the front teeth
  and lowers it to keep the air channel open. This moves more of the
  friction energy above 5 kHz. The following Japanese vowel determines
  the gesture, so しゃ and ひ keep their own positions. See
  [the comparison with ひ](hill-climb/log.md#separating-sung-し-from-ひ).
- [Measurements of mixed voice](https://pubmed.ncbi.nlm.nih.gov/33518476/)
  place its open quotient between chest and falsetto. The Natural source
  uses a quadratic rise in open time across registers at fixed drive.
- [Friberg's performance rules](https://www.speech.kth.se/publications/pdfs/friberg_a.pdf)
  informed the phrasing. The strength of short-note accents is a musical choice.
- [Rossing, Sundberg and Ternström (1986)](https://pubmed.ncbi.nlm.nih.gov/3722607/)
  informed the difference in ring between solo and ensemble parts. The style
  settings are musical choices. They have no listener rating.
