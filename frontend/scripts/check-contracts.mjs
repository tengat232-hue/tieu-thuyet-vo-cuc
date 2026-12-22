import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

function argValue(flag) {
  const idx = process.argv.indexOf(flag);
  return idx >= 0 ? process.argv[idx + 1] : undefined;
}

function readJsonFromVocuc(subcmd, overridePath) {
  if (overridePath) {
    return JSON.parse(fs.readFileSync(overridePath, "utf8"));
  }
  const repoRoot = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
  const res = spawnSync(
    "cargo",
    ["run", "-q", "--manifest-path", path.join(repoRoot, "backend/Cargo.toml"), "-p", "server", "--", subcmd, "--json"],
    { encoding: "utf8" },
  );
  if (res.status !== 0) {
    console.error(`failed to run vocuc ${subcmd} --json: ${res.stderr}`);
    process.exit(1);
  }
  return JSON.parse(res.stdout);
}

function parseTagPatterns(tsSource) {
  const m = tsSource.match(/TAG_PATTERNS\s*=\s*\[([\s\S]*?)\]/);
  if (!m) {
    console.error("TAG_PATTERNS array not found");
    process.exit(1);
  }
  return [...m[1].matchAll(/["']([^"']+)["']/g)].map((x) => x[1]);
}

function parseErrorKeys(tsSource) {
  const m = tsSource.match(/errorMessages[\s\S]*?=\s*\{([\s\S]*?)\}/);
  if (!m) {
    console.error("errorMessages object not found");
    process.exit(1);
  }
  return new Set([...m[1].matchAll(/["']([^"']+)["']\s*:/g)].map((x) => x[1]));
}

const backendTags = readJsonFromVocuc("cache-tags", argValue("--cache-tags-file"));
const backendErrors = readJsonFromVocuc("error-codes", argValue("--error-codes-file"));

const tagsPath = argValue("--tags-file") ?? path.resolve(process.cwd(), "src/lib/cache-tags.ts");
const viPath = argValue("--vi-file") ?? path.resolve(process.cwd(), "src/i18n/vi.ts");

const feTags = parseTagPatterns(fs.readFileSync(tagsPath, "utf8"));
const feErrors = parseErrorKeys(fs.readFileSync(viPath, "utf8"));

const missingTags = backendTags.filter((t) => !feTags.includes(t));
const extraTags = feTags.filter((t) => !backendTags.includes(t));
const missingErrors = backendErrors.filter((c) => !feErrors.has(c));

let failed = false;
if (missingTags.length > 0 || extraTags.length > 0) {
  console.error(`cache tag drift: missing=${JSON.stringify(missingTags)} extra=${JSON.stringify(extraTags)}`);
  failed = true;
}
if (missingErrors.length > 0) {
  console.error(`missing vi.ts error messages: ${JSON.stringify(missingErrors)}`);
  failed = true;
}
if (failed) {
  process.exit(1);
}
console.log("contracts ok");
