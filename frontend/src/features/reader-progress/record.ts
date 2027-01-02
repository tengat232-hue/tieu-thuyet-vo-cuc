/** The last place in a story, as this browser knows it. UI-06 reads the same records. */
export type PlaceRecord = {
  storyId: string;
  slug: string;
  title: string;
  chapterNumber: number;
  paragraphId: string;
  /** Counted from 0: where to go when the paragraph is gone. */
  index: number;
  /** When it was read, not when it was stored or sent. */
  at: string;
  /** The server has it. */
  saved: boolean;
};

const PREFIX = "vc_progress:";
const MOST = 200;
const SHAPE: Record<keyof PlaceRecord, string> = {
  storyId: "string",
  slug: "string",
  title: "string",
  chapterNumber: "number",
  paragraphId: "string",
  index: "number",
  at: "string",
  saved: "boolean",
};

function read(key: string): PlaceRecord | null {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null") as Record<string, unknown> | null;
    const good = value && Object.entries(SHAPE).every(([field, type]) => typeof value[field] === type);
    return good && Date.parse(String(value.at)) ? (value as PlaceRecord) : null;
  } catch {
    return null;
  }
}

export const readRecord = (storyId: string) => read(PREFIX + storyId);

export function writeRecord(record: PlaceRecord): void {
  try {
    const own = PREFIX + record.storyId;
    localStorage.setItem(own, JSON.stringify(record));
    const others = Object.keys(localStorage).filter((key) => key.startsWith(PREFIX) && key !== own);
    if (others.length < MOST) return;
    const age = (key: string) => Date.parse(read(key)?.at ?? "") || 0;
    others.sort((a, b) => age(a) - age(b));
    for (const key of others.slice(MOST - 1)) localStorage.removeItem(key);
  } catch {
    // Without storage the place is not kept.
  }
}
