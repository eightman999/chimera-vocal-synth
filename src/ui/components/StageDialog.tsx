import { lazy, Suspense, useEffect, useMemo, useRef, useState, type PointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { engine } from "../../audio/AudioEngine.ts";
import { STAGE_LIMITS, type Stage } from "../../wasm/stage.ts";
import { VOWEL_PROFILES } from "../../worklet/protocol.ts";
import { useSing } from "../singing.ts";
import { BODY_DIALS, MAP_SIZE, MIC_DIALS, PER_METRE, micAt, stageReset } from "../stage.ts";
import { useStore } from "../store.ts";
import { REFERENCES, throatPose, type Throat } from "../throat.ts";
import { useModel } from "../useModel.ts";
import { Chip } from "./Screen.tsx";
import "./StageDialog.css";

const BodyMassPanel = lazy(() => import("./BodyMassPanel.tsx").catch(() => ({
  default: () => <p role="alert">Could not load the parts table. Reload the page to retry.</p>,
})));

function StageDial({ dial }: { dial: (typeof MIC_DIALS)[number] }) {
  const [key, label, unit] = dial;
  const scale = unit === "%" ? 100 : 1;
  const digits = unit === "m" ? 2 : 0;
  const [min, max] = STAGE_LIMITS[key].map(n => n * scale);
  const value = (useStore(s => s.stage[key]) * scale).toFixed(digits);
  const setStage = useStore(s => s.setStage);
  return <StageInput id={"stage-" + key} label={label} unit={unit} digits={digits}
    min={min} max={max} value={value} apply={n => setStage({ [key]: n / scale })} />;
}

function StageInput({ id, label, unit, digits, min, max, value, apply }: {
  id: string; label: string; unit: string; digits: number; min: number; max: number;
  value: string; apply: (n: number) => void;
}) {
  const step = 10 ** -digits;
  // Keep a partial sign or decimal point in the editor. Valid edits are audible immediately.
  const [draft, edit] = useState<string | null>(null);
  const change = (n: number) => {
    if (!Number.isFinite(n)) return;
    const next = Math.max(min, Math.min(max, Number(n.toFixed(digits))));
    if (next !== Number(value)) apply(next);
  };
  return (
    <div className="stage-dial">
      <label htmlFor={id}>{label}</label>
      <input type="range" id={id} min={min} max={max} step={step} value={value}
        aria-valuetext={value + unit} onChange={e => change(e.target.valueAsNumber)} />
      <input type="number" aria-label={unit ? label + " (" + unit + ")" : label} min={min} max={max} step={step}
        value={draft ?? value}
        onChange={e => {
          edit(e.target.value);
          if (e.target.validity.valid) change(e.target.valueAsNumber);
        }}
        onBlur={e => {
          change(e.target.valueAsNumber);
          edit(null);
        }}
        onKeyDown={e => { if (e.key === "Enter") e.currentTarget.blur(); }} />
      <span>{unit}</span>
    </div>
  );
}

/** A pointer shortcut for the same two keyboard-accessible sliders. */
function MicMap({ stage }: { stage: Stage }) {
  const { micX, micY, micWidth } = stage;
  const setStage = useStore(s => s.setStage);
  const move = (e: PointerEvent<SVGSVGElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const r = e.currentTarget.getBoundingClientRect();
    setStage(micAt((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height));
  };
  const half = MAP_SIZE / 2;
  const width = micWidth * PER_METRE / 2;
  const x = micX * PER_METRE, y = -micY * PER_METRE;
  return (
    <svg className="stage-map" role="img" aria-label="Mic position from above. Drag, or use the Right and Front sliders."
      viewBox={`-${half} -${half} ${MAP_SIZE} ${MAP_SIZE}`}
      onPointerDown={e => {
        if (e.button !== 0 || !e.isPrimary) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        move(e);
      }} onPointerMove={move}>
      <g fill="none" stroke="var(--blue-dim)">
        {[1, 2, 3].map(i => <circle key={i} r={i * PER_METRE} />)}
        <path d="M-102 0H102 M0-102V102" />
      </g>
      <g fill="var(--label)" fontSize="15" textAnchor="middle">
        <text y="-111">FRONT</text><text y="123">BACK</text>
        <text x="-120" y="5">L</text><text x="120" y="5">R</text>
      </g>
      <path d="M-17 17 Q0 10 17 17 M-5 6 L0 0 5 6" stroke="var(--blue)" strokeWidth="2" fill="none" />
      <circle r="3" fill="var(--blue)" />
      <line x2={x} y2={y} stroke="var(--amber)" strokeDasharray="3 3" />
      <g transform={`translate(${x},${y})`} stroke="var(--amber)">
        <circle r="8" fill="none" />
        <line x1={-width} x2={width} strokeWidth="2" />
        <circle cx={-width} r="2.5" fill="var(--amber)" />
        <circle cx={width} r="2.5" fill="var(--amber)" />
      </g>
    </svg>
  );
}

function Microphone() {
  const stage = useStore(s => s.stage);
  const setStage = useStore(s => s.setStage);
  const distance = Math.hypot(stage.micX, stage.micY, stage.micZ);
  return (
    <>
      <div className="stage-row">
        <Chip on={stage.mic} onClick={() => setStage({ mic: !stage.mic })}>Virtual mic {stage.mic ? "on" : "off"}</Chip>
        <span>{distance.toFixed(2)} m from mouth</span>
      </div>
      <div className="stage-columns">
        <div>
          <MicMap stage={stage} />
          <p>Drag the amber mic. Each ring is 1 m.</p>
        </div>
        <div>
          <p>From the singer’s mouth. Negative values move left, behind or below.</p>
          {MIC_DIALS.map(dial => <StageDial key={dial[0]} dial={dial} />)}
          <p>Zero spacing gives mono. {stage.mic ? "The mic feeds playback and recording." : "Switch the mic on to hear its position."}</p>
        </div>
      </div>
    </>
  );
}

// Telemetry order and units follow the engine. Distances are easier to compare in mm.
const READINGS = [
  ["Balance forward", 1000, "mm"], ["Rib expansion", 1000, "mm"],
  ["Diaphragm front", 1000, "mm"], ["Diaphragm back", 1000, "mm"],
  ["Abdominal organs", 1000, "mm"], ["Larynx shift", 10, "mm"],
  ["Pressure change", 1, "cmH₂O"], ["Big toe force", 1, "N"],
] as const;

function BodyMeter() {
  const [values, setValues] = useState<number[]>();
  useEffect(() => {
    let last = -1;
    return engine.onBreathMotion(({ t, stageMotion }) => {
      if (t.clock >= last && t.clock - last < 0.1) return;
      last = t.clock;
      setValues(stageMotion?.length === READINGS.length ? Array.from(stageMotion) : undefined);
    });
  }, []);
  return (
    <div className="stage-meter">
      <h3 className="screen-title">Body motion</h3>
      <dl>
        {READINGS.map(([label, scale, unit], i) =>
          <div key={label}>
            <dt>{label}</dt>
            <dd>{values ? (values[i] * scale).toFixed(i === 6 ? 3 : 1) : "—"} {unit}</dd>
          </div>)}
      </dl>
      <p>{values ? "Positive organ shifts point toward the head." : "Sing to see the movement."}</p>
    </div>
  );
}

function Posture() {
  const tissue = useSing(s => s.tissue === 1);
  const natural = useSing(s => s.natural > 0);
  const lungs = useSing(s => s.lungs > 0);
  const coupled = useStore(s => s.stage.motion > 0);
  const mic = useStore(s => s.stage.mic);
  const pressure = useStore(s => s.source.pressure > 0);
  const active = tissue && natural && lungs && coupled && pressure;
  return (
    <>
      <div className="stage-row">
        <Chip on={tissue} onClick={() => useSing.getState().setTissue(!tissue)}>Tissue</Chip>
        <span>{active ? "Body coupling on" : "Body coupling off"}</span>
      </div>
      {mic && <p>Lean, chin angle and recline also turn the voice relative to the mic.</p>}
      <div className="stage-columns">
        <div>
          {BODY_DIALS.map(dial => <StageDial key={dial[0]} dial={dial} />)}
          <p>Body load scales mass at the current size. Atlas mix blends two adult reference distributions (0% male, 100% female) at equal total mass.</p>
        </div>
        {active ? <BodyMeter /> : (
          <div className="stage-meter">
            <h3 className="screen-title">To engage the body</h3>
            {!tissue && <p>Turn Tissue on above.</p>}
            {!natural && <p>In Voice → Style, raise Natural above zero.</p>}
            {!lungs && <p>In Voice → Singer, raise Lungs above zero.</p>}
            {!pressure && <p>Raise lung pressure above zero.</p>}
            {!coupled && <p>Raise Coupling above zero.</p>}
          </div>
        )}
      </div>
    </>
  );
}

function changeThroat({ larynxHeight, pharynxWidth }: Throat) {
  // One edit can change both dials, never restore unrelated mechanics.
  useSing.setState(s => ({ mechanics: { ...s.mechanics, larynxHeight, pharynxWidth } }));
}

function VowelDynamics() {
  const response = useStore(s => s.vowelDynamics);
  const profile = useStore(s => s.vowelProfile);
  const setResponse = useStore(s => s.setVowelDynamics);
  const pressure = useStore(s => s.source.pressure);
  const tissue = useSing(s => s.tissue === 1);
  const natural = useSing(s => s.natural > 0);
  return (
    <section className="stage-dynamics" aria-labelledby="stage-vowels">
      <div className="stage-row">
        <h3 className="screen-title" id="stage-vowels">Vowel dynamics</h3>
        <Chip toggle={false} onClick={() => setResponse(0)}>Reset to 0%</Chip>
      </div>
      <div className="stage-row stage-profiles" role="group" aria-label="Vowel reference">
        {VOWEL_PROFILES.map(name =>
          <Chip key={name} on={profile === name} onClick={() => setResponse(response, name)}>{name}</Chip>
        )}
      </div>
      <StageInput id="stage-vowelDynamics" label="Opening response" unit="%" digits={0}
        min={0} max={100} value={(response * 100).toFixed(0)} apply={n => setResponse(n / 100)} />
      <StageInput id="stage-pressure" label="Breath (cmH₂O)" unit="" digits={1}
        min={2} max={22} value={pressure.toFixed(1)} apply={n => useStore.getState().setSource({ pressure: n })} />
      <p>Breath edits the voice. Opening response lasts for this session. Keep 0% for the usual movement.</p>
      {!tissue && <p>Turn on Tissue in Stage → Posture.</p>}
      {!natural && <p>In Sing → Voice → Style, raise Natural above zero.</p>}
      <p>These references move the lips, jaw and larynx on /a/ (Echternach et al., 2016, three singers per group).
        We assume pp at 6.5, mf at 9 (neutral) and ff at 12 cmH₂O.</p>
    </section>
  );
}

function ThroatComparison() {
  const model = useModel().current;
  const poses = useMemo(() => REFERENCES.map(ref => model && throatPose(model, ref)), [model]);
  const { larynxHeight, pharynxWidth } = useSing(s => s.mechanics);
  const selected = (pose: Throat) =>
    Math.abs(pose.larynxHeight - larynxHeight) < 1e-6 && Math.abs(pose.pharynxWidth - pharynxWidth) < 1e-6;
  const signed = (x: number) => (x > 0 ? "+" : "") + x.toFixed(1);
  return (
    <>
      <h3 className="screen-title">Voice shape</h3>
      <p>Lower and Higher edit Person → Shape. Undo restores shape, response and pressure.</p>
      <div className="stage-columns">
        {REFERENCES.map(({ name, group }, i) => {
          const pose = poses[i];
          return (
            <div key={name} className="stage-meter">
              <div className="stage-row">
                <Chip disabled={!pose} on={!!pose && selected(pose.shape)}
                  onClick={() => pose && changeThroat(pose.shape)}>{name}</Chip>
                <span>{group}</span>
              </div>
              {pose ? <dl>
                <div><dt>Larynx</dt><dd>{signed(pose.mm)} mm</dd></div>
                <div><dt>Throat area</dt><dd>{signed(100 * (pose.ratio - 1))}%</dd></div>
              </dl> : <p>Section unavailable for this build.</p>}
            </div>
          );
        })}
      </div>
      <div className="stage-row">
        <Chip on={selected({ larynxHeight: 0, pharynxWidth: 1 })}
          onClick={() => changeThroat({ larynxHeight: 0, pharynxWidth: 1 })}>Neutral</Chip>
        <span>Shape dials {signed(larynxHeight * 10)} mm · {(100 * pharynxWidth).toFixed(1)}%</span>
      </div>
      <p>Changes from neutral over five vowels. Area is measured about 1 cm above the larynx in a reference adult.
        Based on MRI of 13 male singers (Mainka et al., 2015).</p>
      <VowelDynamics />
    </>
  );
}

/** Share the Song transport, including its recording lockout and cancellation rules. */
export default function StageDialog({ close, children }: { close: () => void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [tab, select] = useState<"mic" | "posture" | "throat" | "parts">("mic");
  const initialShape = useRef(useSing.getState().mechanics);
  const initialDynamics = useRef(useStore.getState().vowelDynamics);
  const initialProfile = useRef(useStore.getState().vowelProfile);
  const initialPressure = useRef(useStore.getState().source.pressure);
  const body = tab === "posture";
  const setStage = useStore(s => s.setStage);
  const error = useStore(s => s.startError);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return createPortal(
    <dialog className="stage-dialog" ref={dialog} aria-labelledby="stage-title" onClose={close} onKeyDown={e => e.stopPropagation()}>
      <div className="stage-row stage-head">
        <h2 className="screen-title" id="stage-title" tabIndex={-1}>Stage</h2>
        {children}
        <Chip toggle={false} onClick={() => dialog.current?.close()}>Close</Chip>
      </div>
      {error && <p role="alert">Audio could not start. {error}</p>}
      <div className="stage-row stage-tabs">
        <Chip on={tab === "mic"} onClick={() => select("mic")}>Mic</Chip>
        <Chip on={body} onClick={() => select("posture")}>Posture</Chip>
        <Chip on={tab === "throat"} onClick={() => select("throat")}>Throat</Chip>
        <Chip on={tab === "parts"} onClick={() => select("parts")}>Parts</Chip>
        {tab === "parts" ? null : tab === "throat"
          ? <Chip toggle={false} title="Restore shape, opening response and breath pressure from when Stage opened"
              onClick={() => {
                changeThroat(initialShape.current);
                const s = useStore.getState();
                s.setVowelDynamics(initialDynamics.current, initialProfile.current);
                if (s.source.pressure !== initialPressure.current) s.setSource({ pressure: initialPressure.current });
              }}>Undo</Chip>
          : <Chip toggle={false} title={body ? "Reset posture" : "Reset mic placement and turn it off"}
              onClick={() => setStage(stageReset(body))}>Reset</Chip>}
      </div>
      {tab === "parts" ? (
        <Suspense fallback={<p role="status">Loading parts…</p>}><BodyMassPanel /></Suspense>
      ) : tab === "throat" ? <ThroatComparison /> : body ? <Posture /> : <Microphone />}
    </dialog>,
    document.body,
  );
}
