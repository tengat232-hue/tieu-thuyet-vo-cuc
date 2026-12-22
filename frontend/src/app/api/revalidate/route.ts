import { revalidateTag } from "next/cache";
import { constantTimeEqual, validateTags } from "../../../lib/revalidate/validate";

export const dynamic = "force-dynamic";

export async function POST(req: Request): Promise<Response> {
  const started = performance.now();
  const secret = process.env.REVALIDATE_SECRET;
  if (!secret) {
    return Response.json({ error: "revalidate.disabled" }, { status: 503 });
  }
  const auth = req.headers.get("authorization") ?? "";
  const expected = `Bearer ${secret}`;
  if (!constantTimeEqual(auth, expected)) {
    return Response.json({ error: "unauthorized" }, { status: 401 });
  }
  const body = (await req.json()) as { tags?: unknown };
  const result = validateTags(body?.tags);
  if (!result.ok) {
    return Response.json({ error: "invalid_tags", bad: result.bad }, { status: 422 });
  }
  const tags = body.tags as string[];
  for (const tag of tags) {
    revalidateTag(tag, { expire: 0 });
  }
  const durationMs = Math.round(performance.now() - started);
  console.info(`revalidated ${tags.length} tags in ${durationMs}ms`);
  return Response.json({ revalidated: tags.length }, { status: 200 });
}

export async function GET(): Promise<Response> {
  return Response.json({ error: "method_not_allowed" }, { status: 405 });
}
