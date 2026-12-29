# The singer and the microphone

**Sing → Voice → Stage** opens a panel while the song plays. Turn on **Virtual mic** to hear
the placement. Drag the point from above or type the distances. **Posture** changes the
performer. **Parts** changes individual masses. **Throat** lets you compare two measured singing adjustments. The transport is
the same one used to start and stop the song. You can also start Record video, then open
Stage and move the mic during the take.

Stage and the voice have different lifetimes. The mic starts off. Its position and the body
controls are for the current session and stay out of a saved voice. Switching out of Sing
removes them from the audio path. **Throat changes the two existing Person → Shape dials**
and travels with the voice. Breath also edits the voice. Undo restores shape,
pressure and the opening response from when Stage opened.
The plug-in host has no Stage dialog.

## Try it with one note

Save as `note.json` and choose fresh output names.

```json
{
  "lyrics": "ah",
  "bpm": 90,
  "notes": [[60, 4]],
  "preset": "solo",
  "source": { "tissue": 1, "natural": 1, "lungs": 1, "lungSupport": 0.85 },
  "stage": {
    "lean": 6, "arms": 90, "toes": 0.5,
    "mic": true, "micX": 0.48, "micY": 0.32, "micZ": 0.15, "micWidth": 0.25
  },
  "micPath": [
    { "t": 0.9, "x": 0.48, "y": 0.32, "z": 0.15 },
    { "t": 1.9, "x": -0.48, "y": 0.32, "z": 0.15 }
  ]
}
```

```sh
cargo run --release -p chimera-cli -- render notes note.json take --motion motion.csv
```

The WAV is stereo at 48 kHz. Delete `micPath` for a fixed receiver. Also turn `mic` off to get
the usual dry mono WAV. A path requires the mic. Each point specifies **absolute seconds
from the start of the file** and three coordinates in metres. Times start at or after
zero and increase strictly. A point at zero replaces the initial position. Otherwise the
path starts at the supplied stage position. The final position holds. Interpolation is
linear at 100 Hz, followed by the same short transition as a live edit. A trajectory with
changes faster than the control clock is undersampled. The width stays constant.

### Recording frame

The origin is the lip centre. The axes follow the standing singer's right (+X), the
audience (+Y) and up (+Z). The origin stays at the lips during a change of pose. The
singer's forward axis pitches with chin extension minus forward lean plus recline.
The two capsules lie along X. At positive X the right channel's capsule is closer to
the midline. The first three dials give the **midpoint** between the capsules.

| JSON field | Range | Initial value |
|---|---|---|
| mic | boolean | false |
| micX, micY | −3 to 3 m | 0, 0.5 |
| micZ | −2 to 2 m | 0 |
| micWidth | 0 to 0.4 m | 0.17 |
| motion | 0 to 1 | 1 |
| lean, neck, pelvis | −20 to 30°, −30 to 30°, −15 to 15° | 0 |
| knees, arms, recline | 0 to 45°, 0 to 150°, 0 to 90° | 0 |
| toes, brace, atlas | 0 to 1 | 0.5 |
| mass | 0.6 to 1.6 | 1 |

For each capsule, the receiver delays the band-limited derivatives of the lip and nasal flows
and the residual distributed wall radiation separately. The latter uses the hyoid as a
point proxy. The reference nose and wall positions relative to the lips in (forward, up)
millimetres are (7.6, 26.5) and (−67.9, −27.5). They follow head size and pitch.
The radiation paths come after the airway solve. A receiver never feeds pressure into it.

Pressure varies as 0.5 m / distance. Distances below 10 cm saturate. Flight time uses
343 m/s and causal four-point Lagrange interpolation. Off axis, a broad gain change and
two shelves approximate mouth directivity. The 30° downward nasal axis, extension into
elevation and treatment of the skin as diffuse are modelling choices. No room reflections,
head-related transfer functions, microphone electronics or measured impulse responses are
in this stage. The gain limiter links both channels. At zero spacing both channels agree.
Mono clients receive the mean. The dry path stays mono and skips the spatial calculation.

A live edit takes about 10 ms. Small path-length changes move a delay tap. A jump of at
least 4 cm blends two paths to avoid an extreme pitch sweep. The last of several changes
during a transition waits for that transition to finish. Enabling the mic during playback
first fills its delay history. A new take starts with a silent past, including when the
host prepares a new body off the audio thread. The first sound from the new singer
travels the full distance. The previous output can fade out over the first 3 ms.

