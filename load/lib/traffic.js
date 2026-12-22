/** Traffic model (M0-23). No k6 import, so Node can test it. */
import { CHAPTERS, THINK_SECONDS } from "./plan.js";

export function loadWeights(manifest) {
  if (!manifest.stories?.length) throw new Error("the manifest has no stories");
  return [...manifest.stories].sort((a, b) => b.weight - a.weight);
}

function byWeight(entries, rand) {
  let left = rand() * entries.reduce((sum, e) => sum + e.weight, 0);
  for (const e of entries) {
    left -= e.weight;
    if (left < 0) return e;
  }
  return entries[entries.length - 1];
}

export function pickStory(entries, rand) {
  const top = Math.max(1, Math.floor(entries.length * 0.2));
  const popular = rand() < 0.8 || entries.length === top;
  return byWeight(popular ? entries.slice(0, top) : entries.slice(top), rand);
}

export const chaptersToRead = (rand) => CHAPTERS[0] + Math.floor(rand() * (CHAPTERS[1] - CHAPTERS[0] + 1));
export const thinkTime = (rand) => THINK_SECONDS[0] + rand() * (THINK_SECONDS[1] - THINK_SECONDS[0]);

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/** k6 has no btoa; credentials are ASCII. */
function base64(text) {
  let out = "";
  for (let i = 0; i < text.length; i += 3) {
    const n = (text.charCodeAt(i) << 16) | ((text.charCodeAt(i + 1) || 0) << 8) | (text.charCodeAt(i + 2) || 0);
    const chars = [18, 12, 6, 0].map((s) => ALPHABET[(n >> s) & 63]);
    out += chars.slice(0, Math.min(4, text.length - i + 1)).join("").padEnd(4, "=");
  }
  return out;
}

export function settings(env) {
  for (const name of ["BASE_URL", "BASIC_AUTH", "LOAD_TEST_KEY", "CACHE_STATE"]) {
    if (!env[name]) throw new Error(`${name} is required`);
  }
  const url = /^https?:\/\/(?:[^/@]*@)?([^/:]+)/i.exec(env.BASE_URL);
  if (!url) throw new Error("BASE_URL must be an http(s) address");
  const host = url[1].toLowerCase().replace(/\.+$/, "");
  if (host === "thuvienvocuc.duckdns.org" || host.endsWith(".thuvienvocuc.duckdns.org")) {
    throw new Error("BASE_URL is the production site; load tests never run there (DEPLOYMENT §13)");
  }
  if (!env.BASIC_AUTH.includes(":")) throw new Error("BASIC_AUTH must be user:password");
  if (!["cold", "warm"].includes(env.CACHE_STATE)) throw new Error("CACHE_STATE must be cold or warm");
  return {
    baseUrl: env.BASE_URL.replace(/\/+$/, ""),
    cache: env.CACHE_STATE,
    headers: { Authorization: `Basic ${base64(env.BASIC_AUTH)}`, "X-Vocuc-Load-Test": env.LOAD_TEST_KEY },
  };
}
