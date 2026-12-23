/**
 * The page cache of Next.js, kept on disk (M0-17a). Next.js creates one CacheHandler per request,
 * so everything except the start time of that request lives at module level.
 *
 * The rule for every doubt (unreadable file, damaged or lost journal, a clock that went back):
 * the page counts as missing. It is rendered again, which costs little; a hidden chapter that
 * comes back costs a lot.
 */
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { setImmediate as nextTurn } from "node:timers/promises";
import v8 from "node:v8";

const JOURNAL = "tags.log";
const ENTRY_NAME = /^[0-9a-f]{64}$/;
const FOLDER_NAME = /-(no)?index$/;
const DIGEST_BYTES = 32;
const DEFAULT_LIMIT_MB = 2048;
const PROTECTED_SHARE = 0.8;
const MINUTE = 60_000;
/** Tags this much older than every file are forgotten; file times are not exact. */
const JOURNAL_MARGIN = 5_000;

/** Tag → time of its last revalidation. Never emptied, so that it outlives a folder that is lost. */
const tags = new Map();
/** Entries up to this time are missing: their tags may be among those the journal has forgotten. */
let horizon = 0;
/** @type {Store | undefined} */
let store;
/** The time of the first attempt to open the folder; renders may be running since then. */
let runningSince;
let othersRemoved = false;
let retryAt = 0;
let quietUntil = 0;

/** The clock of Next.js: it never goes back while the process runs. */
function now() {
  return Math.floor(performance.timeOrigin + performance.now());
}

/** The error text can quote a page, so only the code or the name is logged. */
function report(error, effect = "pages that cannot be stored are rendered again") {
  if (now() < quietUntil) return;
  quietUntil = now() + MINUTE;
  console.warn(`page cache: ${error.code ?? error.name}, ${effect}`);
}

function removeFile(file) {
  try {
    fs.rmSync(file, { force: true });
  } catch (error) {
    report(error);
  }
}

function sha256(data) {
  return createHash("sha256").update(data).digest();
}

/** v8 stores a Vietnamese string with two bytes for each letter, twice the size of the page. */
function encode(entry) {
  const { value } = entry;
  const small = typeof value.html === "string" ? { ...value, html: Buffer.from(value.html) } : value;
  const body = v8.serialize({ ...entry, value: small });
  return Buffer.concat([sha256(body), body]);
}

/** Throws for a file that is not exactly what `encode` made. */
function decode(file) {
  const body = file.subarray(DIGEST_BYTES);
  if (!sha256(body).equals(file.subarray(0, DIGEST_BYTES))) throw new Error("damaged entry");
  const entry = v8.deserialize(body);
  if (entry.value.html) entry.value.html = entry.value.html.toString();
  return entry;
}

const isRevalidated = (names, lastModified) => [...names].some((tag) => tags.get(tag) >= lastModified);

const journalLine = (...fields) => `${JSON.stringify(fields)}\n`;

/** One folder with one file per entry, the tag journal, and the index of both in memory. */
class Store {
  /** Segmented LRU: name → { size, time }, the oldest use first. */
  trial = new Map();
  protected = new Map();
  protectedBytes = 0;
  bytes = 0;
  /** Files being written. They count from the start, so the limit also holds during a write. */
  pendingBytes = 0;
  journalBytes = 0;
  journalBroken = false;
  flushing = undefined;
  writes = 0;

  /** Reads the folder. Throws when the folder or its journal cannot be trusted or written. */
  constructor(folder, limit) {
    this.folder = folder;
    this.limit = limit;
    this.journal = path.join(folder, JOURNAL);
    fs.mkdirSync(folder, { recursive: true });

    const files = [];
    for (const name of fs.readdirSync(folder)) {
      const file = path.join(folder, name);
      if (ENTRY_NAME.test(name)) {
        const { size, mtimeMs } = fs.statSync(file);
        files.push({ name, size, time: mtimeMs });
      } else if (name.endsWith(".old")) {
        removeInBackground(file);
      } else if (name !== JOURNAL) {
        fs.rmSync(file, { recursive: true, force: true });
      }
    }
    files.sort((a, b) => a.time - b.time);
    this.readJournal(files);
    for (const { name, size, time } of files) this.put(name, size, time);
    this.newest = files.at(-1)?.time ?? 0;
  }

  // ---- tags

  readJournal(files) {
    let text = "";
    try {
      text = fs.readFileSync(this.journal, "utf8");
    } catch (error) {
      if (files.length > 0) throw error; // pages without their journal
    }
    const lines = text.split("\n");
    if (lines.pop() !== "") throw new Error("the last line of the tag journal is cut off");
    let forgotten = 0;
    for (const line of lines) {
      const [time, tag] = JSON.parse(line);
      if (!(time > 0)) throw new Error("unknown line in the tag journal");
      if (tag === undefined) forgotten = time;
      else tags.set(tag, Math.max(time, tags.get(tag) ?? 0));
    }

    const oldest = Math.min(files[0]?.time ?? Infinity, runningSince ?? Infinity) - JOURNAL_MARGIN;
    for (const [tag, time] of tags) {
      if (time >= oldest) continue;
      tags.delete(tag);
      forgotten = Math.max(forgotten, time);
    }
    horizon = files.length > 0 ? forgotten : 0;
    this.writeJournal();
  }

