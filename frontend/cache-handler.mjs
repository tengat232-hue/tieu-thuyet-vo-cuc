/**
 * Page cache on disk (M0-17a): one directory per build, a size limit, segmented LRU.
 * Next.js creates a CacheHandler per request, so all state lives in `store`.
 */
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import { deserialize, serialize } from "node:v8";

const TAGS_HEADER = "x-next-cache-tags";
const TAGS_FILE = "tags.json";

/** v8 gives back plain byte arrays; Next.js expects Buffers. */
function revive(value) {
  if (value instanceof Uint8Array) return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
  if (value instanceof Map) return new Map([...value].map(([k, v]) => [k, revive(v)]));
  if (Array.isArray(value)) return value.map(revive);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, revive(v)]));
  }
  return value;
}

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
    this.ready = this.open();
  }

  report(error) {
    if (Date.now() - this.lastLog < 60_000) return;
    this.lastLog = Date.now();
    console.warn("page cache:", error.message);
  }

  async open() {
    try {
      const build = (await fs.readFile(path.join(process.cwd(), ".next/BUILD_ID"), "utf8")).trim();
      this.dir = path.join(this.root, build);
      await fs.mkdir(this.dir, { recursive: true });
      for (const name of await fs.readdir(this.root)) {
        if (name !== build) await fs.rm(path.join(this.root, name), { recursive: true, force: true });
      }
      const files = [];
      for (const name of await fs.readdir(this.dir)) {
        const file = path.join(this.dir, name);
        if (name === TAGS_FILE) this.tags = new Map(JSON.parse(await fs.readFile(file, "utf8")));
        else if (name.endsWith(".tmp")) await fs.rm(file, { force: true });
        else files.push({ name, stat: await fs.stat(file) });
      }
      files.sort((a, b) => a.stat.mtimeMs - b.stat.mtimeMs);
      for (const { name, stat } of files) this.add("trial", name, stat.size);
    } catch (error) {
      this.report(error);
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
      const oldest = (this.trial.size > 0 ? this.trial : this.protected).keys().next().value;
      this.remove(oldest);
      await fs.rm(path.join(this.dir, oldest), { force: true });
    }
  }

  /** Changes run one after the other; a failure is reported, never thrown. */
  change(work) {
    this.queue = this.queue.then(work).catch((error) => this.report(error));
    return this.queue;
  }

  async write(name, bytes) {
    const temporary = path.join(this.dir, `${name}.tmp`);
    await fs.writeFile(temporary, bytes);
    await fs.rename(temporary, path.join(this.dir, name));
  }
}

const store = new Store();
const nameOf = (key) => createHash("sha256").update(key).digest("hex");
const list = (tags) => (Array.isArray(tags) ? tags : tags ? [tags] : []);

export default class CacheHandler {
  async get(key, ctx = {}) {
    await store.ready;
    const name = nameOf(key);
    if (!store.trial.has(name) && !store.protected.has(name)) return null;
    let entry;
    let size;
    try {
      const bytes = await fs.readFile(path.join(store.dir, name));
      size = bytes.length;
      entry = revive(deserialize(bytes));
    } catch {
      await store.change(async () => {
        store.remove(name);
        await fs.rm(path.join(store.dir, name), { force: true });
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
    const lastModified = Math.floor(performance.timeOrigin + performance.now());
    await store.change(async () => {
      if (!data) {
        store.remove(name);
        await fs.rm(path.join(store.dir, name), { force: true });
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
    await store.ready;
    const now = Math.ceil(performance.timeOrigin + performance.now());
    for (const tag of list(tags)) store.tags.set(tag, now);
    await store.change(() => store.write(TAGS_FILE, JSON.stringify([...store.tags])));
  }

  resetRequestCache() {}
}
