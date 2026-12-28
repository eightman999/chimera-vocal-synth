import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { findBodyParts, parseBodyParts, prepareBodyMass, readBodyMass, writeBodyMass } from "../src/ui/bodyMass.ts";

const table = readFileSync(new URL("../tools/anatomy/parts.tsv", import.meta.url), "utf8");
const parts = parseBodyParts(table);
const fixture = [
  table.split("\n")[0],
  "FJ101\tJoint\tupper_arm\t-\t9\t-1\t1\t2\t3\t4\t5\t6\t7\t8",
  "FJ101M\tJoint\tupper_arm\t-\t9\t-1\t5\t6\t7\t8\t1\t2\t3\t4",
  "organ\tOrgan\tthorax\tleft_lung\t6\t18\t0\t0\t0\t0\t0.25\t-0.1\t1.1\t0.01",
];
const sample = parseBodyParts(fixture.join("\r\n") + "\r\n");

test("match names, IDs, links and groups independently of case, spacing and word order", () => {
  const ids = (q: string) => findBodyParts(sample, q).map(p => p.id);
  expect(ids("Joint")).toEqual(["FJ101", "FJ101M"]);
  expect(ids("  upper arm    fj101m ")).toEqual(["FJ101M"]);
  expect(ids("lung LEFT")).toEqual(["organ"]);
  expect(findBodyParts(sample, "upper_arm", { FJ101: 1.1 }).map(p => p.id)).toEqual(["FJ101"]);
  expect(findBodyParts(parts, "FJ3131 diaphragm thorax").map(p => p.id)).toEqual(["FJ3131"]);
  expect(findBodyParts(parts, "left lung").some(p => p.id === "left_lung")).toBe(true);
});

test("send only edits in table order, keeping the rigid flag and the absent reference column", () => {
  const patch = prepareBodyMass(sample, { organ: 0.5, FJ101M: 1, FJ101: 1.5 });
  expect(patch.factors).toEqual({ FJ101: 1.5, organ: 0.5 });
  expect(patch.rows).toBeInstanceOf(Float64Array);
  expect([...patch.rows]).toEqual([
    9, -1, 1.5, 1, 2, 3, 4, 5, 6, 7, 8,
    6, 18, 0.5, 0, 0, 0, 0, 0.25, -0.1, 1.1, 0.01,
  ]);
  expect(prepareBodyMass(sample, { ...patch.factors, FJ101: 1 }).rows.length).toBe(11);
  expect(prepareBodyMass(sample, {}).rows.length).toBe(0);
});

test("JSON round-trip carries only part IDs and factors, restoring the same engine data", () => {
  const patch = readBodyMass(parts, '{"bodyMass":{"left_lung":0.9,"FJ3131":1.1}}');
  const json = writeBodyMass(patch.factors);
  expect(JSON.parse(json)).toEqual({ bodyMass: { FJ3131: 1.1, left_lung: 0.9 } });
  expect(readBodyMass(parts, json)).toEqual(patch);
  expect(readBodyMass(parts, '{"bodyMass":{"left_lung":1}}').rows.length).toBe(0);
  expect(readBodyMass(parts, '{"bodyMass":{}}').factors).toEqual({});
});

test("reject whole invalid imports, including unknown IDs with a neutral factor", () => {
  for (const json of [
    "{", "null", "[]", "{}", '{"bodyMass":null}', '{"bodyMass":[]}', '{"bodyMass":"FJ101"}',
    '{"bodyMass":{"organ":0.6,"unknown":1}}', '{"bodyMass":{"__proto__":0.9}}',
    '{"bodyMass":{"FJ101":1e999}}', '{"bodyMass":{},"rows":[1,2,3]}',
  ]) expect(() => readBodyMass(sample, json)).toThrow();
  for (const bad of [null, false, "1.25", NaN, Infinity, -Infinity, 0.49999, 1.50001, {}, []]) {
    expect(() => prepareBodyMass(sample, { organ: 1.2, FJ101: bad })).toThrow();
  }
});

test("a malformed or re-ordered atlas never silently produces mismatched engine rows", () => {
  const [header, a, b] = fixture;
  for (const bad of [
    [header], [header, a, a], [header, b, a], [header, a + "\t0"],
    [header, a.replace("\t-1\t", "\t-2\t")], [header, a.replace("\t-1\t", "\t\t")],
    [header, a.replace("\t2\t", "\tNaN\t")],
  ]) expect(() => parseBodyParts(bad.join("\n"))).toThrow();
});

test("every real row survives conversion to the eleven-value worklet layout", () => {
  const raw = table.trimEnd().split(/\r?\n/).slice(1);
  const factors = Object.fromEntries([...raw].reverse().map(line => [line.split("\t")[0], 1.025]));
  const { rows } = prepareBodyMass(parts, factors);
  const expected = raw.flatMap(line => {
    const fields = line.split("\t").slice(4).map(Number);
    return [fields[0], fields[1], 1.025, ...fields.slice(2)];
  });
  expect(rows).toEqual(new Float64Array(expected));
});
