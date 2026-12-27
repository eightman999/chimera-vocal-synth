/** The fitting code and worker stay off the initial instrument's import path. */
import { chimeraModule } from "../wasm/chimera.ts";
import { fitFiles, type VoiceBasis, type Vowel } from "./voiceFit.ts";

export function fitVoice(basis: VoiceBasis, files: Partial<Record<Vowel, File>>, signal: AbortSignal, progress: (f: number) => void, fitTissue = false) {
  return fitFiles(chimeraModule(), () => new Worker(new URL("./fitWorker.ts", import.meta.url), { type: "module" }),
    basis, files, signal, progress, fitTissue);
}
