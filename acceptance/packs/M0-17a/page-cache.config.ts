import path from "node:path";
import { fileURLToPath } from "node:url";

export default {
  root: path.dirname(fileURLToPath(import.meta.url)),
  test: { environment: "node", include: ["page_cache_server.test.ts"] },
};
