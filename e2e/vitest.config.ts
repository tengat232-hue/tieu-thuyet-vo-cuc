import path from "node:path";
import { fileURLToPath } from "node:url";

const dir = path.dirname(fileURLToPath(import.meta.url));

export default {
  root: dir,
  test: {
    environment: "node",
    include: ["ic*/**/*.test.ts"],
  },
};
