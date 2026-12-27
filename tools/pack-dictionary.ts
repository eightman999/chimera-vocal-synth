/** Front-code the two columns of the bundled CMUdict separately before
 * gzip. Neighbouring words often share most of their pronunciation too.
 * The source for the CLI, plugin and custom dictionary API stays plain. */
export function packDictionary(text: string): Uint8Array {
  const suffix = (last: string, next: string) => {
    let n = 0;
    while (n < 255 && n < next.length && next[n] === last[n]) n++;
    return String.fromCharCode(n) + next.slice(n) + "\0";
  };
  let words = "", phones = "", lastWord = "", lastPhones = "";
  for (const row of text.split("\n")) {
    const tab = row.indexOf("\t");
    if (tab < 1 || /[^\x01-\x7f]/.test(row)) throw new Error("Expected ASCII CMUdict entries");
    const word = row.slice(0, tab), pronunciation = row.slice(tab + 1);
    words += suffix(lastWord, word);
    phones += suffix(lastPhones, pronunciation);
    lastWord = word;
    lastPhones = pronunciation;
  }
  const header = Buffer.alloc(8);
  header.writeUInt32LE(text.length, 0);
  header.writeUInt32LE(words.length + 8, 4);
  return Buffer.concat([header, Buffer.from(words + phones, "latin1")]);
}
