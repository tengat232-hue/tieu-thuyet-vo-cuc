/**
 * Fails when the frontend and the backend disagree on their shared contracts
 * (INTEGRATION §8): the generated API types, the cache tags, the error codes.
 *
 *   pnpm check:contracts
 *
 * Tests replace an input with --cache-tags-file, --error-codes-file (backend JSON lists),
 * --tags-file or --vi-file (frontend modules). With any of them, schema.ts is not checked.
 */
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const frontend = path.resolve(import.meta.dirname, "..");
const { values: files } = parseArgs({
  options: {
    "cache-tags-file": { type: "string" },
    "error-codes-file": { type: "string" },
    "tags-file": { type: "string" },
    "vi-file": { type: "string" },
  },
});

/** The list `vocuc <command> --json` prints, or the fixture that stands in for it. */
function backendList(command, fixture) {
  const json = fixture
    ? readFileSync(fixture, "utf8")
    : execFileSync("cargo", ["run", "-q", "-p", "server", "--", command, "--json"], {
        cwd: path.resolve(frontend, "../backend"),
        encoding: "utf8",
        stdio: ["ignore", "pipe", "inherit"],
      });
  return JSON.parse(json);
}

/** Node runs these two TypeScript files directly: they hold only data and erasable types. */
function frontendModule(fixture, file) {
  return import(pathToFileURL(fixture ?? path.join(frontend, file)).href);
}

const without = (list, other) => list.filter((item) => !other.includes(item));

const problems = [];
const report = (items, problem) => problems.push(...items.map((item) => `${item}: ${problem}`));

const backendTags = backendList("cache-tags", files["cache-tags-file"]);
const { TAG_PATTERNS } = await frontendModule(files["tags-file"], "src/lib/cache-tags.ts");
report(without(backendTags, TAG_PATTERNS), "cache tag of the backend, missing in cache-tags.ts");
report(without(TAG_PATTERNS, backendTags), "cache tag in cache-tags.ts, unknown to the backend");

const backendCodes = backendList("error-codes", files["error-codes-file"]);
const { errorMessages, codesOutsideRegistry = [] } = await frontendModule(files["vi-file"], "src/i18n/vi.ts");
const translated = Object.keys(errorMessages).filter((code) => errorMessages[code].trim());
report(without(backendCodes, translated), "error code of the backend, no text in vi.ts");
report(
  without(Object.keys(errorMessages), [...backendCodes, ...codesOutsideRegistry]),
  "error code in vi.ts, unknown to the backend (see codesOutsideRegistry)",
);

if (Object.keys(files).length === 0) {
  try {
    execFileSync("pnpm", ["run", "gen:api", "--check"], { cwd: frontend, stdio: "inherit" });
  } catch {
    problems.push("schema.ts: differs from backend/openapi.json, run `pnpm gen:api`");
  }
}

if (problems.length > 0) {
  console.error(`Contract drift between backend and frontend:\n${problems.map((p) => `  - ${p}`).join("\n")}`);
  process.exit(1);
}
console.log(`contracts ok: ${backendTags.length} cache tags, ${backendCodes.length} backend error codes`);