  writeJournal() {
    let text = horizon > 0 ? journalLine(horizon) : "";
    for (const [tag, time] of tags) text += journalLine(time, tag);
    const tmp = `${this.journal}.tmp`;
    fs.writeFileSync(tmp, text, { flush: true });
    fs.renameSync(tmp, this.journal);
    this.journalBytes = Buffer.byteLength(text);
    this.journalBroken = false;
  }

  /** Everything before the return is synchronous: Next.js answers without waiting for a promise. */
  saveTags(names, time) {
    const text = names.map((tag) => journalLine(time, tag)).join("");
    try {
      if (this.journalBroken) throw new Error("incomplete journal");
      // Without O_CREAT: a journal that somebody deleted must not start again without its old lines.
      fs.appendFileSync(this.journal, text, { flag: fs.constants.O_WRONLY | fs.constants.O_APPEND });
      this.journalBytes += Buffer.byteLength(text);
      this.flushJournal();
    } catch {
      this.repairJournal();
    }
    if (this.newest > time) this.removeNewerThan(time);
  }

  /** Writes the journal again from memory. If that fails too, there is none, and a restart trusts no page. */
  repairJournal() {
    try {
      this.writeJournal();
    } catch (error) {
      this.journalBroken = true;
      removeFile(this.journal);
      this.failed(error);
    }
  }

  /** The append survives a crash of the process; this makes it survive a power cut a moment later. */
  flushJournal() {
    this.flushing ??= fs.promises
      .open(this.journal, "r+")
      .then(async (file) => {
        this.flushing = undefined; // a later line needs its own flush
        await file.sync().finally(() => file.close());
      })
      .catch(() => {
        this.flushing = undefined;
      });
  }

  /** The clock went back between two runs: these pages would look newer than the revalidation. */
  removeNewerThan(time) {
    for (const segment of [this.trial, this.protected]) {
      for (const [name, entry] of segment) if (entry.time > time) this.remove(name);
    }
    this.newest = 0;
  }

  // ---- index

  find(name) {
    return this.trial.get(name) ?? this.protected.get(name);
  }

  forget(name) {
    const entry = this.find(name);
    if (!entry) return;
    this.bytes -= entry.size;
    if (this.protected.delete(name)) this.protectedBytes -= entry.size;
    else this.trial.delete(name);
  }

  remove(name) {
    this.forget(name);
    removeFile(path.join(this.folder, name));
  }

  /** A new entry goes to trial; a new version of an entry stays in the segment of the old one. */
  put(name, size, time) {
    const isProtected = this.protected.has(name);
    this.forget(name);
    this.trial.set(name, { size, time });
    this.bytes += size;
    if (isProtected) this.protect(name);
  }

  /** Counts a use. The entry may have been evicted while its file was read. */
  protect(name) {
    const entry = this.find(name);
    if (!entry) return;
    if (this.protected.delete(name)) this.protectedBytes -= entry.size;
    this.trial.delete(name);
    this.protected.set(name, entry);
    this.protectedBytes += entry.size;
    while (this.protectedBytes > this.limit * PROTECTED_SHARE) {
      const [oldest, demoted] = this.protected.entries().next().value;
      this.protected.delete(oldest);
      this.protectedBytes -= demoted.size;
      this.trial.set(oldest, demoted);
    }
  }

  // ---- files

  async makeRoom() {
    for (let removed = 1; this.journalBytes + this.bytes + this.pendingBytes > this.limit; removed++) {
      const oldest = this.trial.keys().next().value ?? this.protected.keys().next().value;
      if (oldest === undefined) return;
      this.remove(oldest);
      if (removed % 100 === 0) await nextTurn(); // after a restart with a lower limit there can be thousands
    }
  }

  async write(name, data, time) {
    if (this.journalBroken) this.repairJournal();
    if (this.journalBytes + this.pendingBytes + data.length > this.limit) return this.remove(name);
    const file = path.join(this.folder, name);
    const tmp = `${file}.${++this.writes}.tmp`; // numbered: two renders of one page can end together
    this.pendingBytes += data.length;
    try {
      await this.makeRoom();
      await fs.promises.writeFile(tmp, data);
      await fs.promises.utimes(tmp, time / 1000, time / 1000);
      // The rename, the index and every removal are synchronous, so they always agree.
      fs.renameSync(tmp, file);
      this.put(name, data.length, time);
    } catch (error) {
      removeFile(tmp);
      this.remove(name); // the old version is outdated, and a full disk needs the space
      this.failed(error);
    } finally {
      this.pendingBytes -= data.length;
    }
    await this.makeRoom(); // the journal may have grown meanwhile
  }

