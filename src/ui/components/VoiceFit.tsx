import { useLayoutEffect, useRef, useState } from "react";
import { fitVoice } from "../../song/fitClient.ts";
import { kanaVowels, type FitRetry, type VoiceBasis, type VoiceFit, type Vowel } from "../../song/voiceFit.ts";
import { hasKana, VOICE_TYPES } from "../../wasm/engine.ts";
import { FIT_DIALS, fittedMechanics, readVoiceSettings, voiceSettings, type VoiceSettings } from "../voiceSettings.ts";
import { useSing } from "../singing.ts";
import { useStore } from "../store.ts";
import { Chip } from "./Screen.tsx";
import "./VoiceFit.css";

const vowels = ["a", "i", "u", "e", "o"] as const;
const vowelLabel = (v: Vowel, kana: boolean) => kana ? kanaVowels[v] : v.toUpperCase();
const typeName = (id?: string) => VOICE_TYPES.find((t) => t.id === id)?.name ?? "None";
const labels = {
  female: "Female", child: "Child", size: "Size", throat: "Throat", folds: "Folds",
  sinuses: "Sinuses", thickness: "Thickness", tube: "Tube", fossa: "Fossa", take: "Take",
  low: "Lowest", high: "Highest", pressure: "Breath", tension: "Pressed", breathiness: "Breathy",
  brightness: "Bright", roughness: "Rough", fry: "Fry", cheeks: "Cheeks", growl: "Growl",
  upperMass: "Upper mass", foldCoupling: "Coupling", foldDamping: "Damping", restGap: "Rest gap", foldAsymmetry: "Asymmetry", abdomen: "Abdomen",
  larynxHeight: "Larynx height", pharynxWidth: "Pharynx width",
  falsetto: "Falsetto", strain: "Strain", raw: "Raw", inhale: "Inhale", onset: "Onset", chest: "Chest", tissue: "Tissue",
};
type Dial = keyof typeof labels;
function show(k: Dial, x: number) {
  if (k === "larynxHeight") return `${+(x * 10).toFixed(1)} mm`;
  if (k === "tissue") return x ? "On" : "Off";
  if (k === "take") return String(x);
  if (k === "low" || k === "high") return x ? String(x) : "Auto";
  if (k === "pressure") return `${+x.toFixed(2)} cmH₂O`;
  return `${+(x * 100).toFixed(2)}%`;
}
const values = ({ body, source, strain, raw, inhale }: VoiceSettings) => ({ ...body, ...source, strain, raw, inhale });

function basis(kana = false) {
  const { body, source, artic, tipFree, voiceType } = useStore.getState();
  const { style, natural, openness, support, posture, register, pitchAdapt, nasal, lungs, strain, raw, onset, chest, tissue, mechanics, inhale } = useSing.getState();
  const basis = { body, source: { ...source, ...mechanics }, artic, tipFree, style, natural, openness, support, posture, register, pitchAdapt, nasal, lungs, strain, raw, onset, chest, tissue } satisfies VoiceBasis;
  return { ...basis, inhale, kana, voiceType };
}

function saveVoice() {
  const link = document.createElement("a");
  link.download = "chimera-voice.json";
  link.href = "data:application/json;charset=utf-8," + encodeURIComponent(JSON.stringify(voiceSettings(basis()), null, 2));
  link.click();
}

interface Preview {
  start: ReturnType<typeof basis>;
  next: VoiceSettings;
  fit?: VoiceFit;
}

