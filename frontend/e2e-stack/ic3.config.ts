/** Vitest config of IC-3: one file, tests in order. Protected (ADR-048): do not edit. */
import path from "node:path";
import { fileURLToPath } from "node:url";

export default {
  root: path.dirname(fileURLToPath(import.meta.url)),
  test: { environment: "node", include: ["ic3.test.ts"], fileParallelism: false, testTimeout: 60_000 },
};
