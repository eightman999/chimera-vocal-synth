import { fitVowels, UnclearVowel } from "./fitVowels.ts";
import type { FitMessage, FitRequest } from "./voiceFit.ts";

const send = (message: FitMessage) => self.postMessage(message);
self.onmessage = ({ data }: MessageEvent<FitRequest>) => {
  try {
    const retry = { module: data.module, plain: data.plain };
    const result = fitVowels(data, (progress) => send({ progress }), retry);
    send({ result, plain: retry.plain });
  } catch (e) {
    send(e instanceof UnclearVowel ? { problem: "vowel", vowel: e.vowel } : { problem: "simulation" });
  }
};