function Suggestion({ start, next, fit, retry }: Preview & { retry: () => void }) {
  const [applied, setApplied] = useState(false);
  const original = voiceSettings(start);
  const before = values(original), after = values(next);
  const changed = (Object.keys(labels) as Dial[]).filter((key) => before[key] !== after[key]);
  const typeChanged = original.voice !== next.voice;
  const hasChanges = typeChanged || changed.length > 0;
  const apply = () => {
    const s = useStore.getState();
    const { body, source, strain, raw, inhale, voice } = applied ? original : next;
    const { chest, onset, tissue, upperMass, foldCoupling, foldDamping, restGap, foldAsymmetry, abdomen, larynxHeight, pharynxWidth, ...tone } = source;
    // setBody resets Play's pitch. Never import it from the file or the vowels.
    s.setBody(applied ? start.body : body);
    s.setSource({ ...tone, f0: start.source.f0 });
    if (fit) {
      const dials = FIT_DIALS.filter(({ key }) => fit.dials.source[key] !== undefined);
      if (dials.length) useSing.setState(({ mechanics }) => ({ mechanics: fittedMechanics(mechanics, source, dials) }));
    } else {
      // Recall the base type for Speak without reapplying the preset over
      // the imported dials or changing the current singing style.
      useStore.setState({ voiceType: voice ?? "" });
      useSing.setState({ chest, onset, tissue, mechanics: { upperMass, foldCoupling, foldDamping, restGap, foldAsymmetry, abdomen, larynxHeight, pharynxWidth }, strain, raw, inhale });
    }
    setApplied(!applied);
  };
  return (
    <>
      {fit ? <p>{fit.pitches.map(({ vowel, hz }) => `${vowelLabel(vowel, start.kana)} ${hz.toFixed(1)} Hz`).join(" · ")}</p>
        : <p>Voice settings only. Your lyrics, tune and singing style stay as they are.</p>}
      {(fit || hasChanges) && <table>
        <thead><tr><th scope="col">{fit ? "Measure" : "Dial"}</th><th scope="col">Before</th><th scope="col">After</th></tr></thead>
        <tbody>
          {fit && <tr className="fit-distance"><th scope="row">RMS gap</th><td>{fit.before.toFixed(3)} dB</td><td>{fit.after.toFixed(3)} dB</td></tr>}
          {typeChanged && <tr><th scope="row">Voice type</th><td>{typeName(original.voice)}</td><td>{typeName(next.voice)}</td></tr>}
          {changed.map((key) => (
            <tr key={key}><th scope="row">{labels[key]}</th><td>{show(key, before[key])}</td><td>{show(key, after[key])}</td></tr>
          ))}
        </tbody>
      </table>}
      {fit && <p>A smaller RMS gap means the relative harmonic levels are closer. It does not measure identity.</p>}
      <p role="status">{applied ? "Applied. You can undo until you close this window."
        : hasChanges ? "Apply stops singing and cancels any recording."
        : fit ? "No closer setting found. Your voice is unchanged." : "Already using these voice settings."}</p>
      <div className="fit-actions">
        {applied ? <Chip toggle={false} onClick={saveVoice}>Save voice</Chip>
          : <Chip toggle={false} onClick={retry}>{fit ? "Try again" : "Back"}</Chip>}
        {hasChanges && <button className="primary" onClick={apply}>{applied ? "Undo" : "Apply"}</button>}
      </div>
    </>
  );
}

