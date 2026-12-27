import { fitVowels, UnclearVowel } from "./fitVowels.ts";
import type { FitMessage, FitRequest } from "./voiceFit.ts";

const send = (message: FitMessage) => self.postMessage(message);
self.onmessage = ({ data }: MessageEvent<FitRequest>) => {
  try {
    send({ result: fitVowels(data, (progress) => send({ progress })) });
  } catch (e) {
    send(e instanceof UnclearVowel ? { problem: "vowel", vowel: e.vowel } : { problem: "simulation" });
  }
};