## Change one part at a time

Open **Stage → Parts**. Search for `FJ3131` (diaphragm) or `left lung`. Choose a part and
move the mass slider while singing. **Changed** filters the list to the edits. Use the
JSON buttons to keep a combination for later. Each file replaces the whole set of edits.
For example, save this as `parts.json` to change two of the 2,134 parts.

```json
{ "bodyMass": { "FJ3131": 1.4, "left_lung": 0.85 } }
```

```sh
cargo run --release -p chimera-cli -- render notes note.json changed --body-mass parts.json --motion changed.csv
```

Alternatively put the same `bodyMass` property directly in the note file and omit
`--body-mass`. Use exact IDs from [parts.tsv](../tools/anatomy/parts.tsv) and factors
between 0.5 and 1.5 inclusive. Omitted IDs keep their usual mass. An absent part at an
atlas endpoint stays absent. Use `{"bodyMass":{}}` to restore the reference.

Each edit adds or removes mass at its measured location in both reference bodies.
The parallel-axis theorem gives the new inertia about the shifted link centre. Total
body mass changes too. If a part belongs to a moving group, the same edit changes
the group's inertia relative to its support. Geometry, attachment, spring stiffness,
damping ratio and muscle force limits stay fixed. At the same posture the natural
frequency varies with the inverse square root of the group's mass. A heavier great
toe and pressing harder on that toe are separate experiments. The vocalis entries
contribute to neck load. The tissue solver has its own effective vibrating mass,
which cannot be inferred from the weight of a whole muscle.

Try the note above with just the indicated parts at 1.2 times their mass. Subtract
the reference column `pressure_delta_cmH2O` from the corresponding edited column
at each of the 169 frames and take the largest absolute value.

| Edited parts | Change in the model's body contribution (cm H₂O) |
|---|---:|
| Both great toe tips (FJ3182, FJ3192) | 0.00000091 |
| Both gluteus maximus muscles (FJ1418, FJ1418M) | 0.00062 |
| Left lung (left_lung) | 0.00218 |
| Diaphragm (FJ3131) | 0.02032 |
| Liver (all five entries of the liver group) | 0.02762 |

These are sensitivity checks in one pose. They do not establish the effect of training
or the audibility of any of the edits. With Coupling at zero, the support readings
still change but these edits leave the audio unchanged.

## From posture to pressure

The **mechanical** path requires Tissue, Natural, Lungs, positive source pressure and
nonzero Coupling. Setting Coupling to zero removes the extra loads while retaining the
two original breathing walls. Neck and torso angles can still aim the voice at the mic.
See [the sung attack](sung-attack.md) for the additional preparation of supported notes.

1. **Pose.** Twelve bilateral sagittal links represent the foot, toes, lower leg, thigh,
   pelvis, lumbar region, thorax, neck, head, upper arm, forearm and hand. The angles are
   prescribed. Knee flexion is split between shank and thigh, arms have straight elbows,
   and left and right forces are summed. Link masses, centroids and moments of inertia
   are combined on a posture edit. No mesh is updated in the audio loop.
2. **Support.** Resolve weight along the tilted support and its normal. The back rest
   follows recline, independently of forward lean. Heel, ball and great toes share the
   remaining normal force. Toe support is limited by flexor force and lever arm. When
   balance requires help outside the support polygon the model reports an external couple.
   It does not simulate a fall. Loads at the ankle, hip and waist are referred to the
   plantar or dorsal flexors, gluteals and back extensors. A small fraction of estimated
   effort recruits the abdominal wall. This path is a hypothesis. No heel, toe or buttock
   control sets pitch or loudness directly.
3. **Breath.** The simulated airway supplies the change of air volume. In fractions of
   vital capacity let `V` be volume above relaxed expiration, `r` the rib share and `x`
   the exchange between chest and abdomen. The wall volumes are
   `R = r V + x` and `A = (1 − r) V − x`. The 0.35 reference **lung level** and 0.35 default
   **abdominal fraction** are separate. Neither is an estimate of the mass below the lungs.
