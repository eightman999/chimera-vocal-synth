import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { gzipSync, gunzipSync } from "node:zlib";
import { packDictionary } from "./tools/pack-dictionary.ts";

export default defineConfig({
  plugins: [react(), {
    name: "compact-cmudict",
    apply: "build",
    generateBundle() {
      const text = gunzipSync(readFileSync("public/data/cmudict.txt.gz")).toString();
      this.emitFile({
        type: "asset",
        fileName: "data/cmudict.v1.gz",
        source: gzipSync(packDictionary(text), { level: 9 }),
      });
    },
  }],
  worker: { format: "es" },
  build: { target: "es2022", sourcemap: true },
  server: { host: "127.0.0.1", port: 5317, strictPort: true, allowedHosts: true },
  preview: { host: "127.0.0.1", port: 5318, strictPort: true, allowedHosts: true },
});
