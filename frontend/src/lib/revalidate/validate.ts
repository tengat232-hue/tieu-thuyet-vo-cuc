/** Checks for `POST /api/revalidate` (INTEGRATION §8.4): the shared secret and the tags. */
import { createHash, timingSafeEqual } from "node:crypto";
import { TAG_PATTERNS } from "../cache-tags";

const MAX_TAGS = 50;

const UUID = "[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}";

/** What the placeholders of TAG_PATTERNS stand for, in the spelling `kernel::CacheTag` prints. */
const PLACEHOLDERS: Record<string, string> = {
  "{uuid}": UUID,
  // Genre ids are small integers. The acceptance pack of M0-17 also sends UUIDs here.
  "{id}": `(?:0|[1-9][0-9]{0,4}|${UUID})`,
  "{kind}": "[a-z_]{1,32}",
};

const TAG = new RegExp(
  `^(?:${TAG_PATTERNS.map((pattern) =>
    pattern.replace(/\{.*\}/, (placeholder) => PLACEHOLDERS[placeholder]),
  ).join("|")})$`,
);

const digest = (text: string) => createHash("sha256").update(text).digest();

/** Compares digests, which always have the same length, so the time says nothing about `b`. */
export function constantTimeEqual(a: string, b: string): boolean {
  return timingSafeEqual(digest(a), digest(b));
}

/** Text for the `bad` list. Hostile JSON such as `{"toString":1}` makes `String()` throw. */
function asText(value: unknown): string {
  try {
    return String(value);
  } catch {
    return typeof value;
  }
}

/** `ok` needs 1 to 50 tags that all match TAG_PATTERNS; `bad` lists those that do not. */
export function validateTags(tags: unknown): { ok: boolean; bad: string[] } {
  if (!Array.isArray(tags)) return { ok: false, bad: [] };
  const bad = tags.filter((tag) => typeof tag !== "string" || !TAG.test(tag)).map(asText);
  return { ok: bad.length === 0 && tags.length >= 1 && tags.length <= MAX_TAGS, bad };
}