  /** Somebody may have deleted the folder to empty the cache: the next call then makes a new one. */
  failed(error) {
    report(error);
    if (store === this && !fs.existsSync(this.folder)) store = undefined;
  }
}

function removeInBackground(folder) {
  fs.promises.rm(folder, { recursive: true, force: true }).catch((error) => report(error));
}

/**
 * Pages of another build or of the other `robots` setting. They move out of the way at once;
 * deleting gigabytes takes seconds, and no request waits for it.
 */
function removeOtherFolders(root, folder) {
  for (const name of fs.readdirSync(root)) {
    const other = path.join(root, name);
    // Only names that this file makes: a wrong VOCUC_PAGE_CACHE_DIR must not delete anything else.
    if (other === folder || !FOLDER_NAME.test(name)) continue;
    const old = path.join(folder, `${name}.${now()}.old`);
    fs.renameSync(other, old);
    removeInBackground(old);
  }
}

function limitBytes() {
  const megabytes = Number.parseFloat(process.env.VOCUC_PAGE_CACHE_MB ?? "");
  return (megabytes >= 0 ? megabytes : DEFAULT_LIMIT_MB) * 1024 * 1024;
}

/**
 * The store, or undefined while the folder cannot be used; that is tried again after a minute.
 * `cwd` is a parameter because `next build` reads this file for paths: with `process.cwd()` in
 * them it copies the whole project into the standalone output.
 */
function openStore(cwd) {
  if (store || now() < retryAt) return store;
  try {
    const root = path.resolve(cwd, process.env.VOCUC_PAGE_CACHE_DIR || ".next/cache/pages");
    const build = fs.readFileSync(path.join(cwd, ".next/BUILD_ID"), "utf8").trim();
    const robots = process.env.VOCUC_PUBLIC_INDEXABLE === "true" ? "index" : "noindex";
    const folder = path.join(root, `${build}-${robots}`);
    let opened;
    try {
      opened = new Store(folder, limitBytes());
    } catch (error) {
      report(error, "the stored pages cannot be trusted and are deleted");
      fs.rmSync(folder, { recursive: true, force: true });
      opened = new Store(folder, limitBytes());
    }
    // Once: if two servers ever overlap, the old one must not delete the pages of the new one.
    // An error counts: a folder that stays could be used again later, without the tags of today.
    if (!othersRemoved) removeOtherFolders(root, folder);
    othersRemoved = true;
    store = opened;
  } catch (error) {
    retryAt = now() + MINUTE;
    report(error);
  }
  runningSince ??= now();
  return store;
}

export default class CacheHandler {
  #isOff;
  #startedAt;

  constructor(options) {
    // `next build` starts many processes that would share the folder, and has no use for it.
    this.#isOff = Boolean(options?.dev) || process.env.NEXT_PHASE === "phase-production-build";
    // A render that began before a revalidation holds old data, however late it ends (#181).
    this.#startedAt = now();
  }

  async get(key, ctx) {
    const current = this.#isOff ? undefined : openStore(process.cwd());
    const name = sha256(key).toString("hex");
    const entry = current?.find(name);
    if (!entry) return null;

    let saved;
    try {
      saved = decode(await fs.promises.readFile(path.join(current.folder, name)));
    } catch {
      saved = undefined;
    }
    // No `await` from here on: a tag revalidated until now counts.
    const isUsable =
      saved?.lastModified <= now() && saved.lastModified > horizon && !isRevalidated(saved.tags, saved.lastModified);
    if (!isUsable) {
      if (current.find(name) === entry) current.remove(name); // unless a new version came meanwhile
      return null;
    }
    // The entry stays: a request with other tags can still use it.
    if (isRevalidated([...(ctx?.tags ?? []), ...(ctx?.softTags ?? [])], saved.lastModified)) return null;
    current.protect(name);
    return { value: saved.value, lastModified: saved.lastModified, cacheControl: saved.cacheControl };
  }

  async set(key, data, ctx) {
    const current = this.#isOff ? undefined : openStore(process.cwd());
    if (!current) return;
    const name = sha256(key).toString("hex");
    if (!data) return current.remove(name);

    const lastModified = this.#startedAt;
    const pageTags = data.headers?.["x-next-cache-tags"];
    // A set: v8 has two encodings for an array, so files of the same page would differ in size.
    const names = new Set([...(pageTags ? String(pageTags).split(",") : []), ...(ctx?.tags ?? [])]);
    let file;
    try {
      file = encode({ value: data, lastModified, cacheControl: ctx?.cacheControl, tags: names });
    } catch (error) {
      current.remove(name);
      return report(error);
    }
    await current.write(name, file, lastModified);
  }

  /** Every tag hides its pages at once; `durations` could only allow old pages for longer. */
  async revalidateTag(tagOrTags) {
    const names = [tagOrTags].flat();
    const current = this.#isOff ? undefined : openStore(process.cwd());
    const time = now();
    // Kept even without a folder: it may come back with old pages in it.
    for (const tag of names) tags.set(tag, time);
    current?.saveTags(names, time);
  }

  resetRequestCache() {}
}
