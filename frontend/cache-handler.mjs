/**
 * Page cache on disk (M0-17a): one directory per build, a size limit, segmented LRU.
 * Next.js creates a CacheHandler per request, so all state lives in `store`.
 */
import { createHash } from "node:crypto";
import { appendFileSync } from "node:fs";
import fs from "node:fs/promises";
import path from "node:path";
import { deserialize, serialize } from "node:v8";

const TAGS_HEADER = "x-next-cache-tags";
const TAGS_FILE = "tags.log";

const tagLine = ([tag, time]) => `${JSON.stringify([tag, time])}\n`;

class Store {
  constructor() {
    this.root = path.resolve(process.cwd(), process.env.VOCUC_PAGE_CACHE_DIR || ".next/cache/pages");
    this.limit = Number(process.env.VOCUC_PAGE_CACHE_MB || 2048) * 1024 * 1024;
    // Insertion order is use order: the first key is the oldest.
    this.trial = new Map();
    this.protected = new Map();
    this.bytes = { trial: 0, protected: 0 };
    this.tags = new Map();
    this.lastLog = 0;
    this.queue = Promise.resolve();
    this.isReady = false;
    this.ready = this.open().then(() => {
      this.isReady = true;
    });
  }

  report(error) {
    if (Date.now() - this.lastLog < 60_000) return;
    this.lastLog = Date.now();
    console.warn("page cache:", error.message);
  }

  async open() {
    try {
      const id = await fs.readFile(path.join(process.cwd(), ".next/BUILD_ID"), "utf8");
      const build = `${id}-${process.env.VOCUC_PUBLIC_INDEXABLE === "true" ? "index" : "noindex"}`;
      this.dir = path.join(this.root, build);
      await fs.mkdir(this.dir, { recursive: true });
      for (const name of await fs.readdir(this.root)) {
        if (name !== build) await fs.rm(path.join(this.root, name), { recursive: true, force: true });
      }
      const files = [];
      for (const name of await fs.readdir(this.dir)) {
        const file = path.join(this.dir, name);
        if (name === TAGS_FILE) this.readTags(await fs.readFile(file, "utf8"));
        else if (name.endsWith(".tmp")) await this.unlink(name);
        else files.push({ name, stat: await fs.stat(file) });
      }
      files.sort((a, b) => a.stat.mtimeMs - b.stat.mtimeMs);
      for (const { name, stat } of files) this.add("trial", name, stat.size);
      const oldest = files[0]?.stat.mtimeMs ?? Infinity;
      for (const [tag, time] of this.tags) if (time < oldest - 5000) this.tags.delete(tag);
      await this.write(TAGS_FILE, [...this.tags].map(tagLine).join(""));
    } catch (error) {
      this.report(error);
    }
  }

  readTags(text) {
    for (const line of text.split("\n")) {
      try {
        const [tag, time] = JSON.parse(line);
        this.tags.set(tag, time);
      } catch {
        // The end of the file, or half a line after a crash.
      }
    }
  }

  add(segment, name, size) {
    this[segment].set(name, size);
    this.bytes[segment] += size;
  }

  remove(name) {
    for (const segment of ["trial", "protected"]) {
      const size = this[segment].get(name);
      if (size === undefined) continue;
      this[segment].delete(name);
      this.bytes[segment] -= size;
      return segment;
    }
    return null;
  }

  /** A second use protects an entry; the oldest protected entries go back to trial. */
  use(name, size) {
    this.remove(name);
    this.add("protected", name, size);
    while (this.bytes.protected > this.limit * 0.8) {
      const [oldest, bytes] = this.protected.entries().next().value;
      this.remove(oldest);
      this.add("trial", oldest, bytes);
    }
  }

  async evict() {
    while (this.bytes.trial + this.bytes.protected > this.limit * 0.98) {
      // Never empty here: the protected segment alone stays below the limit.
      const oldest = this.trial.keys().next().value;
      this.remove(oldest);
      await this.unlink(oldest);
    }
  }

  unlink(name) {
    return fs.rm(path.join(this.dir, name), { force: true });
  }

  /** Changes run one after the other; a failure is reported, never thrown. */
  change(work) {
    this.queue = this.queue.then(work).catch((error) => this.report(error));
    return this.queue;
  }

  async write(name, bytes, time) {
    const temporary = path.join(this.dir, `${name}.tmp`);
    await fs.writeFile(temporary, bytes);
    if (time) await fs.utimes(temporary, time / 1000, time / 1000);
    await fs.rename(temporary, path.join(this.dir, name));
  }
}

const store = new Store();
const nameOf = (key) => createHash("sha256").update(key).digest("hex");
const list = (tags) => (Array.isArray(tags) ? tags : tags ? [tags] : []);

const starts = new Map(); // wrong on purpose: the latest get of the key

export default class CacheHandler {
  async get(key, ctx = {}) {
    starts.set(key, Math.floor(performance.timeOrigin + performance.now()));
    await store.ready;
    const name = nameOf(key);
    if (!store.trial.has(name) && !store.protected.has(name)) return null;
    let entry;
    let size;
    try {
      const bytes = await fs.readFile(path.join(store.dir, name));
      size = bytes.length;
      entry = deserialize(bytes);
    } catch {
      await store.change(async () => {
        store.remove(name);
        await store.unlink(name);
      });
      return null;
    }
    const tags = [...entry.tags, ...list(ctx.tags), ...list(ctx.softTags)];
    if (tags.some((tag) => store.tags.get(tag) >= entry.lastModified)) return null;
    if (store.trial.has(name) || store.protected.has(name)) store.use(name, size);
    return { value: entry.value, lastModified: entry.lastModified, cacheControl: entry.cacheControl };
  }

  async set(key, data, ctx = {}) {
    await store.ready;
    const name = nameOf(key);
    const lastModified = starts.get(key) ?? Math.floor(performance.timeOrigin + performance.now());
    await store.change(async () => {
      if (!data) {
        store.remove(name);
        await store.unlink(name);
        return;
      }
      const header = data.headers?.[TAGS_HEADER];
      const tags = [...list(ctx.tags), ...(typeof header === "string" ? header.split(",") : [])];
      const bytes = serialize({ value: data, lastModified, cacheControl: ctx.cacheControl, tags });
      await store.write(name, bytes);
      const segment = store.remove(name) ?? "trial";
      store.add(segment, name, bytes.length);
      await store.evict();
    });
  }

  async revalidateTag(tags) {
    // No await once the directory is known: Next.js sends its answer without waiting for this promise.
    if (!store.isReady) await store.ready;
    const now = Math.ceil(performance.timeOrigin + performance.now());
    const lines = list(tags).map((tag) => [tag, now]);
    for (const [tag] of lines) store.tags.set(tag, now);
    try {
      appendFileSync(path.join(store.dir, TAGS_FILE), lines.map(tagLine).join(""));
    } catch (error) {
      store.report(error);
    }
  }

  resetRequestCache() {}
}