4. **Travel.** At the reference size the effective rib area is 0.20816 m² and the diaphragm
   footprint is 0.03683 m². The mean cranial displacement of the dome is `−A VC / S_d + lift`.
   The front and back differ by a curvature coordinate, with opposite half displacements.
   Rib expansion is `(R VC + lift S_d) / S_r`. At prescribed air volume the swept volumes
   cancel even as reclining unloads the viscera. This approximates a change in posture at
   fixed volume. It does not predict a patient's resting lung volume. The moving trachea
   pulls on a spring suspension for the hyoid and larynx, also affected by head extension.
   Height is referred to the start of the respiratory model, retained through a bypass.
5. **Moving tissue.** The 42 named groups in [atlas.rs](../crates/chimera/src/voice/body/atlas.rs)
   are already part of the static mass. Their *relative* accelerations load the walls.
   For each group the attachment `b` is a weighted combination of rib travel, dome height,
   tilt and throat suspension. The group moves according to
   `z'' = ω² (b − z) + 1.6 ω (b' − z')`. The reaction is `−m z''`.
   At each 64-output-frame control step, backward Euler eliminates those velocities, then
   a symmetric three-variable system solves wall exchange, tilt and suspension together.
   Recover each velocity once from the result. The force on the rib wall enters the existing
   respiratory pressure balance. No separate transdiaphragmatic pressure is added.
6. **Voice.** The airway receives pressure after the existing support, onset, gate and
   smoothing controls. The previous complete mechanical update supplies additional larynx
   height to the next articulator step. A shift can meet the ordinary travel limit.
   The neck and vocal tract remain distinct from the mouth-relative microphone.

The lift scale uses 1 mL/Pa compliance with a passive support factor. The maximum preferred
front/back difference is 6 reference mm. Transfer fractions, muscle recruitment, moment arms,
time scales, damping and the 4% transmission of dome travel to the throat are modelling
assumptions. Some postures change the sound very little. For example in the test pose with
arms at 90° and lean at 6°, removing toe support changed the computed pressure by about
0.0021 cm H₂O. This measures model sensitivity. Audibility is untested.

### Reading the mechanics

`--motion` writes a CSV at 20 ms intervals from frame zero through the last whole interval.
The first two columns are sample count and elapsed seconds. The eight Stage readings follow.

| Reading | Meaning |
|---|---|
| cop_forward_m | Centre of pressure forward of the ankle |
| rib_expansion_m | Outward movement relative to upright relaxed volume |
| diaphragm_anterior_m, diaphragm_posterior_m | Front and back, positive toward the head |
| abdomen_m | Mass-weighted cranial displacement of the mobile abdominal groups |
| transmitted_height_cm | Body contribution before source blending and articulator limits |
| pressure_delta_cmH2O | Smoothed pressure difference at the same volume history, before gating |
| hallux_n | Normal force on the two great toes combined |

The next eight columns give static support, including the external moment in N m and the
estimated effort fraction. Each of 42 groups then has displacement (m), velocity (m/s)
and mass (kg). Motion is along its local axis. Static loads may be present while the
dynamic readings are zero. At an atlas endpoint a group with zero mass has zero reported
motion. The trace, articulation and telemetry observers share the audio clock.

## Reproducing the throat targets

