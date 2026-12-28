/** Each row belongs to one rigid link and optionally one moving group.
 * Reference columns contain mass, forward and up positions and sagittal variance. */
export interface BodyPart {
  id: string;
  name: string;
  link: string;
  group: string;
  linkIndex: number;
  groupIndex: number;
  reference: number[];
  order: number;
  search: string;
}

export type BodyParts = ReadonlyMap<string, BodyPart>;
export type MassFactors = Readonly<Record<string, number>>;

const header = "id name link group link_index group_index kg0 x0 z0 j0 kg1 x1 z1 j1".split(" ").join("\t");
const searchable = (text: string) => text.toLowerCase().replace(/[-_\s]+/g, " ").trim();

export function parseBodyParts(tsv: string): BodyParts {
  const [first, ...lines] = tsv.trimEnd().split(/\r?\n/);
  if (first !== header || !lines.length) throw new Error("Missing parts table");
  const parts = new Map<string, BodyPart>();
  let previous = "";
  for (const line of lines) {
    const [id, name, link, group, ...numbers] = line.split("\t");
    const [linkIndex, groupIndex, ...reference] = numbers.map(Number);
    if (id <= previous || !name || !link || !group || numbers.length !== 10 || numbers.some(n => !n.trim()) ||
        !Number.isSafeInteger(linkIndex) || linkIndex < 0 || !Number.isSafeInteger(groupIndex) || groupIndex < -1 ||
        !reference.every(Number.isFinite) || reference[0] < 0 || reference[4] < 0) {
      throw new Error("Invalid parts table");
    }
    const search = searchable([id, name, link, group].join(" "));
    parts.set(id, { id, name, link, group, linkIndex, groupIndex, reference, order: parts.size, search });
    previous = id;
  }
  return parts;
}

export function findBodyParts(parts: BodyParts, query: string, changed?: MassFactors): BodyPart[] {
  const terms = searchable(query).split(" ");
  return Array.from(parts.values()).filter(part =>
    (!changed || Object.hasOwn(changed, part.id)) && terms.every(word => part.search.includes(word)));
}

/** Validate the entire edit before replacing any session settings. Files carry only IDs and ratios.
 * All link assignments and reference values always come from the bundled table. */
export function prepareBodyMass(parts: BodyParts, values: unknown) {
  if (!values || typeof values !== "object" || Array.isArray(values)) throw new Error("Expected part IDs and mass factors.");
  const edits: { part: BodyPart; value: number }[] = [];
  for (const [id, value] of Object.entries(values)) {
    const part = parts.get(id);
    if (!part) throw new Error("Unknown part ID.");
    if (typeof value !== "number" || !Number.isFinite(value) || value < 0.5 || value > 1.5) {
      throw new Error("Mass factors must be numbers from 0.5 to 1.5.");
    }
    if (value !== 1) edits.push({ part, value });
  }
  edits.sort((a, b) => a.part.order - b.part.order);
  const factors: Record<string, number> = {};
  const rows = new Float64Array(11 * edits.length);
  edits.forEach(({ part, value }, index) => {
    factors[part.id] = value;
    rows.set([part.linkIndex, part.groupIndex, value, ...part.reference], 11 * index);
  });
  return { factors, rows };
}

export function readBodyMass(parts: BodyParts, text: string) {
  const file: unknown = JSON.parse(text);
  if (!file || typeof file !== "object" || !("bodyMass" in file) || Object.keys(file).length !== 1) {
    throw new Error("Choose a body mass JSON file.");
  }
  return prepareBodyMass(parts, file.bodyMass);
}

export function writeBodyMass(factors: MassFactors): string {
  return JSON.stringify({ bodyMass: factors }, null, 2) + "\n";
}
