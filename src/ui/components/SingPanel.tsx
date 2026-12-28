import { lazy, Suspense, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { ARTIC_KEYS } from "../../wasm/engine.ts";
import type { TelemetryMessage } from "../../worklet/protocol.ts";
import { sameBody } from "../body.ts";
import { inPlugin } from "../../audio/pluginBridge.ts";
import { commitBuild, useStore } from "../store.ts";
import { useSing, playTune, stopSinging, soundingSyllable, sungNow, TUNES, ensureDictionary, METERS, STYLES } from "../singing.ts";
import { engine } from "../../audio/AudioEngine.ts";
import { canRecord, Clip } from "../../song/record.ts";
import { mouthWords } from "../mouthWords.ts";
import { V } from "../colors.ts";
import { Keys, MidiButton } from "./Keys.tsx";
import { ActionBar, PrimaryButton } from "./ActionBar.tsx";
import { Menu } from "./Controls.tsx";
import { PianoRoll } from "./PianoRoll.tsx";
import { SpectrumView } from "./SpectrumView.tsx";
import { Chip, Screen } from "./Screen.tsx";
import { LangPick } from "./LangPick.tsx";
import { EncoderPages } from "./Encoder.tsx";
import { noteName, VoiceScreen, VoiceTypeMenu } from "./VoiceControls.tsx";
import type { InfoFn } from "./AnatomyView.tsx";

const StageDialog = lazy(() => import("./StageDialog.tsx"));

const STYLE_NAMES: Record<string, string> = { speech: "Original", kayo: "Kayō" };
const STYLE_OPTIONS = STYLES.map((id) => ({ value: id, label: STYLE_NAMES[id] ?? id[0].toUpperCase() + id.slice(1) }));

// The style moves the tube above the folds. The dial shows its resting
// position, while the face and spectrum show the current narrowing.
const EPILARYNX = ARTIC_KEYS.indexOf("epilarynx");
function ringOn(tele: TelemetryMessage | null): boolean {
  return (tele?.t.artic[EPILARYNX] ?? useStore.getState().artic.epilarynx) >= 0.8;
}

function currentRing(): boolean {
  const tele = engine.latest;
  return ringOn(tele && sameBody(tele.body, useStore.getState().body) ? tele : null);
}

// Only a threshold crossing should render the panel again.
function subscribeRing(notify: () => void) {
  const off = engine.onTelemetry(notify);
  const unsubscribe = useStore.subscribe((s, prev) => {
    if (s.body !== prev.body || s.artic.epilarynx !== prev.artic.epilarynx) notify();
  });
  return () => { off(); unsubscribe(); };
}

/** the syllable being sung now: the tune's, or the one the held key is singing */
function syllableNow(): string | null {
  const s = useSing.getState();
  if (s.playing) return s.syllables[s.at]?.text ?? null;
  return soundingSyllable();
}

/** the syllable being sung, at the mouth */
export const singWords = mouthWords(sungNow, V.green);

/** Sing mode's lines over the face: the note, the syllable, the ring */
export const singInfo: InfoFn = (_m, _f, tele) => {
  const out: string[] = [];
  // The meter decays briefly after the last measured tissue period.
  if (tele && tele.t.voicing > 0.3 && tele.t.f0 > 0) out.push(`Note ${noteName(tele.t.f0)} ${tele.t.f0.toFixed(0)} Hz`);
  const syl = syllableNow();
  if (syl) out.push(`Syllable ${syl}`);
  if (tele && !inPlugin && useSing.getState().lungs > 0) out.push(`Air ${Math.round(tele.t.lungVolume * 100)}%`);
  out.push(ringOn(tele) ? "Ring on" : "Ring off");
  return out;
};

function Lyrics() {
  const lyrics = useSing((s) => s.lyrics);
  const lang = useSing((s) => s.lang);
  const syllables = useSing((s) => s.syllables);
  const cursor = useSing((s) => s.cursor);
  const demo = useSing((s) => s.playing);
  const sungAt = useSing((s) => s.at);
  const setLyrics = useSing((s) => s.setLyrics);
  const setCursor = useSing((s) => s.setCursor);
  const at = demo ? sungAt : -1;
  const done = demo ? sungAt : cursor;
  return (
    <div className="lyrics">
      <textarea
        value={lyrics}
        onChange={(e) => setLyrics(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
        rows={Math.min(4, lyrics.split("\n").length)}
        lang={lang}
        aria-label="Lyrics to sing"
        placeholder="Type the words to sing"
        title="Sing sings these words to the tune, a line to each of its phrases. Each key sings the next syllable; hold a key while you press the next one to sing legato. A lone “-” between words holds a vowel over several notes; hyphens split a word your way (“ti-ger”)."
      />
      <div className="syllables" role="group" aria-label="Syllables. Each note sings the marked one; choose another to start there.">
        {syllables.map((s, i) => (
          <span key={i} className={`syl-wrap${s.wordEnd ? " word-end" : ""}`}>
            <button
              className={`syl${!demo && i === cursor ? " next" : ""}${i === at ? " now" : ""}${i < done ? " sung" : ""}${s.melisma ? " held" : ""}`}
              onClick={() => setCursor(i)}
              aria-current={!demo && i === cursor ? "step" : undefined}
              title={s.melisma ? "Held vowel: carries the previous syllable onto this note" : `Sing from “${s.text}”`}
            >
              {s.text}
            </button>
            {s.phraseEnd && (
              <span className="breath-mark" aria-label="breath">
                ’
              </span>
            )}
          </span>
        ))}
        {!syllables.length && <span className="dim">No words: the keys sing “ah”.</span>}
        <Chip toggle={false} className="from-start" onClick={() => setCursor(0)} disabled={cursor === 0 && !demo}>
          From the start
        </Chip>
      </div>
    </div>
  );
}

/** The language Latin-script words are read in, in Sing and Speak (other scripts are read by their own). */
function LyricsLang() {
  const lang = useSing((s) => s.lang);
  const setLang = useSing((s) => s.setLang);
  const dialect = useSing((s) => s.dialect);
  const setDialect = useSing((s) => s.setDialect);
  return <LangPick value={lang} onChange={setLang} dialect={dialect} onDialectChange={setDialect} />;
}

function SongControls() {
  const source = useStore((s) => s.source);
  const setSource = useStore((s) => s.setSource);
  const epilarynx = useStore((s) => s.artic.epilarynx);
  const setArtic = useStore((s) => s.setArtic);
  const vibrato = useSing((s) => s.vibrato);
  const setVibrato = useSing((s) => s.setVibrato);
  const tempo = useSing((s) => s.tempo);
  const setTempo = useSing((s) => s.setTempo);
  const key = useSing((s) => s.key);
  const setKey = useSing((s) => s.setKey);
  const support = useSing((s) => s.support);
  const setSupport = useSing((s) => s.setSupport);
  const openness = useSing((s) => s.openness);
  const setOpenness = useSing((s) => s.setOpenness);
  const accent = useSing((s) => s.accent);
  const setAccent = useSing((s) => s.setAccent);
  const meter = useSing((s) => s.meter);
  const setMeter = useSing((s) => s.setMeter);
  const natural = useSing((s) => s.natural);
  const setNatural = useSing((s) => s.setNatural);
  const posture = useSing((s) => s.posture);
  const setPosture = useSing((s) => s.setPosture);
  const nasal = useSing((s) => s.nasal);
  const setNasal = useSing((s) => s.setNasal);
  const register = useSing((s) => s.register);
  const setRegister = useSing((s) => s.setRegister);
  const pitchAdapt = useSing((s) => s.pitchAdapt);
  const setPitchAdapt = useSing((s) => s.setPitchAdapt);
  const lungs = useSing((s) => s.lungs);
  const setLungs = useSing((s) => s.setLungs);
  const catchBreath = useSing((s) => s.catchBreath);
  const setCatchBreath = useSing((s) => s.setCatchBreath);
  const kobushi = useSing((s) => s.kobushi);
  const setKobushi = useSing((s) => s.setKobushi);
  const shakuri = useSing((s) => s.shakuri);
  const setShakuri = useSing((s) => s.setShakuri);
  const fall = useSing((s) => s.fall);
  const setFall = useSing((s) => s.setFall);
  const vibratoLate = useSing((s) => s.vibratoLate);
  const setVibratoLate = useSing((s) => s.setVibratoLate);
  const vibratoPulse = useSing((s) => s.vibratoPulse);
  const setVibratoPulse = useSing((s) => s.setVibratoPulse);
  const vibratoShape = useSing((s) => s.vibratoShape);
  const setVibratoShape = useSing((s) => s.setVibratoShape);
  const percent = (v: number) => ({ value: String(Math.round(v * 100)), unit: "%" });
  const bright = { label: "Bright", value: source.brightness, min: 0, max: 1, onChange: (v: number) => setSource({ brightness: v }), format: percent };
  return (
    <EncoderPages
      label="Song voice"
      pages={[
        {
          name: "Song",
          encoders: [
            { label: "Vibrato", value: vibrato, min: 0, max: 80, step: 1, onChange: (v) => setVibrato(Math.round(v)), format: (v) => ({ value: String(Math.round(v)), unit: "cents" }) },
            { label: "Rate", value: source.vibratoRate, min: 3.5, max: 7.5, onChange: (v) => setSource({ vibratoRate: v }), format: (v) => ({ value: v.toFixed(1), unit: "Hz" }) },
            { label: "Breathy", value: source.breathiness, min: 0, max: 1, onChange: (v) => setSource({ breathiness: v }), format: (v) => ({ value: String(Math.round(v * 100)), unit: "%" }) },
            // the singer's ring narrows the tube just above the folds, adding the bright band near 3 kHz
            { label: "Ring", value: epilarynx, min: 0, max: 1, onChange: (v) => setArtic({ epilarynx: v }), format: (v) => ({ value: String(Math.round(v * 100)), unit: "%" }) },
          ],
        },
        // Six full pages keep the tabs on one line on desktop. The plugin has only Song and Tone.
        ...(inPlugin
          ? [{ name: "Tone", encoders: [bright] }]
          : [
              {
                name: "Singer",
                encoders: [
                  { label: "Support", value: support, min: 0, max: 1, onChange: setSupport, format: percent },
                  { label: "Open", value: openness, min: 0, max: 1, onChange: setOpenness, format: percent },
                  // finite air: the singer runs down and must breathe (0 is endless); the planner cuts a phrase's last note short for it
                  { label: "Lungs", value: lungs, min: 0, max: 1, onChange: setLungs, format: percent },
                  { label: "Catch", value: catchBreath, min: 0, max: 1, onChange: setCatchBreath, format: percent },
                ],
              },
              {
                name: "Style",
                encoders: [
                  { label: "Natural", value: natural, min: 0, max: 1, onChange: setNatural, format: percent },
                  { label: "Posture", value: posture, min: 0, max: 1, onChange: setPosture, format: percent },
                  { label: "Nasal", value: nasal, min: 0, max: 1, onChange: setNasal, format: percent },
                  bright,
                ],
              },
              {
                name: "Range",
                encoders: [
                  // the voice's chest-to-head change through the passaggio, and the vowel's shape following the pitch
                  { label: "Register", value: register, min: 0, max: 1, onChange: setRegister, format: percent },
                  { label: "Adapt", value: pitchAdapt, min: 0, max: 1, onChange: setPitchAdapt, format: percent },
                  // the body's part in the vibrato (breath and fold tension move with the wave), and the style's vibrato character
                  { label: "Vib pulse", value: vibratoPulse, min: 0, max: 1, onChange: setVibratoPulse, format: percent },
                  { label: "Vib shape", value: vibratoShape, min: 0, max: 1, onChange: setVibratoShape, format: percent },
                ],
              },
              {
                name: "Ornament",
                encoders: [
                  // pitch ornaments the planner adds by itself, where they belong and once a phrase (a style brings its own amounts)
                  { label: "Kobushi", value: kobushi, min: 0, max: 1, onChange: setKobushi, format: percent },
                  { label: "Shakuri", value: shakuri, min: 0, max: 1, onChange: setShakuri, format: percent },
                  { label: "Fall", value: fall, min: 0, max: 1, onChange: setFall, format: percent },
                  { label: "Late vib", value: vibratoLate, min: 0, max: 1, onChange: setVibratoLate, format: percent },
                ],
              },
              {
                name: "Tune",
                encoders: [
                  { label: "Tempo", value: tempo, min: 0.5, max: 1.5, step: 0.05, onChange: (v: number) => setTempo(Math.round(v * 20) / 20), format: (v: number) => ({ value: String(Math.round(v * 100)), unit: "%" }) },
                  { label: "Key", value: key, min: -12, max: 12, step: 1, onChange: (v: number) => setKey(Math.round(v)), format: (v: number) => ({ value: (v > 0.5 ? "+" : "") + String(Math.round(v)), unit: "semitones" }) },
                  { label: "Accent", value: accent, min: 0, max: 1, onChange: setAccent, format: percent },
                  // stepped by index into METERS: Off, 2, 3, 4, 6
                  { label: "Meter", value: METERS.indexOf(meter), min: 0, max: METERS.length - 1, step: 1, onChange: (v: number) => setMeter(METERS[Math.round(v)]), format: (v: number) => (METERS[Math.round(v)] ? { value: String(METERS[Math.round(v)]), unit: "beats" } : { value: "Off", unit: "" }) },
                ],
              },
            ]),
      ]}
    />
  );
}

/**
 * Sing's main button: sing the lyrics to the chosen tune, or stop. A song getting ready (audio
 * starting, the dictionary loading) counts as playing: Stop cancels it, and choosing another tune
 * replaces it. Record video sings it again into a clip of the face screen (Share and Save once it's done).
 */
function SingActions(props: { closeStage?: () => void }) {
  const start = useStore((s) => s.start);
  const playing = useSing((s) => s.playing);
  const tune = useSing((s) => s.tune);
  const setTune = useSing((s) => s.setTune);
  const style = useSing((s) => s.style);
  const setStyle = useSing((s) => s.setStyle);
  const [pending, setPending] = useState(false);
  const [recording, setRecording] = useState(false);
  const [clip, setClip] = useState<{ file: File; url: string } | null>(null);
  /** bumped by every start and stop: a start still waiting no longer counts */
  const request = useRef(0);
  /** bumped by every Record video: a clip still being finished for an earlier one isn't offered */
  const take = useRef(0);
  /** the clip recording now, if any (one at a time) */
  const recorder = useRef<Clip | null>(null);
  // the audio must be running: if it failed to start, nothing is planned and the error shows
  const ready = async () => {
    await start();
    if (!useStore.getState().started) throw new Error("no audio");
  };
  const drop = () => {
    recorder.current?.cancel();
    recorder.current = null;
    setRecording(false);
  };
  // the clip's life is the tune's run: it starts as the tune is sent (never for a start that was
  // cancelled), is saved when it's sung to the end, and goes when it's stopped from anywhere
  const sing = (id: string, record = false) => {
    const n = ++request.current;
    const k = record ? ++take.current : take.current;
    drop();
    setPending(true);
    let mine: Clip | null = null;
    const hooks = !record
      ? {}
      : {
          onStart: () => {
            const face = () => document.querySelector<HTMLCanvasElement>(".screen.left canvas");
            const audio = engine.recordStream();
            if (n !== request.current || !face() || !audio) throw new Error("not recording");
            mine = recorder.current = new Clip(face, audio);
            setRecording(true);
            setClip(null);
          },
          onEnd: () => {
            const c = mine;
            if (!c || recorder.current !== c) return;
            recorder.current = null;
            setRecording(false);
            c.stop(`chimera-${id}`)
              .then((file) => take.current === k && setClip({ file, url: URL.createObjectURL(file) }))
              .catch((e) => console.warn("Record video:", e));
          },
          onStop: () => {
            if (mine && recorder.current === mine) drop();
          },
        };
    // a clip waits for the last sound (the song this one replaces) to die away, or it opens on its tail
    const go = record ? async () => (await ready(), await engine.quiet()) : ready;
    playTune(id, commitBuild(), go, hooks)
      .catch(() => {})
      .finally(() => request.current === n && setPending(false));
  };
  const stop = () => {
    request.current++; // the song getting ready, if any, no longer counts
    setPending(false);
    stopSinging(); // its run's onStop drops the clip
    drop();
  };
  useEffect(() => () => void (clip && URL.revokeObjectURL(clip.url)), [clip]);
  // leaving Sing: nothing still starting may begin a clip, and one recording goes
  useEffect(
    () => () => {
      request.current++;
      take.current++;
      recorder.current?.cancel();
      recorder.current = null;
    },
    [],
  );
  const press = () => (playing || pending ? stop() : sing(tune));
  const transport = <PrimaryButton label="Sing" playing={(!!playing || pending) && !recording} busy={recording ? "Recording…" : null} onClick={press} />;
  const share = clip && typeof navigator.canShare === "function" && navigator.canShare({ files: [clip.file] });
  return (
    <ActionBar label="Song" onSpace={press}>
      {transport}
      {props.closeStage && (
        <Suspense fallback={null}>
          <StageDialog close={props.closeStage}>{transport}</StageDialog>
        </Suspense>
      )}
      <Menu
        label="Tune"
        icon="note"
        value={tune}
        options={TUNES.map((t) => ({ value: t.id, label: t.name }))}
        onChange={(id) => {
          setTune(id);
          if ((playing || pending) && !recording) sing(id);
        }}
      />
      <VoiceTypeMenu
        onChange={() => {
          // another body stops the song: sing it again as this person
          if ((playing || pending) && !recording) sing(tune);
        }}
      />
      <Menu
        label="Singing style"
        value={style}
        options={STYLE_OPTIONS}
        onChange={(id) => {
          setStyle(id);
          // The score already scheduled has the previous singer's articulation and ornaments.
          if ((playing || pending) && !recording) sing(tune);
        }}
      />
      {canRecord() && (
        <Chip toggle={false} onClick={() => (recording ? stop() : sing(tune, true))} title="Sing it again and record the face into a video">
          {recording ? "Cancel" : "Record video"}
        </Chip>
      )}
      {clip && share && (
        <Chip toggle={false} tone="amber" onClick={() => void navigator.share({ files: [clip.file] }).catch(() => {})}>
          Share
        </Chip>
      )}
      {clip && (
        <a className="chip" href={clip.url} download={clip.file.name}>
          Save
        </a>
      )}
    </ActionBar>
  );
}

/** Sing mode's right column: the song button, the pitch roll, the lyrics, the spectrum with the ring, the song voice, the keys. */
export function SingRight() {
  // the pronouncing dictionary for the lyrics: here rather than on the mode switch, since the app
  // opens on Sing without one
  useEffect(ensureDictionary, []);
  const [stageOpen, setStageOpen] = useState(false);
  const ring = useSyncExternalStore(subscribeRing, currentRing);
  const next = useSing((s) => (s.playing ? null : (s.syllables[s.cursor]?.text ?? null)));
  return (
    <div className="right right-sing">
      {/* the plugin sings what the host plays: no tunes to sing or record */}
      {!inPlugin && <SingActions closeStage={stageOpen ? () => setStageOpen(false) : undefined} />}
      <Screen watch className="s-roll" title="Pitch">
        <PianoRoll />
      </Screen>
      <Screen className="s-lyrics" title="Lyrics" tools={inPlugin ? undefined : <LyricsLang />}>
        <Lyrics />
      </Screen>
      <Screen watch className="s-spec" title="Spectrum" sub={ring ? "Ring on" : ""}>
        <SpectrumView ring={ring} />
      </Screen>
      <VoiceScreen openStage={inPlugin ? undefined : () => setStageOpen(true)}>
        <SongControls />
      </VoiceScreen>
      <Screen className="s-keys" title="Keys" sub={next ? `Next: ${next}` : ""} tools={<MidiButton />}>
        <Keys />
      </Screen>
    </div>
  );
}