Mainka and colleagues published paired measurements during speech-like and sung vowels
in 13 male singing students. Use the same participant and vowel in both conditions.
In the [supplementary table](https://journals.plos.org/plosone/article/file?type=supplementary&id=10.1371/journal.pone.0132241.s001),
subtract LH in speech-like phonation from LH in singing. Divide HPA in singing by HPA in
speech-like phonation. Average those individual changes equally across /a e i o u/.

| Button | Reference change in height | Mean area ratio | Width dial on the male template |
|---|---:|---:|---:|
| Lower, all 65 pairs | −7.834 mm | 1.21868 | 1.26666 |
| Higher, singer 12 | +7.8 mm | 1.01928 | 0.99195 |

The five changes for singer 12 are +8, +8, −1, +8 and +16 mm. Just /o/ and /u/ average
+12 mm, which would overstate the five-vowel change. The higher example is one subject.
A higher larynx can coexist with a similar hypopharyngeal cross section.

The reference plane in the model is the exit of the epilarynx. Sample 9.765 reference mm
along the centreline from there, interpolating the section grid. After changing height,
evaluate the mean of the five area ratios at the narrow and wide travel stops. At a given
height the lateral multiplier, including its spatial taper and interpolation, is affine
in the width dial. Invert this relation and clamp to the stops. The panel shows what
the chosen voice can reach after scaling and clamping. In a separate check against
each of the 65 individual pairs, only 30 heights and 20 complete pairs could be reproduced
from neutral on the male template. The larger, sometimes opposite adjustments remain
outside the controls. The panel compares two means. It does not recover an individual's
airway, predict timbre or force a singer to adopt either posture.

The probe uses five static calibrated vowel targets. During performance, gesture blending,
contact, jaw, tongue, Ring, body motion and smoothing still operate. In particular the
jaw and lip controls stay independent. In the separate dynamic MRI dataset a reanalysis
of likely note boundaries supports a correlation around 0.633 for the reported group of
notes. A correlation does not supply a mechanical transmission ratio.

## Respond to a change in loudness

Use **Stage → Throat → Vowel dynamics** with Tissue and Natural on. Choose a
reference, turn **Opening response** up and sing a held /a/. Compare **Breath**
at 6.5, 9 and 12 cm H₂O. Changing Breath edits the voice. The choice of reference
and the response amount last for this session. Changing a reference leaves pitch
range, body and vocal fold properties alone. The Throat Undo button also restores
the original pressure and response.

In a notes file, add the two properties below at the top level. The response
ranges from 0 (the normal movement) to 1. The pressure goes inside `source`.

```json
{
  "lyrics": "a", "lang": "es", "notes": [[60, 1]], "bpm": 60,
  "voice": "mezzo", "preset": "solo", "vibrato": 0,
  "vowelDynamics": 1, "vowelProfile": "mezzo",
  "source": { "pressure": 12, "natural": 1, "tissue": 1, "lungs": 1, "lungSupport": 0.85 },
  "stage": { "recline": 90 }
}
```

### From measurements to motion

Echternach et al. recorded /a/ at three loudness levels in 12 classical singers
lying down. For each pitch and voice class, take the difference of the means
in Fig. 5. The values below are changes in mm from the middle condition (mf).
**Positive** means further open for lips and jaw, lower for the larynx.
The mean weights the 26 pitch and class pairs equally (eight soprano and six
in each other group). The soft condition can shift in either direction.

| `vowelProfile` | Lips pp | Lips ff | Jaw pp | Jaw ff | Larynx pp | Larynx ff |
|---|---:|---:|---:|---:|---:|---:|
| mean (default) | −1.55 | 6.85 | −0.44 | 3.64 | −0.69 | 5.30 |
| soprano | −1.62 | 6.16 | −0.44 | 4.17 | −0.97 | 3.09 |
| mezzo | −4.95 | 8.81 | −5.41 | 5.39 | −5.41 | 5.20 |
| tenor | 0.96 | 4.53 | 1.77 | 2.10 | 3.13 | 8.78 |
| baritone | −0.55 | 8.14 | 2.32 | 2.72 | 0.58 | 4.88 |

Breath is a command. We assign the three pressure landmarks above to pp, mf
and ff, interpolate linearly on each side of mf and hold outside. The study
did not measure those pressures. We use the differences in a reference-size
head. Jaw opening in the engine is incisor travel, so only changes are
comparable with a jaw distance measured from a different landmark. The
existing jaw rotation carries the tongue. A sagittal pharynx width cannot
supply a change in cross-sectional area or tongue root position by itself.

The response blends into the normal forte adjustment on scored /a/, /a̠/
and /ɑ/ before the motion of the articulators. It follows the open vowel's
weight in a blend, yields to consonants and vanishes at lip closure. Natural
scales the movement. Tissue, pressure, body motion and vocal tract limits
remain active. The engine never assigns pitch or sample gain from this table.

### Accuracy and limits

Render the single note above at each level and pitch with `--artic`. Use the
corresponding voice for each class, with the major scale from A4 to A5 for
soprano, G3 to E4 for mezzo and baritone, and C4 to A4 for tenor. Use
separate notes with the same 0.3 s start and no vibrato. Average the central
600 ms of each second and scale the template coordinates to mm. Compare
ff minus pp at each pitch. The table gives the **mean absolute difference**
in mm over 26 pairs. The reference curves were built from these same means.

| Response | Lip opening | Jaw opening | Larynx descent |
|---|---:|---:|---:|
| Standard | 6.38 | 3.83 | 5.26 |
| 100%, mean | 3.57 | 3.94 | 2.46 |
| 100%, corresponding group | 2.24 | 1.48 | 1.74 |

We also checked how well the reference data alone predict another singer.
Average each sequence in the supplementary table over usable frames (6,918
frames in 36 sequences). Subtract pp from ff per person. Leave out all
three sequences of that person. Predict their change with the remaining
11 people or with the two others in their group. Mean absolute differences
for lip, jaw and larynx were 3.89, 4.32 and 4.15 mm with all 11, and 4.34,
2.53 and 5.56 mm within group. The order held after trimming six or twelve
frames at each end. The sequences are time-weighted and the group sizes
are small. The reference choice stays manual. Neither check measures how
human the result sounds.

## How the body is reduced

From the repository root, with Python 3.11 or later and NumPy, use the two source files
identified below. The audit file is optional. It contains the assigned mass, centroid and
sagittal variance per item and reference column. Keep the large original files outside git.

```sh
python3 tools/anatomy/reduce.py isa_BP3D_4.0_obj_99.zip gait2392_millard2012muscle.osim --check --audit mass.csv
cargo test -p chimera --lib voice::body
cargo test -p chimera --test whole_body --test recording_position
cargo test -p chimera-cli --test stage --test body_mass --test vowel_dynamics
bun run wasm
bun test tests/throat.test.ts tests/stage-controls.test.ts tests/stage-worklet.test.ts tests/body-mass.test.ts
```

The reducer checks the SHA-256 of both archives. Without `--check` it regenerates
`crates/chimera/src/voice/body/atlas.rs` and `tools/anatomy/parts.tsv`.
The table contains 2,103 distinct BodyParts3D IDs and 31 supplementary entries.
The smaller measurements from the additional atlases
are explicit inputs in the reducer. The check covers the reduction from these values,
not a fresh registration of those source meshes.

* [partition.txt](../tools/anatomy/partition.txt) accounts for all 2,234 IS-A mesh IDs.
  The bone pass uses 205 distinct meshes for 199 conventional bones plus four sesamoids.
  Three sternal pieces count as one bone. One duplicate hyoid is excluded. The coccyx and
  six auditory ossicles are subdivisions of the sacral and temporal budgets. Their shapes
  overlap those solids in the references. The resulting inventory covers the usual
  206 adult bones plus four sesamoids. A named bone need not have its own moving joint.
* 433 other parts map to organ, sensory and neural anatomy. Of the remaining 1,596
  parts, duplicate candidates are excluded as indicated by their paired IDs and one open
  surface (FJ3553) is excluded from volume integration. For closed shapes use signed
  tetrahedra, first moments and the second moment about the transverse axis. Divide the
  skin envelope by surface area. Register supplemental lungs at bronchial landmarks,
  the cord at the canal, and the pelvic and breast envelopes relative to the lungs.
  The thyroid uses a cricoid landmark. These are approximate registrations.
* Gait2392 supplies mass budgets. Selected organ masses including contents come from
  reference values, with shared budgets for paired organs and segments. Use geometric
  weights only to partition the remaining mass. Each endpoint totals 75.1646 kg before
  scaling. Atlas mix interpolates two mass distributions at equal overall mass. It
  can blend sex-specific organ budgets. It does not choose a singer's pitch range.
* The reference is adult. CHIMERA scales length with the voice's size, area with its
  square and mass with its cube times Body load. Scaling a voice down is an extrapolation,
  with no developmental validation. The model has no circulation, digestion, metabolism,
  neural control of individual muscles, left/right gait cycle or finite-element organs.
  Brain, spinal cord, eyes and much of the soft tissue move with their supporting link.
  Airway geometry and contact remain separate from these mass estimates.

## Sources and attribution

The software uses measured quantities and a new mechanical reduction. No mesh, OpenSim
executable, recording, MRI image or source model file ships in the engine.

* **BodyParts3D, © The Database Center for Life Science**, [CC BY 4.0](https://dbarchive.biosciencedbc.jp/en/bodyparts3d/lic.html).
  [Version 4.0, IS-A Tree OBJ 99](https://dbarchive.biosciencedbc.jp/data/bodyparts3d/LATEST/isa_BP3D_4.0_obj_99.zip).
  Converted units and axes, classified parts, measured volume, inertia, landmark distances,
  effective areas, lip and nose locations, ligament lengths and cartilage proximity.
  SHA-256 `ac7d9ab0b3d75b4c75445f0f39e3782f309bbb321d2191f449773107ae504793`.
* [Z-Anatomy, SkeletalSystem100.fbx](https://github.com/LluisV/Z-Anatomy/blob/6c7f9016bd5899ac8edafd31b9900c151df42ed6/Resources/Models/FBX/SkeletalSystem100.fbx),
  Lluís Vinent Juanico, Gauthier Kervyn and contributors,
  [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).
  Registered and integrated the coccyx and three mirrored pairs of ossicles. These
  supplemental measurements in `SUBDIVISIONS` and the corresponding seven entries
  in `parts.tsv` are shared under the same terms.
* [OpenSim Gait2392](https://opensimconfluence.atlassian.net/wiki/spaces/OpenSim/pages/53090607/Musculoskeletal%2BModels),
  S. L. Delp, J. P. Loan, M. G. Hoy, F. E. Zajac, E. L. Topp, J. M. Rosen,
  D. G. Thelen, F. C. Anderson and A. Seth, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
  Summed bilateral masses and selected maximal isometric forces from
  [gait2392_millard2012muscle.osim](https://raw.githubusercontent.com/opensim-org/opensim-models/master/Models/Gait2392_Simbody/gait2392_millard2012muscle.osim).
  Git blob `b9854def844c194cccacc30b5b74ecff91bf0e17`.
  SHA-256 `9c28e8043cde59bb1354342d6f3ce0ca6a0ea416f08695c0db5387e46a8d464c`.
* [ICRP Publication 110, Table 5.2](https://psec.uchicago.edu/Simulation/ICRP_P110.pdf#page=44)
  for selected reference masses. The redistribution into links and smaller groups is ours.
* [HuBMAP Human Reference Atlas, 3D Reference Objects](https://humanatlas.io/3d-reference-library),
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Kristen Browne and Heidi Schlehlein,
  except for the two mammary references credited to Heidi Schlehlein. Measured closed volumes,
  centres and second moments, combined lobes or segments, and re-registered coordinates.
  The breast mass uses a bulk envelope proxy. The female body supplied the vaginal wall.
  * Lung v1.4, [female](https://doi.org/10.48539/HBM994.HXJP.575) and [male](https://doi.org/10.48539/HBM532.KLZD.394).
  * Spinal cord v1.1, [female](https://doi.org/10.48539/HBM242.QQQB.777) and [male](https://doi.org/10.48539/HBM575.VDJW.494).
  * Female mammary gland v1.1, [left](https://doi.org/10.48539/HBM533.BNJL.834) and [right](https://doi.org/10.48539/HBM235.CHRK.259).
  * [Uterus v1.2](https://doi.org/10.48539/HBM627.VTKD.892).
  * Ovary v1.3, [left](https://doi.org/10.48539/HBM695.KCXS.294) and [right](https://doi.org/10.48539/HBM277.TVMB.676).
  * Fallopian tube v1.2, [left](https://doi.org/10.48539/HBM529.KBQT.896) and [right](https://doi.org/10.48539/HBM952.XJJV.857).
  * [United female v1.10](https://doi.org/10.48539/HBM637.DWBM.744).
* [Mainka et al. (2015), supporting table S1 and Fig. 2](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0132241),
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Recomputed paired differences
  and ratios and fitted the two static controls. [Echternach et al. (2016)](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0153792)
  is the separate dynamic MRI study of articulation and loudness. We digitized
  [Fig. 5](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0153792#pone-0153792-g005),
  computed within-pitch contrasts, averaged by group and checked transfer across
  singers with [S1 Table](https://doi.org/10.1371/journal.pone.0153792.s003),
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
* [Zhang (2016)](https://doi.org/10.1016/j.jvoice.2015.09.015) for the compliance scale.
  The 35% relaxed lung level instead uses the speech reference discussed by
  [Desjardins et al.](https://doi.org/10.1121/10.0005063).
  [Salomoni et al.](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0155084),
  [Traser et al.](https://www.frontiersin.org/journals/psychology/articles/10.3389/fpsyg.2022.844032/full)
  and [the posture study](https://www.nature.com/articles/s41598-021-02152-y)
  motivated the separate walls, dome motion and orientation dependence.
  [A pilot study of posture](https://pubmed.ncbi.nlm.nih.gov/36273960/) gives context
  for balance. It does not measure a transfer from toe force to the singing voice.
* [Monson et al. (2012)](https://pmc.ncbi.nlm.nih.gov/articles/PMC3407162/)
  for the broad frequency dependence of vocal directivity. The two shelves approximate that trend.
