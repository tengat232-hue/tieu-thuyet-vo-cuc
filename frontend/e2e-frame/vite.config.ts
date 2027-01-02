/** Serves the parts of FE-02 to the browser tests, without Next.js. Protected (ADR-048): do not edit. */
import path from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const stub = (name: string) => path.join(import.meta.dirname, "next", name);

export default defineConfig({
  root: import.meta.dirname,
  cacheDir: "../node_modules/.vite-frame",
  plugins: [react()],
  resolve: {
    alias: [
      { find: /^next\/link$/, replacement: stub("link.tsx") },
      { find: /^next\/navigation$/, replacement: stub("navigation.ts") },
      { find: /^next\/dynamic$/, replacement: stub("dynamic.tsx") },
      { find: /^@\//, replacement: `${path.join(import.meta.dirname, "../src")}/` },
    ],
  },
  server: { host: "127.0.0.1", port: 3118, strictPort: true, fs: { allow: [".."] } },
});
