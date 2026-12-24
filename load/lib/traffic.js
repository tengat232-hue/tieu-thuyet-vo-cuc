// Who asks for what, and with which settings. No k6 import: Node tests this file. `rand` is Math.random or a seeded one.
import { CHAPTERS, THINK_SECONDS } from "./plan.js";

const PRODUCTION = "thuvienvocuc.duckdns.org";
/** One story in five is popular; these get 80% of the readers. */
const ONE_POPULAR_IN = 5;
const POPULAR_READERS = 0.8;
/** L4: k6 waits at most this long for PUBLISH_AT. It must stay below the setupTimeout of the plan. */
export const MAX_WAIT_SECONDS = 25 * 60;

/** The stories of the seed manifest, highest weight first. */
export function loadWeights(manifest) {
  if (manifest.stories.length === 0) throw new Error("the seed manifest lists no stories");
  return [...manifest.stories].sort((a, b) => b.weight - a.weight);
}

/** 80% of the picks from the top 20% of the stories, the rest from the others; inside each group by weight. */
export function pickStory(entries, rand) {
  const top = Math.ceil(entries.length / ONE_POPULAR_IN);
  const rare = entries.slice(top);
  const group = rand() < POPULAR_READERS || rare.length === 0 ? entries.slice(0, top) : rare;
  let left = rand() * group.reduce((sum, e) => sum + e.weight, 0);
  // Rounding can leave a rest after the last story: then it is the last one.
  return group.find((e) => (left -= e.weight) < 0) ?? group[group.length - 1];
}

export function chaptersToRead(rand) {
  const [low, high] = CHAPTERS;
  return low + Math.floor(rand() * (high - low + 1));
}

/** Seconds. */
export function thinkTime(rand) {
  const [low, high] = THINK_SECONDS;
  return low + rand() * (high - low);
}

/**
 * One visit of a reader: the story page, then 1 to 5 neighbouring chapters from a random start (after the last chapter
 * comes the first). `counts` = { slug: number of chapters }; `think` = seconds until the next page.
 */
export function visit(entries, counts, rand) {
  const { slug } = pickStory(entries, rand);
  const start = Math.floor(rand() * counts[slug]);
  const chapters = Array.from({ length: chaptersToRead(rand) }, (_, i) => ({
    endpoint: "chapter",
    path: chapterPath({ slug, number: ((start + i) % counts[slug]) + 1 }),
    think: thinkTime(rand),
  }));
  return [{ endpoint: "story", path: `/truyen/${slug}`, think: thinkTime(rand) }, ...chapters];
}

/** A crawler knows nothing of popularity: any story, any chapter. */
export function crawlerPath(entries, counts, rand) {
  const { slug } = entries[Math.floor(rand() * entries.length)];
  return chapterPath({ slug, number: Math.floor(rand() * counts[slug]) + 1 });
}

export const chapterPath = ({ slug, number }) => `/truyen/${slug}/chuong-${number}`;

/**
 * L3: the i-th chapter (from 0) that nobody has asked for. The rarest story comes first, so that the walk stays
 * away from what readers open. Null when every chapter has been used.
 */
export function coldChapter(entries, counts, i) {
  let left = i;
  for (const { slug } of [...entries].reverse()) {
    if (left < counts[slug]) return { slug, number: left + 1 };
    left -= counts[slug];
  }
  return null;
}

/** L5: of five beacons, three are new reads and two repeat one of these. Returns the number of the read. */
export function beaconRead(i) {
  const inBlock = i % 5;
  return Math.floor(i / 5) * 3 + (inBlock % 3);
}

/** L5: how many different reads the first `n` beacons hold; the database must show exactly this number. */
export function uniqueReads(n) {
  return Math.floor(n / 5) * 3 + Math.min(n % 5, 3);
}

/** A valid value of the cookie vc_dev (22 characters of base64url = 16 bytes), different for every run and device. */
export function deviceId(run, device) {
  // 22 characters hold 132 bits, 4 more than 16 bytes: these are zero only if the last one is A, Q, g or w.
  return `${`${run.toString(36)}-${device.toString(36)}`.padEnd(21, "_")}A`;
}

/** L4: seconds from `now` (ms) until PUBLISH_AT. */
export function secondsUntilPublish(env, now) {
  const text = String(env.PUBLISH_AT);
  const at = /T.*(Z|[+-]\d\d:\d\d)$/.test(text) ? Date.parse(text) : NaN;
  if (Number.isNaN(at)) throw new Error("PUBLISH_AT must be a time with its zone, such as 2027-01-05T03:00:00Z");
  const wait = (at - now) / 1000;
  if (wait < 0) throw new Error("PUBLISH_AT is in the past: the spike has to start when the chapter is published");
  if (wait > MAX_WAIT_SECONDS) throw new Error(`PUBLISH_AT is more than ${MAX_WAIT_SECONDS / 60} minutes away`);
  return wait;
}

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** Base64 of the UTF-8 bytes. k6 has no btoa, and k6/encoding does not exist in Node. */
function base64(text) {
  const bytes = encodeURIComponent(text)
    .match(/%..|./g)
    .map((c) => (c.length === 3 ? parseInt(c.slice(1), 16) : c.charCodeAt(0)));
  let out = "";
  for (let i = 0; i < bytes.length; i += 3) {
    const [a, b, c] = bytes.slice(i, i + 3);
    const bits = (a << 16) | (b << 8) | c;
    out += ALPHABET[bits >> 18] + ALPHABET[(bits >> 12) & 63];
    out += (b === undefined ? "=" : ALPHABET[(bits >> 6) & 63]) + (c === undefined ? "=" : ALPHABET[bits & 63]);
  }
  return out;
}

/**
 * The settings that every scenario needs, from the environment. There is no default: a load test never starts
 * by accident, and never against an address that nobody named. An error names the variable, never its value.
 */
export function settings(env) {
  for (const name of ["BASE_URL", "BASIC_AUTH", "LOAD_TEST_KEY", "CACHE_STATE"]) {
    if (!env[name]) throw new Error(`${name} is not set (see load/README.md)`);
  }
  if (env.BASE_URL.toLowerCase().includes(PRODUCTION)) {
    throw new Error("BASE_URL is the production site: load tests never run against it");
  }
  // Strict, so that no other spelling of a host (percent signs, other alphabets, user@) gets past the check above.
  if (!/^https?:\/\/[a-z0-9.-]+(:\d+)?\/*$/i.test(env.BASE_URL)) {
    throw new Error("BASE_URL must be only a scheme, a host and perhaps a port, such as https://test.example");
  }
  if (!/^[^:]+:./.test(env.BASIC_AUTH)) throw new Error("BASIC_AUTH must have the form user:password");
  if (!/^(cold|warm)$/.test(env.CACHE_STATE)) throw new Error("CACHE_STATE must be cold or warm");
  return {
    baseUrl: env.BASE_URL.replace(/\/+$/, ""),
    headers: { Authorization: `Basic ${base64(env.BASIC_AUTH)}`, "X-Vocuc-Load-Test": env.LOAD_TEST_KEY },
    cache: env.CACHE_STATE,
  };
}
