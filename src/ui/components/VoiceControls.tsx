import { useRef, useState, type ReactNode } from "react";
import { inPlugin } from "../../audio/pluginBridge.ts";
import { VOICE_TYPES } from "../../wasm/engine.ts";
import { buildOf, rangeOf } from "../body.ts";
import { ABDOMEN, ASYMMETRY, FIT_MECHANICS, LARYNX_HEIGHT, PHARYNX_WIDTH, type MECHANICS } from "../voiceSettings.ts";
import { useSing } from "../singing.ts";
import { useStore } from "../store.ts";
import { Menu } from "./Controls.tsx";
import { Chip, Screen } from "./Screen.tsx";
import { EncoderPages, type EncoderPage } from "./Encoder.tsx";
import { FoldScope } from "./FoldScope.tsx";
import { BreathScope } from "./BreathScope.tsx";
import { TractScope } from "./TractScope.tsx";

const NOTE = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
export const noteName = (f: number) => {
  const m = Math.round(69 + 12 * Math.log2(f / 440));
  return `${NOTE[((m % 12) + 12) % 12]}${Math.floor(m / 12) - 1}`;
};

const pct = (v: number) => ({ value: String(Math.round(v * 100)), unit: "%" });
const cm = (v: number) => ({ value: v.toFixed(1), unit: "cm" });
const signedCm = (v: number) => ({ value: `${v >= 0 ? "+" : ""}${v.toFixed(1)}`, unit: "cm" });

/**
 * The person: their build (each dial rebuilds the voice when it rests) and what else than the plain
 * voice they can do with it.
 */
function PersonControls() {
  const s = useStore((st) => st.source);
  const setSource = useStore((st) => st.setSource);
  const build = buildOf(useStore((st) => st.body));
  const setBuild = useStore((st) => st.setBuild);
  const [low, high] = rangeOf(useStore((st) => st.body));
  const strain = useSing((st) => st.strain);
  const raw = useSing((st) => st.raw);
  const inhale = useSing((st) => st.inhale);
  const onset = useSing((st) => st.onset);
  const chest = useSing((st) => st.chest);
  const tissue = useSing((st) => st.tissue);
  const mechanics = useSing((st) => st.mechanics);
  const { setStrain, setRaw, setInhale, setOnset, setChest, setMechanic } = useSing.getState();
  const note = (midi: number) => ({ value: noteName(440 * 2 ** ((midi - 69) / 12)), unit: "" });
  const length = (label: string, key: "size" | "throat" | "folds" | "thickness" | "tube" | "fossa", min: number, max: number, help?: string) => ({ label, help, value: build[key], min, max, step: 0.01, onChange: (v: number) => setBuild({ [key]: Math.round(v * 100) / 100 }), format: pct });
  // a singer's alone: the other modes give the voice endless air and steady folds
  const singing = useStore((st) => st.mode === "sing");
  const living: EncoderPage[] = [
    {
      // the notes they sing with ease; moving both moves the change to head voice too. Strain is what the rest costs them
      name: "Range",
      encoders: [
        { label: "Lowest", value: low, min: 28, max: 84, step: 1, onChange: (v) => setBuild({ low: Math.round(v), high: Math.max(Math.round(high), Math.round(v) + 5) }), format: note },
        { label: "Highest", value: high, min: 33, max: 96, step: 1, onChange: (v) => setBuild({ high: Math.round(v), low: Math.min(Math.round(low), Math.round(v) - 5) }), format: note },
        { label: "Strain", value: strain, min: 0, max: 1, onChange: setStrain, format: pct },
      ],
    },
    {
      name: "Life",
      encoders: [
        { label: "Raw", value: raw, min: 0, max: 1, onChange: setRaw, format: pct },
        { label: "Inhale", value: inhale, min: 0, max: 1, onChange: setInhale, format: pct },
        { label: "Onset", help: "Start each phrase with air (−) or a firm attack (+).", value: onset, min: -1, max: 1, onChange: setOnset, format: pct },
        { label: "Chest", help: "Carry more chest voice into high notes when singing strongly.", value: chest, min: 0, max: 1, onChange: setChest, format: pct },
      ],
    },
  ];
  const pages: EncoderPage[] = [
    {
      name: "Build",
      encoders: [length("Size", "size", 0.8, 1.2), length("Throat", "throat", 0.8, 1.25), length("Folds", "folds", 0.6, 1.5), { label: "Sinuses", value: build.sinuses, min: 0, max: 1, step: 0.01, onChange: (v) => setBuild({ sinuses: Math.round(v * 100) / 100 }), format: pct }],
    },
    {
      name: "Colour",
      encoders: [
        { label: "Falsetto", value: s.falsetto, min: 0, max: 1, onChange: (v) => setSource({ falsetto: v }), format: pct },
        { label: "Growl", value: s.growl, min: 0, max: 1, onChange: (v) => setSource({ growl: v }), format: pct },
        { label: "Cheeks", value: s.cheeks, min: 0, max: 1, onChange: (v) => setSource({ cheeks: v }), format: pct },
        { label: "Pressed", value: s.tension, min: 0, max: 1, onChange: (v) => setSource({ tension: v }), format: pct },
      ],
    },
    ...(singing ? living : []),
    {
      name: "Anatomy",
      encoders: [
        length("Thickness", "thickness", 0.7, 1.3, "Thicker vocal folds stay closed longer in each cycle."),
        length("Tube", "tube", 0.85, 1.15, "Lengthen the tube above the folds to lower the singer’s ring."),
        length("Fossa", "fossa", 0.8, 1.2, "Deepen the two pockets beside the larynx to lower the dip in the upper harmonics."),
        { label: "Take", help: "Rebuild the same voice with a different pattern of breath and pitch variations.", value: build.take, min: 0, max: 99, step: 1, onChange: (v) => setBuild({ take: Math.round(v) }), format: (v) => ({ value: String(Math.round(v)), unit: "" }) },
      ],
    },
  ];
  if (singing) {
    const encoder = ({ key, ...dial }: typeof MECHANICS[number]) => ({
      ...dial, value: mechanics[key], step: 0.01, format: pct,
      onChange: (v: number) => setMechanic(key, Math.round(v * 100) / 100),
    });
    pages.push({
      name: "Shape",
      encoders: [
        { ...encoder(LARYNX_HEIGHT), format: (v) => ({ value: (v > 0 ? "+" : "") + (v * 10).toFixed(1), unit: "mm" }) },
        encoder(PHARYNX_WIDTH),
      ],
      readout: <TractScope />,
    });
    if (tissue) pages.push(
      { name: "Mechanics", encoders: FIT_MECHANICS.map(encoder) },
      { name: "Balance", encoders: [encoder(ASYMMETRY)], readout: <FoldScope /> },
      { name: "Ribs", encoders: [encoder(ABDOMEN)], readout: <BreathScope /> },
    );
  }
  return <EncoderPages label="Person" pages={pages} />;
}

