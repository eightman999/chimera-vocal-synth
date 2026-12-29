# From breath to a stable sung vowel

Choose **Solo**, turn on **Tissue** and enable the lungs, natural movement and breath
support. Try a held vowel after a rest, then two vowels joined under the same breath.
The initial consonant can pass air before the folds have done enough work to sustain
a tone. A pitch change on its own should not start another breath.

## What changes during the attack

The mechanical source already receives pressure and acoustic feedback from the two
airways. Three controls prepare it. They run on the existing gesture and tissue clocks.
For the respiratory and posture model, see [The singer and the microphone](whole-body.md).

* **Adduction.** The back of the glottis can still pass air while the vibrating edge
  approaches contact. Length and the difference between the two end separations in
  the BodyParts3D ligament model give a wedge of about 13.30 × (5.66 − 1.62) / 2 =
  26.9 mm². This static geometry supplies a scale. We take up to 12% of 0.268 cm²,
  scaled with the body, and give 40% to the edge and 60% to the posterior gap.
  The two time constants are 26 and 42 ms at reference size. The effect ends by
  180 ms. An existing larger opening wins, a closure can block the extra gap,
  and an extreme Onset setting suppresses it. These fractions and decay times are
  design choices. [Shiba and Chhetri](https://pubmed.ncbi.nlm.nih.gov/26690882/)
  describe the different closure trajectories for breathy and pressed onsets.
* **Length and tension.** On the first held note, retain the signed preparation in the
  score as a residual cricothyroid rotation. The tilt stays within ±0.010 rad. The
  projected insertion lever divided by ligament length is about 11.48 / 13.45.
  The small-signal gain uses 13.5% strain per octave, based on the
  [first octave in a study of professional singers](https://pubmed.ncbi.nlm.nih.gov/29114888/).
  Lengthening changes in the next octave. We use this slope only for small corrections.
  The 30 ms response is an approximation informed by
  [a canine experiment](https://pubmed.ncbi.nlm.nih.gov/9297670/). The tilt changes
  the tissue's tuning parameter. Airflow and tissue movement determine the resulting
  cycles. The model waits for eight cycles, then accumulates 70 ± 40 ms weighted by
  voicing before relaxing the command with a 40 ms time constant. Those timing rules
  remain hypotheses. The scored opening and the residual share the same excursion.
* **Expiratory effort.** Use only the missing part of a planned swell. The abdominal
  drive rises with pitch between 135 and 275 Hz. A deliberately quiet start, a
  consonant or a release can suppress it. The prepared pressure and the measured
  wall contribution overlap, so use the larger compensation once. If a score arrives
  in pieces, a later breath point can complete the plan. Cancelling the score clears
  the preparation. The higher of the positive breath command and the
  manual gate counts toward the planned level before recruitment. Decay
  from full effort to 35% over 130–280 ms of voicing-weighted time after
  the eight-cycle check. Independently fade the entire effort over
  305–420 ms of phrase time even if voicing never stabilizes.

The length and effort terms require the opening intonation cue. Their weight rises
with note length from 380 to 700 ms and falls to zero by 420 ms of phrase age.
Legato intonation, tagged consonant pitches and unpitched speech have separate paths.
There is no extra waveform, starting impulse or gain envelope on the recorded signal.

## When two phrases arrive separately

Queue both sets of gestures before rendering the release. The first plan can
leave a 150 ms exhalation across the following vowel. The voice checks the
score for the next pitched segment, including an anticipated consonant. It
refits the opening and pressure drop together on a temporary copy. A shorter
stop release can have the same ramp as an ordinary vowel release. Check the
endpoint of the breath before treating that stop as the next phrase. A later
call cannot change samples already played.

In Rust, append a chunk with `HumanVoice::schedule`. This keeps a breath
the voice prepared from an earlier, already pruned gesture unless the new
chunk changes that breath. If you replace a passage via `voice.score.clear()`
and `voice.score.add_all(...)`, the next control tick reads the new release
and breath even if the gesture count stayed the same. To start a new
performance, use `cancel_score()` before scheduling it. The moving folds
and the breath in progress belong to the voice.

To give the first pickup room, pass the **start of the previous note** in
seconds on the `t0` clock. Use `previousBeat` with `planSong`, or
`plan_song_after(notes, options, Some(previous_beat))` in Rust. The notes CLI
supplies it across a written rest. This hint applies to automatic timing under
Natural when the language supplies an onset share. For instance, a Japanese
130 ms pickup with 120 ms between beats can take 54 ms (45%). A 12 ms
minimum per consonant still applies. Explicit consonant timing and the
beat itself stay in the performer's hands.

We tested 100 ms second notes after three lengths of first note (100, 200
and 720 ms), with あ, さ, か and ま at two pitches in 48 kHz WebAssembly.
At a 20 ms rest **20 of 24** second notes had no mechanical cycles before
the change, and **none** afterwards. A second check looked for a 40 ms
window above −57 dBFS with a compatible mechanical cycle count and
normalized autocorrelation ≥ 0.55 near the target (about ±150 cents). Missing windows fell from 24 to 0 at a 20 ms rest
and from 11 to 0 at a 50 ms rest. These checks catch dropouts. They
cannot judge diction, timbre or perceived continuity.

## Earlier measurements of the opening

We compared builds with SHA-256 prefixes `f2d481a4940f` and `b1dca274f8b3`.
The second includes the body and the airway optimization. No virtual mic was used.
The following are development measurements. They do not establish perceived naturalness.

We used the first sustained sound per straight long-tone file in the local
[VocalSet corpus](https://doi.org/10.5281/zenodo.1442513) by Wilkins, Seetharaman,
Wahl and Pardo ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
Of 100 recordings, 66 from 17 singers had usable starts and steady
parts. For comparison, each synthetic body sang /a e i o u/ with eight takes per
vowel at 16, 44.1 and 48 kHz, using 9 cm H₂O, support 0.85 and no vibrato.
Each note lasts 1.5 s. These are pooled medians, with repeated observations of
singers and of settings. The two body templates do not identify individual singers.

Resample to 16 kHz, high-pass at 55 Hz, and sample a 20 ms RMS window and 40 ms
normalized autocorrelation every 5 ms. Time zero is the start of 25 ms above
−20 dB relative to the sound's own median at 450–800 ms. A valid pitch requires
correlation ≥ 0.72, level ≥ −24 dB and 76–700 Hz. Report the first 100 ms run
within ±3 dB, ±35 cents or both, relative to the steady part, capped at 500 ms.
The times measure settling after acoustic onset. Beat latency and pitch accuracy
against the score require separate checks.

| Source | Accepted | Level (ms) | Pitch (ms) | Both (ms) |
|---|---:|---:|---:|---:|
| Recordings, male | 31/55 | 215 | 210 | 340 |
| 130 Hz, previous | 114/120 | 210 | 47.5 | 210 |
| 130 Hz, current | 105/120 | 195 | 190 | 245 |
| Recordings, female | 35/45 | 140 | 150 | 185 |
| 260 Hz, previous | 109/120 | 340 | 10 | 340 |
| 260 Hz, current | 116/120 | 85 | 150 | 170 |

The leading-noise screen excludes starts with a 90th percentile above −32 dB
at −180 to −40 ms. This also excludes some synthesized breaths. Moving its end
to −80 ms admits all 240 synthetic cases. Pitch then takes 50 → 197.5 ms at
130 Hz and 10 → 150 ms at 260 Hz. Joint times are 207.5 → 250 and 307.5 → 170 ms.
The higher voice now builds level too quickly. Over a wider 96–525 Hz stress
panel the original screen admits 134 → 131 of 200 and the shorter screen
178 → 182. All synthetic exclusions in those panels came from leading sound.

### A separate check after selecting the build

We kept the first /a/ and /i/ long tones at pp and forte separate from development.
The 80 recordings can contain the same people. Only four straight examples from
three people survived the steady-tone screen. The median absolute error of the
joint time decreased from 110 to 100 ms, while pitch error increased from 120 to
170 ms. This group is too small to rank the builds.

For 38 examples with sustained pitch modulation from 15 people we also tested a
fixed 55-cent, 5.5 Hz vibrato. We chose this analysis after examining the real
recordings and before measuring either synthesizer. A 10 ms hop and a 180 ms
forward average reduce sensitivity to vibrato phase. Aggregating the absolute
time differences within singer and then across singers, the joint error fell
from 115 to 65 ms. Without averaging it **rose from 140 to 165 ms**, with
13 → 8 synthetic misses and 16 recorded misses by 500 ms. The forward window
looks ahead. Its leading edge gives no real-time estimate of onset latency.
That version still had trouble matching the first few cycles of individual
voices. No recordings or trained parameters are distributed with the engine.

## When to ease abdominal effort

A strong initial effort used to decay on the phrase clock even when the folds
were still starting. We tried recruiting the stronger part only after voicing.
That weakened the first 100 ms and increased the level error for five of six
higher singers in development. We kept the original recruitment and used
the tissue clock for relaxation. The hard stop still uses phrase time.
[Respiratory measurements in singers](https://pmc.ncbi.nlm.nih.gov/articles/PMC4861272/)
show abdominal motion before phonation and individual variation.
[Measurements at onset](https://pubmed.ncbi.nlm.nih.gov/31481279/) distinguish
the first oscillations from the first closure. Neither study establishes
the timing constants in this model.

We compared this change with `2bd7187`. We specified a level measure before
screening the first long /e o u/ in each of three conditions for 20 VocalSet
singers. A periodic start requires
four valid frames out of five in 5 ms steps. Levels are relative to the
median 500–1000 ms later. Compare the 20th, 50th and 80th percentiles in
each of the first three 100 ms intervals. Average the nine absolute
differences in dB per example. A failed synthetic tone counts as 80 dB.
We used the Solo preset, 44.1 kHz and the nearest 10 Hz, with the same
fixed vibrato as above for modulated examples. The dividing pitch was
220 Hz. We retained 80 of 180 recordings from 19 singers, 23 for development and 57 at
pp and forte for a check after selection. Singers overlap across conditions.

| Group | Recordings | Singers | Before (dB) | After (dB) | Paired change (dB) | Closer / further |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Higher straight, development | 13 | 6 | 2.19 | 1.90 | −0.52 | 4 / 2 |
| Higher modulated, forte | 21 | 10 | 2.06 | 1.83 | −0.20 | 8 / 2 |
| Higher modulated, pp | 11 | 5 | 3.01 | 2.40 | +0.33 | 1 / 4 |
| Lower modulated, forte | 12 | 6 | 1.75 | 1.75 | 0 | 0 / 0 |
| Lower modulated, pp | 9 | 6 | 12.31 | 12.31 | 0 | 0 / 0 |

Each column uses medians within and then across singers. **Paired change**
takes the difference on each recording first. At pp the two separate
medians hide a regression for most higher singers. One higher forte example
exceeded the steady pitch spread limit in both runs. The lower examples
were unchanged. On the previous /a i/ set of 38 modulated examples the
joint timing error rose from 165 to 175 ms (65 to 70 ms with the 180 ms
window). Periodic onset and the first simulated cycle had zero median
shift in the higher modulated set. These are different tests of the attack.
Soft singing and the time it takes level and pitch to settle together
still need work.

## A soft high note

In the web app, choose a voice type and the **Solo** style in **Sing**.
Open **Stage → Posture** and switch **Tissue** on. Under **Throat**,
set **Breath** to 6.5 cmH₂O and **Opening response** to 0%. Close
**Stage**. In **Voice**, set **Singer → Support** to 85% and
**Song → Vibrato** to zero. Leave **Natural** and **Lungs** on.
Use a score so the singer controls the breath.

Compare a held /e/ at 530 Hz on the shorter folds with a short /a e/
rising from 240 to 445 Hz on the longer folds. Listen for the start,
the change of pitch and the last few cycles separately. Keep the mic in
the same place when comparing singers.

### Where the controls act

- The extra coordination peaks at a **source setting** of 6.5 cmH₂O and
  tapers to zero at 4.5 and 9. It needs a voiced pitch gesture and scored
  breath above the performer's gate. The attack uses completed cycles of
  the lower margin. Over cycles 1–5 it speeds the pressure rise toward
  the same target. The extra speed fades by 140 ms. Over cycles 8–22
  the folds can give back some automatic breath and posterior closure.
  Changing pitch in one breath keeps the phrase clock running.
- As the voice settles, the upper margin can vibrate with less effective
  mass. The change ramps in between 75 and 205 ms. Its pitch factor uses
  target Hz times relative fold length, rising from 255 to 350 on that
  scale. The reduction is bounded by 18% and the existing material
  minimum. The lower mass, the performer's stored settings and the phase
  of the mechanical solver are preserved.
- A short leap with automatic glide can transfer weight between two
  adjacent pitch ramps. Tagged notes, three simultaneous pitch gestures
  and an explicit slower glide keep their existing interpolation. Breath
  and opening follow the same release so the last vowel can last longer
  within its written time.
- A held aspirated stop can saturate the opening control well into its
  45 ms return. Adduction can start earlier **within that return**. As
  another opening takes over, its own area is preserved and only the
  stop's correction fades. Dropping the correction at the first trace of
  the next /h/ could jump from 0.019 to 0.360 in one control tick.

These ranges and time constants are engineering choices.
[Register transitions in sopranos](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0175865)
and [vocal fold geometry](https://pmc.ncbi.nlm.nih.gov/articles/PMC10514229/)
motivate testing different contact patterns. Neither study gives a mass
setting for a singer. [Voice onset time varies with the task](https://pubmed.ncbi.nlm.nih.gov/16426814/).
The timing reference here is the score.

### Checks against the previous controller

Run `cargo test -p chimera --test soft_singing` and
`cargo test -p chimera --lib singing_posture`. The first drives the
mechanical voice through the public planner. The second includes an
overlapping stop and /h/ and checks both command orders.

In 240 two-vowel drills at 48 kHz, 75 of 480 note endings previously
missed the target by more than a semitone. Now 36 do. In the middle of
each note the count fell from 16 to 9. The ending estimate fits the
lower-margin cycle times over 60 ms ending 5 ms before release. The
drills include both fold lengths, rests of 0, 35 and 160 ms, and pressure
settings 5.8, 7.15 and 8.05. The 36 misses include large leaps.

For /ka ta pa/ at 410 and 595 Hz, both alone and after a vowel, the mean
absolute offset of the first cycle in a run of four fell from 23.9 to
1.3 ms over 12 trials. Use the **written beat**. The second /ka/ borrows
47.25 ms here, so adding its usual 50 ms to the vowel start gives a
different time. Reopening of the oral tract stayed at the same tick.
The recorded sound gave a separate result. A trailing correlation test
could catch a short burst before voicing on /pa/. Requiring ten
consecutive 1 ms readings at 0.75 moved the median detection time from
37 to 14 ms after the beat. This includes the detector's own delay.

After selecting the controller, we checked held vowels against 71
steady 200 ms windows from 17 VocalSet singers in slow piano scales.
A singer contributed at most one example per vowel. We matched the vowel,
fold group and pitch rounded to 10 Hz, using 50 distinct synthetic
vowels at 44.1 kHz. We averaged absolute errors in H1, H3 and H4 relative
to H2 within each singer, then weighted singers equally.

| Reference windows | Singers | Before (dB) | After (dB) | Singers closer |
| --- | ---: | ---: | ---: | ---: |
| 390–700 Hz, 71 | 17 | 10.84 | 10.42 | 11 |
| 500–700 Hz subset, 45 | 10 | 12.81 | 12.08 | 7 |

The broader 1–5 kHz to 0.1–1 kHz level ratio got **worse** in the higher
subset, from 8.73 to 9.02 dB absolute error. The recordings overlap with
earlier work by singer. Selecting stable vowels excludes difficult
starts. In a separate check of ten soft attacks from seven singers, six
had a smaller paired level error, while the two group medians went from
1.80 to 1.83 dB. These tests measure acoustics and timing. They cannot
tell us which voice a listener will prefer.

### Which vowels still lose brightness?

On the 500–700 Hz subset the errors in the band ratio grew for all
nine /i/ singers and eight of nine /e/ singers. These are the isolated
IPA vowels. The Japanese planner uses different articulatory targets
for い and え. The second harmonic crosses the boundary between bands
at 500 Hz, so comparisons close to it are particularly sensitive.

To separate the changes, we held seven vowels at six pitches on the
shorter folds, with pressure settings of 6.5 and 12. We disabled only
the upper mass change in a diagnostic build. With it enabled, at
530, 570, 595 and 640 Hz the mean 1–5 kHz level relative to 0.1–1 kHz
fell by 2.12 dB for /i/ and 1.48 dB for /e/ at 6.5. The first two
resonances of the linearised tract moved by less than 0.01 Hz between
those builds. The two margins still interact with airflow and pressure.
The held sound alone cannot separate the forces on them.

A second check used weak and loud 200 ms windows from **one sustained
vowel by the same singer** in VocalSet's messa di voce recordings.
We required at least 6 dB of contrast and at most 35 cents of pitch
difference, and checked H1 and H2 in both windows. Of 22 reference
pairs, 12 synthetic pairs passed before and 18 after. The 12 in common
cover six singers and only /a u o/. On those pairs the mean absolute
error in how the three harmonic ratios changed fell from 8.63 to
7.22 dB. The error in the level change rose from 5.14 to 5.28 dB.
We used pressure settings 6.5 and 12 as proxies. We do not know the
singers' actual pressures.
