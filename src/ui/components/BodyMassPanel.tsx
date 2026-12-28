import { useEffect, useMemo, useRef, useState } from "react";
import table from "../../../tools/anatomy/parts.tsv?raw";
import { findBodyParts, parseBodyParts, prepareBodyMass, readBodyMass, writeBodyMass, type BodyPart } from "../bodyMass.ts";
import { useStore } from "../store.ts";
import { Chip } from "./Screen.tsx";

// This module and the table are both deferred until Parts opens.
const parts = parseBodyParts(table);
const pageSize = 4;
const mass = (kg: number) => kg === 0 ? "Absent" : (kg * 1000).toLocaleString("en", { maximumSignificantDigits: 4 }) + " g";

function MassEditor({ part, value, change }: { part: BodyPart; value: number; change: (value: number) => void }) {
  const [draft, edit] = useState<string | null>(null);
  const group = part.group === "-" ? "" : " · " + part.group.replaceAll("_", " ");
  return (
    <div className="stage-meter part-editor">
      <h3 className="screen-title">{part.name}</h3>
      <p>{part.id} · {part.link.replaceAll("_", " ")}{group}{part.groupIndex < 0 && " · fixed to link"}</p>
      <div className="stage-dial">
        <label htmlFor="part-factor">Mass factor</label>
        <input id="part-factor" type="range" min="0.5" max="1.5" step="0.01" value={value}
          onChange={e => change(e.target.valueAsNumber)} />
        <input type="number" aria-label="Mass factor value" min="0.5" max="1.5" step="any" value={draft ?? value}
          onChange={e => {
            edit(e.target.value);
            if (e.target.value && e.target.validity.valid) change(e.target.valueAsNumber);
          }}
          onBlur={() => edit(null)}
          onKeyDown={e => { if (e.key === "Enter") e.currentTarget.blur(); }} />
        <span>×</span>
      </div>
      <div className="stage-row">
        <span>0.5–1.5 ×</span>
        <Chip toggle={false} onClick={() => change(1)} disabled={value === 1}>Reset part</Chip>
      </div>
      <dl>
        <div><dt>Male reference</dt><dd>{mass(part.reference[0])}</dd></div>
        <div><dt>Female reference</dt><dd>{mass(part.reference[4])}</dd></div>
      </dl>
      <p>Reference masses before scaling. The singer’s build, Body load and Atlas mix also affect mass.</p>
    </div>
  );
}

export default function BodyMassPanel() {
  const factors = useStore(s => s.bodyMass);
  const setBodyMass = useStore(s => s.setBodyMass);
  const [query, search] = useState("");
  const [onlyChanged, filter] = useState(false);
  const [selected, select] = useState<BodyPart>();
  const [page, go] = useState(0);
  const [message, announce] = useState("");
  const file = useRef<HTMLInputElement>(null);
  const request = useRef(0);
  useEffect(() => () => { request.current++; }, []);

  const changes = onlyChanged ? factors : undefined;
  const list = useMemo(() => findBodyParts(parts, query, changes), [query, changes]);
  const count = Object.keys(factors).length;
  const last = Math.max(0, Math.ceil(list.length / pageSize) - 1);
  const current = Math.min(page, last);
  const from = current * pageSize;
  const part = selected ?? list[from];
  const move = (next: number) => { select(undefined); go(next); };
  const show = (changed: boolean) => { filter(changed); search(""); move(0); };

  function apply({ factors, rows }: ReturnType<typeof prepareBodyMass>, status = "") {
    request.current++;
    setBodyMass(factors, rows);
    announce(status);
  }

  function change(value: number) {
    // Crossing 1 removes the row from Changed. Keep the same part under the pointer.
    select(part);
    apply(prepareBodyMass(parts, { ...factors, [part.id]: value }));
  }

  async function load(input: HTMLInputElement) {
    const data = input.files?.[0];
    input.value = "";
    if (!data) return;
    const token = ++request.current;
    try {
      const text = await data.text();
      if (token !== request.current) return;
      const next = readBodyMass(parts, text);
      const size = Object.keys(next.factors).length;
      apply(next, size ? "Loaded mass factors." : "Loaded default masses.");
      show(size > 0);
    } catch (error) {
      if (token !== request.current) return;
      const reason = error instanceof SyntaxError ? "Invalid JSON." : error instanceof Error ? error.message : "Could not read file.";
      announce(reason + " No changes made.");
    }
  }

  function save() {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([writeBodyMass(factors)], { type: "application/json" }));
    a.download = "chimera-body-mass.json";
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 15000);
  }

  return (
    <div className="body-mass">
      <div className="stage-row">
        <label htmlFor="part-search">Find a part</label>
        <Chip on={onlyChanged} onClick={() => show(!onlyChanged)}>Changed ({count})</Chip>
      </div>
      <input id="part-search" type="search" placeholder="Name, ID, link or group" value={query}
        onChange={e => { search(e.target.value); move(0); }} />
      <div className="stage-columns">
        <div>
          <div className="stage-row">
            <Chip toggle={false} onClick={() => move(current - 1)} disabled={!current}>Prev</Chip>
            <span role="status">{list.length ? `${from + 1}–${Math.min(from + pageSize, list.length)} of ${list.length}` : "No matches"}</span>
            <Chip toggle={false} onClick={() => move(current + 1)} disabled={current === last}>Next</Chip>
          </div>
          {list.slice(from, from + pageSize).map(p => (
            <button type="button" className="part-choice" key={p.id} aria-pressed={p === part} onClick={() => select(p)}>
              {p.name}
              <span>{p.id}{factors[p.id] !== undefined && ` · ${factors[p.id]} ×`}</span>
            </button>
          ))}
          {!list.length && <p>{onlyChanged ? "Turn off Changed to search all parts." : "Try diaphragm, left lung or FJ3131."}</p>}
        </div>
        {part && <MassEditor key={part.id} part={part} value={factors[part.id] ?? 1} change={change} />}
      </div>
      <div className="stage-row">
        <Chip toggle={false} onClick={save}>Save JSON</Chip>
        <Chip toggle={false} onClick={() => file.current?.click()}>Load JSON</Chip>
        <input ref={file} hidden type="file" accept=".json,application/json" onChange={e => void load(e.target)} />
        <Chip toggle={false} disabled={!count} onClick={() => { apply(prepareBodyMass(parts, {})); show(false); }}>Reset all</Chip>
      </div>
      <p role="status">{message || "Session only. Loading replaces all part factors. To hear changes, turn on body coupling in Posture."}</p>
    </div>
  );
}