function FitButton() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [Panel, setPanel] = useState<typeof import("./VoiceFit.tsx").VoiceFitPanel>();
  const [failed, setFailed] = useState(false);
  const open = async () => {
    dialog.current!.showModal();
    setFailed(false);
    try {
      const { VoiceFitPanel } = await import("./VoiceFit.tsx");
      if (dialog.current?.open) setPanel(() => VoiceFitPanel);
    } catch {
      setFailed(true);
    }
  };
  return (
    <>
      <Chip toggle={false} aria-haspopup="dialog" onClick={open} title="Fit this voice to recorded vowels">Fit</Chip>
      <dialog className="voice-fit" ref={dialog} aria-labelledby="voice-fit-title" onClose={() => setPanel(undefined)} onKeyDown={(e) => e.stopPropagation()}>
        <div className="fit-head">
          <h2 className="screen-title" id="voice-fit-title" tabIndex={-1}>Fit voice</h2>
          <Chip toggle={false} onClick={() => dialog.current?.close()}>Close</Chip>
        </div>
        {Panel ? <Panel /> : <p role="status">{failed ? "Could not load Fit. Close and try again." : "Loading…"}</p>}
      </dialog>
    </>
  );
}

/**
 * The Voice screen: a tab's own dials, or with Person on the dials of who is singing. Two sets,
 * because eight page tabs take a second line and push a wide, low window into scrolling. The plugin
 * has no parameters for the person, so it doesn't offer them.
 */
export function VoiceScreen(props: { children: ReactNode; openStage?: () => void }) {
  const [person, setPerson] = useState(false);
  const virtualMic = useStore(s => s.stage.mic);
  const singing = useStore((s) => s.mode === "sing");
  const tissue = useSing((s) => s.tissue === 1);
  const chip = (
    <>
      <Chip on={person} onClick={() => setPerson(!person)} title="Build, anatomy, take, register and expression">
        Person
      </Chip>
      {!person && props.openStage && (
        <Chip toggle={false} on={virtualMic} aria-haspopup="dialog" onClick={props.openStage}
          title={virtualMic ? "Virtual mic on. Adjust recording position and posture" : "Place the recording mic and adjust the singer’s stance"}>
          Stage
        </Chip>
      )}
      {person && singing && (
        <>
          <Chip on={tissue} onClick={() => useSing.getState().setTissue(!tissue)} title="Use breath pressure to drive the vibration of the vocal folds">
            Tissue
          </Chip>
          <FitButton />
        </>
      )}
    </>
  );
  return (
    <Screen className={person ? "s-voice s-person" : "s-voice"} title="Voice" tools={inPlugin ? undefined : chip}>
      {person ? <PersonControls /> : props.children}
    </Screen>
  );
}

