import { browserApi, onSessionEnd } from "../../lib/api/browser";
import { clearHint, hasHint } from "../../lib/auth/hint";
import { readRecord, writeRecord, type PlaceRecord } from "./record";

const EVERY_MS = 60_000;

const message = ({ chapterNumber, paragraphId }: PlaceRecord) => ({
  chapterNumber,
  paragraphId,
  at: new Date().toISOString(),
});
const textOf = (record: PlaceRecord) => JSON.stringify([record.chapterNumber, record.paragraphId]);

export type Sync = { send: (now?: boolean) => void; stop: () => void };

/**
 * Keeps the server informed; the record in the browser is the only state. Loaded for members only.
 * `adopt` is called when the server knows another place in this chapter.
 */
export function startSync(storyId: string, chapterNumber: number, adopt: (paragraphId: string) => void): Sync {
  let lastSent = -Infinity;
  /** On its way, and what the server will never take. */
  let flying: string | null = null;
  let refused: string | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;

  const waiting = () => {
    const record = readRecord(storyId);
    return record && !record.saved && hasHint() && textOf(record) !== refused ? record : null;
  };

  /** `now`: leaving, or the line is back. */
  async function send(now = false): Promise<void> {
    clearTimeout(timer);
    const record = waiting();
    if (stopped || !record) return;
    const text = textOf(record);
    if (flying !== null && (!now || flying === text)) return;
    const wait = lastSent + EVERY_MS - Date.now();
    if (!now && wait > 0) {
      timer = setTimeout(() => void send(), wait);
      return;
    }
    flying = text;
    lastSent = Date.now();
    const result = await browserApi.put("/api/v1/me/progress/{storyId}", message(record), {
      params: { storyId },
      keepalive: true,
    });
    if (flying === text) flying = null;
    if (result.ok) {
      const current = readRecord(storyId);
      if (current && textOf(current) === text) writeRecord({ ...current, saved: true });
    } else {
      const { status } = result.error;
      const again = status === 0 || status === 408 || status === 429 || status >= 500;
      if (!again) refused = text;
    }
    await send();
  }

  async function open() {
    const before = readRecord(storyId);
    if (before && !before.saved) await send(true);
    const result = await browserApi.get("/api/v1/me/story-state/{storyId}", { storyId });
    if (stopped || !result.ok) return;
    const { chapterNumber: chapter, paragraphId } = result.data;
    const record = readRecord(storyId);
    if (record && !record.saved) return;
    if (chapter !== chapterNumber || !paragraphId) return;
    if (record?.chapterNumber !== chapter || record.paragraphId !== paragraphId) adopt(paragraphId);
  }

  const online = () => void send(true);
  window.addEventListener("online", online);
  const forget = onSessionEnd(clearHint);
  void open();
  return {
    send: (now) => void send(now),
    stop: () => {
      stopped = true;
      clearTimeout(timer);
      window.removeEventListener("online", online);
      forget();
    },
  };
}
