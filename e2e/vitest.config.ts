import path from "node:path";
import { fileURLToPath } from "node:url";

// Only the integration checkpoints: other folders of e2e/ have a config of their own.
export default {
  root: path.dirname(fileURLToPath(import.meta.url)),
  test: {
    environment: "node",
    include: ["ic*/**/*.test.ts"],
    // Every suite starts its own server and database: one after another, so that timing stays stable.
    fileParallelism: false,
    testTimeout: 30_000,
  },
};
