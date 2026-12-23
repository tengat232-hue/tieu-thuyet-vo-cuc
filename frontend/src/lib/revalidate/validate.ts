import { createHash, timingSafeEqual } from "node:crypto";

const TAG_RE =
  /^(?:home|latest|announcement|rankings:(?:hot|weekly|monthly|all_time|top_rated|new)|(?:story|chapter|story-chapters|genre|tag):[A-Za-z0-9-]+)$/;

export function constantTimeEqual(a: string, b: string): boolean {
  const ha = createHash("sha256").update(a, "utf8").digest();
  const hb = createHash("sha256").update(b, "utf8").digest();
  return timingSafeEqual(ha, hb);
}

export function validateTags(tags: unknown): { ok: boolean; bad: string[] } {
  if (!Array.isArray(tags) || tags.length < 1 || tags.length > 50) {
    return { ok: false, bad: [] };
  }
  const bad: string[] = [];
  for (const tag of tags) {
    if (typeof tag !== "string" || !TAG_RE.test(tag)) {
      bad.push(String(tag));
    }
  }
  return { ok: bad.length === 0, bad };
}