const TYPE_OPTIONS = [{ value: "", label: "Voice type", disabled: true }, ...VOICE_TYPES.map((t) => ({ value: t.id, label: t.name }))];

/** Who sings or speaks: a voice type sets the body, the source and the style, all free to change after. */
export function VoiceTypeMenu(props: { onChange?: () => void }) {
  const value = useStore((s) => s.voiceType);
  const setVoiceType = useStore((s) => s.setVoiceType);
  if (inPlugin) return null;
  return (
    <Menu
      label="Voice type"
      value={value}
      options={TYPE_OPTIONS}
      onChange={(id) => {
        setVoiceType(id);
        props.onChange?.();
      }}
    />
  );
}

/**
 * Play mode's controls: the voice and the articulators without a handle, four at a time
 * (OP-1 style). Values live in the store as before.
 */
export function VoiceControls() {
  const s = useStore((st) => st.source);
  const setSource = useStore((st) => st.setSource);
  const a = useStore((st) => st.artic);
  const setArtic = useStore((st) => st.setArtic);
  const pages: EncoderPage[] = [
    {
      name: "Voice",
      encoders: [
        { label: "Pitch", value: s.f0, min: 40, max: 1100, log: true, onChange: (v) => setSource({ f0: v }), format: (v) => ({ value: v.toFixed(0), unit: `Hz ${noteName(v)}` }) },
        { label: "Breath", value: s.pressure, min: 2, max: 22, onChange: (v) => setSource({ pressure: v }), format: (v) => ({ value: v.toFixed(1), unit: "cmH₂O" }) },
        { label: "Pressed", value: s.tension, min: 0, max: 1, onChange: (v) => setSource({ tension: v }), format: pct },
        { label: "Vibrato", value: s.vibratoDepth, min: 0, max: 120, onChange: (v) => setSource({ vibratoDepth: v }), format: (v) => ({ value: v.toFixed(0), unit: "cents" }) },
      ],
    },
    {
      name: "Tone",
      encoders: [
        { label: "Bright", value: s.brightness, min: 0, max: 1, onChange: (v) => setSource({ brightness: v }), format: pct },
        { label: "Breathy", value: s.breathiness, min: 0, max: 1, onChange: (v) => setSource({ breathiness: v }), format: pct },
        { label: "Rough", value: s.roughness, min: 0, max: 1, onChange: (v) => setSource({ roughness: v }), format: pct },
        { label: "Fry", value: s.fry, min: 0, max: 1, onChange: (v) => setSource({ fry: v }), format: pct },
      ],
    },
    {
      name: "Pitch",
      encoders: [{ label: "Glide", value: s.glide, min: 0.005, max: 0.6, log: true, onChange: (v) => setSource({ glide: v }), format: (v) => ({ value: (v * 1000).toFixed(0), unit: "ms" }) }],
    },
    {
      name: "Mouth",
      encoders: [
        { label: "Rounding", value: 1 - a.lipWidth, min: 0, max: 1, onChange: (v) => setArtic({ lipWidth: 1 - v }), format: pct },
        { label: "Lips open", value: a.lipAp, min: -0.4, max: 2.4, onChange: (v) => setArtic({ lipAp: v }), format: cm },
        { label: "Protrude", value: a.lipProt, min: -0.2, max: 1.5, onChange: (v) => setArtic({ lipProt: v }), format: cm },
        { label: "Jaw", value: a.jaw, min: -0.1, max: 2.6, onChange: (v) => setArtic({ jaw: v }), format: cm },
      ],
    },
    {
      name: "Tongue",
      encoders: [
        { label: "Root", value: a.root, min: -1.0, max: 1.0, onChange: (v) => setArtic({ root: v }), format: signedCm },
        { label: "Tip curl", value: a.ttCurl, min: 0, max: 1, onChange: (v) => setArtic({ ttCurl: v }), format: pct },
        { label: "Lateral", value: a.lateral, min: 0, max: 1, onChange: (v) => setArtic({ lateral: v }), format: pct },
      ],
    },
    {
      name: "Throat",
      encoders: [
        { label: "Soft palate", value: a.velum, min: -0.25, max: 1.4, onChange: (v) => setArtic({ velum: v }), format: (v) => (v <= 0 ? { value: "Shut", unit: "" } : { value: v.toFixed(2), unit: "cm²" }) },
        { label: "Larynx", value: a.larynx, min: -1.6, max: 1.6, onChange: (v) => setArtic({ larynx: v }), format: signedCm },
        { label: "Twang", value: a.epilarynx, min: 0, max: 1, onChange: (v) => setArtic({ epilarynx: v }), format: pct },
        { label: "False folds", value: a.ventricular, min: 0, max: 1, onChange: (v) => setArtic({ ventricular: v }), format: pct },
      ],
    },
  ];
  return <EncoderPages label="Voice" pages={pages} />;
}
