/** The worker names the cached pages to refresh (INTEGRATION §8.4). */
import { revalidateTag } from "next/cache";
import { constantTimeEqual, validateTags } from "../../../lib/revalidate/validate";

export const dynamic = "force-dynamic";

/** 50 of the longest tags need less than 3 KB. */
const MAX_BODY_BYTES = 8 * 1024;

function answer(status: number, body: object, headers?: Record<string, string>): Response {
  return Response.json(body, { status, headers: { "cache-control": "no-store", ...headers } });
}

/** The `tags` of the JSON body; undefined when it is too large, incomplete or not JSON. */
async function readTags(req: Request): Promise<unknown> {
  const reader = req.body?.getReader();
  if (!reader) return undefined;
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    for (let part = await reader.read(); !part.done; part = await reader.read()) {
      size += part.value.byteLength;
      if (size > MAX_BODY_BYTES) {
        await reader.cancel();
        return undefined;
      }
      chunks.push(part.value);
    }
    const body: unknown = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    return (body as { tags?: unknown } | null)?.tags;
  } catch {
    return undefined; // the error text can quote the body, so it is not logged
  }
}

export async function POST(req: Request): Promise<Response> {
  const start = performance.now();
  const secret = process.env.REVALIDATE_SECRET;
  if (!secret) return answer(503, { error: "revalidate.disabled" });
  if (!constantTimeEqual(req.headers.get("authorization") ?? "", `Bearer ${secret}`)) {
    return answer(401, { error: "unauthorized" });
  }

  const tags = await readTags(req);
  const { ok, bad } = validateTags(tags);
  // Also for an oversized body: the worker's adapter retries every other error status.
  if (!ok) return answer(422, { error: "invalid_tags", bad });

  const valid = tags as string[];
  // Next.js 16: { expire: 0 } means the old page is never served again.
  for (const tag of valid) revalidateTag(tag, { expire: 0 });
  console.info(`revalidate: ${valid.length} tags in ${Math.round(performance.now() - start)}ms`);
  return answer(200, { revalidated: valid.length });
}

export function GET(): Response {
  return answer(405, { error: "method_not_allowed" }, { allow: "POST" });
}

// Next.js answers the other methods with 405 by itself, but OPTIONS with 204.
export const OPTIONS = GET;
