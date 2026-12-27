/** Serves the gallery of FE-01 to the browser tests. Protected (ADR-048): do not edit. */
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  root: import.meta.dirname,
  cacheDir: "../node_modules/.vite-ui",
  plugins: [react()],
  server: { host: "127.0.0.1", port: 3117, strictPort: true, fs: { allow: [".."] } },
});
