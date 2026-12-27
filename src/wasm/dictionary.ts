/** Inverse of tools/pack-dictionary.ts. The two little-endian u32s
 * give the decoded length and the start of the pronunciation column.
 * Each field is a one-byte prefix length and a zero-terminated suffix. */
export function unpackDictionary(data: Uint8Array): Uint8Array {
  const header = new DataView(data.buffer, data.byteOffset, data.length);
  const size = header.getUint32(0, true), split = header.getUint32(4, true);
  if (!size || size > 8 * 1024 * 1024 || split <= 8 || split >= data.length) throw new Error("Bad dictionary header");
  const out = new Uint8Array(size);
  let end = 0;
  function field(p: number, limit: number, prev: number, length: number) {
    if (p >= limit || data[p] > length) throw new Error("Bad dictionary prefix");
    const n = data[p++];
    for (let k = 0; k < n; k++) out[end++] = out[prev + k];
    while (p < limit && data[p]) out[end++] = data[p++];
    if (p === limit || end > size) throw new Error("Bad dictionary suffix");
    return p + 1;
  }
  let word = 0, phones = 0, i = 8, j = split;
  while (i < split) {
    const prevEnd = end;
    if (end) out[end++] = 10; // newline
    const start = end;
    i = field(i, split, word, Math.max(0, phones - word - 1));
    out[end++] = 9; // tab
    const pronunciation = end;
    j = field(j, data.length, phones, prevEnd - phones);
    word = start;
    phones = pronunciation;
  }
  if (j !== data.length || end !== size) throw new Error("Bad dictionary length");
  return out;
}