export function VoiceFitPanel() {
  const [kana, setKana] = useState(() => hasKana(useSing.getState().lyrics));
  const tissue = useSing((s) => s.tissue === 1);
  const [extra, setExtra] = useState<"none" | "tissue" | "shape">("none");
  const fry = useStore((s) => s.source.fry);
  const [files, setFiles] = useState<Partial<Record<Vowel, File>>>({});
  const [progress, setProgress] = useState<number | null>(null);
  const [error, setError] = useState("");
  const [preview, setPreview] = useState<Preview>();
  const load = useRef<HTMLInputElement>(null);
  const [loading, setLoading] = useState(false);
  const request = useRef<AbortController | null>(null);
  const retry = useRef<FitRetry>({});
  useLayoutEffect(() => () => {
    request.current?.abort();
    retry.current = {};
  }, []);
  // A hidden or replaced button can leave focus on the page, where Space starts a song.
  const busy = progress !== null;
  useLayoutEffect(() => {
    document.getElementById("voice-fit-title")?.focus();
  }, [busy, preview]);

  const cancel = () => {
    request.current?.abort();
    request.current = null;
    setProgress(null);
  };
  const choose = (v: Vowel, file?: File) => {
    if (request.current) cancel();
    retry.current = {};
    const next = { ...files };
    if (file) next[v] = file;
    else delete next[v];
    setFiles(next);
    setError("");
  };

  const loadVoice = async (file?: File) => {
    if (!file || loading || request.current) return;
    retry.current = {};
    setError("");
    setLoading(true);
    try {
      if (file.size > 65536) throw new Error();
      const next = readVoiceSettings(await file.text(), VOICE_TYPES);
      setPreview({ start: basis(), next });
    } catch {
      setError("Choose a complete CHIMERA voice JSON file up to 64 KiB.");
    } finally {
      setLoading(false);
    }
  };
  const run = async () => {
    if (request.current || loading) return;
    const controller = new AbortController();
    request.current = controller;
    const { signal } = controller;
    const start = basis(kana);
    setError("");
    setProgress(0);
    try {
      const fit = await fitVoice(start, files, signal, (fraction) => {
        if (!signal.aborted) setProgress(fraction);
      }, tissue && extra === "tissue", retry.current, tissue && extra === "shape");
      if (!signal.aborted) {
        const next = voiceSettings({ ...start, body: { ...start.body, ...fit.dials.body }, source: { ...start.source, ...fit.dials.source } });
        setPreview({ start, fit, next });
      }
    } catch (e) {
      if (!signal.aborted) {
        const message = e instanceof Error ? e.message : "Could not fit these vowels.";
        setError(kana ? message.replace(/^[AIUEO](?=:)/, (v) => kanaVowels[v.toLowerCase() as Vowel]) : message);
      }
    } finally {
      if (!signal.aborted) {
        request.current = null;
        setProgress(null);
      }
    }
  };

  return (
    <>
      <div hidden={busy || !!preview}>
        <p>Choose 1–5 clips from one singer, up to 8 MiB each. Try {kana ? "あ, い and う" : "A, I and U"} together. Hold one vowel per clip for 0.45–8 seconds at 80–600 Hz without accompaniment.</p>
        <p>Audio stays on this device and is discarded on close. Your voice stays unchanged until you apply.</p>
        {fry > 0 && <p>Fry is off during the pitch comparison. It stays on your voice.</p>}
        <div className="fit-options">
          <Chip on={kana} onClick={() => setKana(!kana)}>Japanese vowels</Chip>
          {tissue && <>
            <Chip on={extra === "tissue"} onClick={() => setExtra(extra === "tissue" ? "none" : "tissue")}>Fit 4 tissue dials</Chip>
            <Chip on={extra === "shape"} onClick={() => setExtra(extra === "shape" ? "none" : "shape")}>Fit throat shape</Chip>
          </>}
        </div>
        {tissue && <p>{extra === "shape" ? "Try larynx height (±2 mm) and lower pharynx width (±8 percentage points) together."
          : extra === "tissue" ? "Try upper mass, coupling, damping and rest gap."
          : "Optionally refine either tissue or throat shape."} Each option adds up to eight trials per vowel. Asymmetry and Abdomen stay fixed.</p>}
        {vowels.map((v) => (
          <form key={v} className="fit-file" onReset={(e) => {
            choose(v);
            e.currentTarget.querySelector("input")?.focus();
          }}>
            <label htmlFor={`fit-${v}`}>{vowelLabel(v, kana)}</label>
            <input type="file" id={`fit-${v}`} accept="audio/*" onChange={(e) => choose(v, e.target.files?.[0])} />
            {files[v] && <button className="chip" type="reset" aria-label={`Remove ${vowelLabel(v, kana)}`}>Clear</button>}
          </form>
        ))}
        {tissue && Object.keys(files).length === 1 && (
          <p>One vowel works. For a closer match across words, try three vowels from the same singer, such as {kana ? "あ, い and う" : "A, I and U"}.</p>
        )}
        {error && <p role="alert">{error}</p>}
        <div className="fit-actions">
          <button className="primary" disabled={loading || !vowels.some((v) => files[v])} onClick={run}>{error ? "Retry" : "Find settings"}</button>
        </div>
        <div className="fit-actions fit-settings">
          <span>Voice JSON</span>
          <input id="fit-settings" ref={load} type="file" hidden accept=".json,application/json" onChange={(e) => {
            void loadVoice(e.currentTarget.files?.[0]);
            e.currentTarget.value = "";
          }} />
          <Chip toggle={false} disabled={loading} onClick={() => load.current?.click()}>Load voice</Chip>
          <Chip toggle={false} onClick={saveVoice}>Save voice</Chip>
        </div>
      </div>
      {preview && <Suggestion {...preview} retry={() => setPreview(undefined)} />}
      {progress !== null && (
        <>
          <p role="status">Fitting vowels… <span aria-hidden="true">{Math.round(progress * 100)}%</span></p>
          <progress aria-label="Fitting vowels" value={progress} max={1} />
          <div className="fit-actions"><Chip toggle={false} onClick={cancel}>Cancel</Chip></div>
        </>
      )}
    </>
  );
}
