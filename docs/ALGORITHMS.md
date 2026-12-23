# Algorithms and data structures

Status: accepted (owner, 2026-12-20) (ADR-044). Owner: chief engineer. Read the section for your module only. Proofs, derivations and parameter estimation: [ALGORITHMS-MATH.md](ALGORITHMS-MATH.md).

This project runs on a shared machine with a budget of 2.7 CPU and about 5.4 GB of RAM (DEPLOYMENT.md). Every hot path is therefore chosen by its cost, not by habit. Each choice below states the situation, the algorithm, its cost in O-notation **and in real numbers for this machine**, and the threshold at which to change it. A module spec that touches one of these situations cites the section here, and its tests check the stated property.

Contents:
1. Workload model
2. Capacity math
3. Text and Unicode
4. Storage layout
5. Indexes and query shapes
6. Counting reads
7. Search
8. Rankings
9. Recommendations
10. Caching
11. Rendering and payload
12. Rate limiting, retries, scheduling
13. Paragraph anchors across edits
14. Corrections to earlier docs
15. Decision summary

## 1. Workload model (the numbers everything else uses)

| Quantity | Value | Source / reasoning |
|---|---|---|
| Peak concurrent readers | 1,000 | REQUIREMENTS |
| Chapter length | ≈ 3,000 syllables ≈ 15 KB of text | genre norm; seed data uses the same |
| Reading speed (Vietnamese) | ≈ 250 syllables/min → **≈ 12 min per chapter** | |
| Page views per reader | one per ≈ 55 s on average | the pauses of the load test (M0-23): browsing and skimming are far more frequent than chapters read to the end |
| **Peak page views at our own server** | 1,000 / 55 s ≈ **18 views/s**; design burst **50 views/s** | owner decision 2026-12-23 (#122) |
| Peak page views with the CDN in front | 150 views/s | only behind the CDN, never a target for the server alone |
| Read beacons | 1,000 / 720 s ≈ **1.4/s** (burst 5/s) | one per finished chapter |
| Popularity | Zipf, exponent s ≈ 1 over stories; inside a story, chapter 1 and the latest chapter dominate | web fiction sites; seed manifest uses Zipf (M0-11) |
| Read : write ratio | ≥ 10,000 : 1 for chapter content | each chapter is written once, read thousands of times |

**Main consequence.** The content is read-mostly and Zipf-distributed, so the answer to almost every performance question is: compute once at write time, cache the result, and keep the reader path free of computation.

## 2. Capacity math

**Little's law** (L = λ·W) sizes every pool. The number of requests in flight equals the arrival rate times the time each one takes.
- Origin at the design burst of 50 views/s: with the cache classes of ALGORITHMS-MATH §1, nginx serves about 74–87% of requests; the rest (≈ 6–13 requests/s) are served by Next.js **from its ISR cache** (a file read, a few ms). Renders happen only after a change, in the background. At 13 requests/s × 5 ms plus about 1 render/s × 60 ms, L ≈ 0.13: one Next.js core is about 13% busy.
- API behind it: 5 requests/s × 15 ms gives 0.08 connections in flight. With bursts, autocomplete and logged-in traffic, plan for 10 times that, about 0.8.

**Queueing headroom (M/M/1).** Waiting time is W = S / (1 − ρ), where S is the service time and ρ the utilisation.

| ρ | W / S |
|---|---|
| 0.5 | 2 |
| 0.7 | 3.3 |
| 0.9 | 10 |

At ρ = 0.9, latency is ten times the service time. **Every CPU-bound component is therefore sized so that ρ ≤ 0.7 at the design burst**, and the "CPU > 70% for 10 min" alert (ADR-039) follows from this table. It is not an arbitrary number.

**Database connection pool.** Throughput peaks at roughly 2 × cores + spindles connections; more connections only add context switches and lock contention. PostgreSQL has about 1 core here, so the target is about 4 active connections.
- **API pool: 10** (async waits and transactions open during network I/O need some slack).
- **Worker pool: 4.**
- `max_connections` stays at 50.

This replaces the default of 20 in M0-03 (§14).

**nginx cache hit ratio.** Derived exactly in ALGORITHMS-MATH §1 (TTL cache theorem): a 30-second TTL serves only 20–43% under Zipf traffic. Hence long TTLs with event-driven refresh for chapter and story pages. `proxy_cache_lock` merges simultaneous misses, and Next.js keeps every rendered page on disk (§11), so a miss is a file read, not a render.

## 3. Text and Unicode

| Situation | Algorithm | Why |
|---|---|---|
| Every text input at the API boundary | **Unicode NFC** normalisation before validation and storage | "ế" can arrive as 1 code point or as 3; without NFC, lengths, slugs, search and uniqueness disagree. Cost is O(n) and negligible. (M0-28 already does this.) |
| Lengths | count Unicode scalar values after NFC | the user sees characters, not bytes |
| Search key / slug | `normalize_vi` = NFC → strip diacritics (đ→d) → lowercase → collapse spaces, **implemented once in Rust** | one implementation, so the index and the query can never disagree (§7) |
| Word count | count of whitespace-separated syllables | Vietnamese words are space-separated syllables; reading time = syllables / 250 per minute |
| Comparing strings for equality (handles, slugs) | normalised value in a `citext` / unique index | O(log n) uniqueness check |

## 4. Storage layout

| Situation | Decision | Math |
|---|---|---|
| Primary keys | UUIDv7 (ADR-010) | time-ordered keys append to the right edge of the B-tree, so page splits stay rare and hot pages stay in cache. Random UUIDv4 would touch about one random leaf per insert. |
| Chapter content (≈ 18 KB of JSON) | `jsonb` with **`COMPRESSION lz4`** (TOAST) | Vietnamese text compresses about 3:1. lz4 decompresses 3–5× faster than the default pglz at a similar ratio, and the read path is all decompression. 1M chapters × 18 KB / 3 ≈ 6 GB on disk instead of 18 GB. `jsonb` instead of `text` is acceptable because the API reads a chapter **once per render**, not once per reader (§11). |
| Story counters (reads, follows, ratings) | **separate narrow table `catalog.story_counters`** (story_id, reads_total, follows, rating_sum, rating_count, comments), `fillfactor 80` | Counters change every 60 s for active stories. On the wide `stories` row, each update copies about 1–2 KB, including the synopsis and the search vector. On a 60-byte row it copies 60 bytes. With free space on each page, PostgreSQL can make **HOT updates**: no index changes and little bloat. |
| Daily or hourly time series | partitioned by day; retention by `DROP PARTITION` | deleting old rows with `DELETE` costs O(rows) plus vacuum; dropping a partition is O(1) |
| Immutable revisions | append-only table, never updated | no bloat; old revisions can be pruned later by keeping one revision in 10 after 90 days |
| Covers and images | stored as files at fixed widths, never in the database | §11 |

## 5. Indexes and query shapes

| Query | Index | Cost |
|---|---|---|
| Chapter by (story, number) | unique B-tree `(story_id, number)` | O(log n), 3–4 page reads |
| Table of contents | B-tree `(story_id, number) INCLUDE (title, published_at, word_count) WHERE state='published'` | **index-only scan**: the chapter table and its TOASTed content are never touched. Pages are addressed by number range (`number BETWEEN 101 AND 200`), so each page is stable and cacheable. |
| Lists (latest, by genre, comments) | **keyset pagination** on `(sort_key, id)`; never `OFFSET` | `OFFSET k` costs O(k) because the skipped rows are still read; keyset costs O(log n + page) at any depth |
| Visible stories | partial indexes `WHERE review_state='approved' AND deleted_at IS NULL` | the index holds only rows that can be served |
| Append-only logs (audit, read_dedupe partitions, jobs history) | **BRIN** on the timestamp | about 1/1000 the size of a B-tree for physically ordered data; good enough for range scans |
| Job claim | partial index `(run_at) WHERE done_at IS NULL AND dead_at IS NULL` + `SKIP LOCKED` | O(log n); the index contains only pending jobs |
| Flushing counter deltas | one `UPDATE … FROM (VALUES …)` per flush, **rows sorted by key** | turns N reads into one statement over the distinct stories. Taking locks in key order makes deadlocks impossible between concurrent flushes. |

## 6. Counting reads (exact, cheap)

REQUIREMENTS asks for correct counts under concurrency, so exact counting is used and sketches are not.

1. **Dedupe key:** 16 bytes, the first 128 bits of a SHA-256 hash (M0-31).
   - Birthday bound: with n = 10⁶ beacons a day, the collision probability is about n² / 2¹²⁹ ≈ 10⁻²⁷, which is zero for our purposes.
   - 16 bytes instead of 32 halves the size of the index.
2. **In memory:** a `HashMap<(story, chapter), delta>` together with a `HashSet<dedupe key>` per flush window. With 5 beacons/s over 60 s, that is at most 300 entries, under 50 KB.
3. **In the database:** `INSERT … ON CONFLICT DO NOTHING RETURNING` into the day partition of `read_dedupe`. Only the rows actually inserted are counted. Duplicates across flushes and across API copies are resolved by the unique key, not by memory.
4. **Size:** 1.4/s × 86,400 ≈ 120,000 rows a day × about 60 bytes with the index ≈ 7 MB a day. Two days are kept, so this is negligible.
5. **Why not a Bloom filter or HyperLogLog:**
   - a Bloom filter in front of the database saves only about 1 insert per second;
   - HyperLogLog counts are about 1.6% off with 4 KB per counter.

   Both trade correctness for savings we don't need. HyperLogLog is reserved for "unique readers per month" in analytics (ADR-042) if that is ever wanted.
6. **Anti-inflation** (Release 1, epic E1). M0 counts every deduplicated beacon, sent after 80% scroll **or** 30 s per 1,000 words. In Release 1, together with public rankings, the first rule below replaces that one (owner decision 2026-12-23, #122):
   - a beacon counts only after 80% scroll **and** a dwell time of at least max(20 s, syllables / 1,500 per min), which is six times faster than a fast reader;
   - each viewer key counts at most 60 reads per hour. **This is no defence on its own:** a client can ask for a new key with every request, so rankings also limit what one IP prefix adds per chapter and day (#124, specified with E8);
   - the excess is dropped silently, so bots learn nothing.

## 7. Search

| Step | Decision |
|---|---|
| Document | `stories.search_doc tsvector`, **written by the catalog application** (not a generated column) from the Rust `normalize_vi` of title (weight A), pen name (B), tags (C) and synopsis (D), using the `simple` configuration |
| Query | `normalize_vi(q)` in Rust, then a query built with `to_tsquery('simple', …)`, because `websearch_to_tsquery` has no prefix matching: all words must match, the last one as a prefix (`:*`) |
| Index | GIN on `search_doc` (built with `fastupdate=on`); GIN `gin_trgm_ops` on `title_norm` |
| Typo fallback | used when full-text search returns fewer than 5 results. **Each word** of the query is compared with the words of the title, and a minimum share of the words must match (ALGORITHMS-MATH §9) |
| Ranking | `final = text × (1 + 0.5·pop) × (1 + 0.2·fresh)` |

The ranking terms:
- **text** = `ts_rank_cd(search_doc, query, 32)`, where normalisation 32 maps the score into [0, 1). The weights are {D 0.1, C 0.2, B 0.4, A 1.0}.
- **pop** = log(1 + reads_30d) / log(1 + max reads_30d), in [0, 1].
- **fresh** = 2^(−days since last chapter / 30), a 30-day half-life.
- An exact title match always ranks first.
- The factors are multiplicative with a floor of 1, so an unpopular story that matches exactly is never multiplied to zero.

Why the document is written by the application:
1. PostgreSQL generated columns cannot read other tables, and the pen name and the tags live in other tables.
2. `unaccent()` is not `IMMUTABLE`, so it cannot be used in a generated column or in an index expression.
3. One Rust normalisation for both the index and the query removes a whole class of "the index says X, the query says Y" bugs.

Cost: GIN lookup O(k log n). Target: under 10 ms at 50,000 stories. Not measured yet; the E5 pack measures it, ranking included, because `ts_rank_cd` reads the document of every match.

**Autocomplete (the highest-traffic search: one request per keystroke).** It is served from memory in the API, without the database:
- **What it stores:** an array of `(title_norm, story_id, popularity)` sorted by `title_norm`. It is rebuilt every 5 minutes and on `catalog.story_*` events. At 50,000 stories × about 60 bytes ≈ 3 MB.
- **Lookup:**
  1. A binary search finds the range of entries that start with the prefix, in O(log n), about 16 comparisons. Each title has one entry per word start, so "cuc" finds "Vô Cực"; matches at the start of the title and matches with the right accents rank higher.
  2. The top 8 by popularity come from a bounded heap over that range.
- **Short prefixes:** the range can be large, so the top 8 for every prefix of 1–2 normalised characters is precomputed. That is at most 37² ≈ 1,400 lists.
- **Result:** answers in microseconds instead of milliseconds, and it keeps about 95% of search traffic away from PostgreSQL.
- **Multiple API copies:** each copy holds its own derived index, rebuilt from the database (ADR-027 allows rebuildable caches).

**When to change:** past 50,000 stories, or search p95 above 200 ms → the Meilisearch adapter behind the same port (ARCHITECTURE §9).

## 8. Rankings

All rankings are computed by the worker every 10 minutes into `ranking_snapshots`. They are never computed on a reader's request.

**Hot:** an exponentially decayed score with a 12-hour half-life, stored as five log-domain sums per story and updated in O(1) at each flush. The order changes only when events arrive, and weights apply at query time. Derivation, bounds and tests: ALGORITHMS-MATH §3. No hourly table is needed.

**Weekly / monthly:** sums over `story_stats_daily`, using the same weights as hot.

**Top-rated (Bayesian average):** `score = (C·m + Σratings) / (C + n)`, where m is the site-wide mean rating and C is estimated nightly by empirical Bayes, clamped to [3, 50] (ALGORITHMS-MATH §4).
- A story with 2 five-star ratings does not outrank one with 500 ratings averaging 4.8.
- It is computed in O(1) from `rating_sum` and `rating_count`.

**Comment ordering:**
- "Newest" = keyset on `(created_at, id)`.
- "Top" = **Wilson score lower bound** at 95% on (likes, likes + reports + 1). With p̂ the observed share of likes and n the number of votes:

  `(p̂ + z²/2n − z·√(p̂(1−p̂)/n + z²/4n²)) / (1 + z²/n)`, with z = 1.96.

  A comment with 3 likes out of 3 does not outrank one with 95 out of 100. It is stored as a column and updated with the like counter.

**Movement:** `previous_rank − rank`, taken from the previous snapshot by a join on story_id.

## 9. Recommendations ("readers of this also read")

Item-to-item collaborative filtering, run nightly by the worker at 03:00 Vietnam time.

1. **Input:** for each logged-in reader, the set of stories read in the last 90 days, **capped at the 50 most recent stories**.
2. **Counting co-reads:** a sparse `HashMap<(story_a, story_b), u16>` over the pairs inside each reader's set.
   - Cost per reader is k(k−1)/2, at most 1,225 pairs.
   - Pairs with a co-read count below 3 are dropped.
   - Memory is capped at 2,000,000 pairs, about 32 MB, inside the worker's 384 MB. On overflow, pairs with a count of 1 are evicted.
3. **Similarity:** cosine on binary vectors, `co(a,b) / √(readers_a · readers_b)`, shrunk toward 0 for small samples by multiplying by `co / (co + 10)`.
4. **Blend:** `0.7·cf + 0.3·same_genre_hot`.
   - New stories with no co-reads use **tag Jaccard similarity** `|T_a ∩ T_b| / |T_a ∪ T_b|` blended with the genre's hot list.
5. **Output:** the top 10 per story into `story_recommendations`.
   - Partial results are written in batches of 1,000 stories, so a crash loses at most one batch.

Cost at 100,000 readers ≈ 10⁸ hash operations at worst, about 1–2 minutes on one core at night.

**When to change:** if a nightly run takes more than 15 minutes → an approximate method (MinHash plus locality-sensitive hashing), or embeddings behind the `Recommender` port.

## 10. Caching

| Layer | Algorithm | Notes |
|---|---|---|
| In-process (API) | **W-TinyLFU** (`moka` crate), size-weighted, 64 MB total | Under Zipf traffic it reaches a higher hit ratio than LRU at the same size, and it resists scans: a crawler walking every story does not flush the hot set. |
| Cache miss | **single-flight**: `moka::get_with` coalesces concurrent loaders | 100 simultaneous misses → 1 database query (prevents a cache stampede) |
| TTL | ±10% **random jitter** | entries filled at the same moment do not all expire at the same moment |
| nginx | `proxy_cache_lock on` + `use_stale updating` (M0-21) | one request goes upstream per key while the others get the stale copy |
| Redis (ADR-027, later) | **probabilistic early refresh (XFetch)**: refresh when `now − δ·β·ln(U) ≥ expiry`, where δ is the recompute time, β = 1 and U is uniform on (0, 1] | prevents stampedes across processes without locks |
| Cache keys and tags | id-based (INTEGRATION §8) | a slug change never leaves a stale entry behind |

## 11. Rendering and payload

**Render once, serve many.**
- Story and chapter pages use ISR (ADR-004) with on-demand revalidation by tag.
- Next.js keeps rendered pages on disk:
  - 50,000 chapters × about 40 KB of HTML ≈ 2 GB;
  - `cacheMaxMemorySize` = 64 MB holds the hottest pages in memory.
- The cost of serving a chapter is therefore one render per publish or edit, not one per reader.
- A publish expires at most 3 chapter pages (the new one and its published neighbours), whatever the length of the story. *Calculated* with the assumed 60 ms per render, for a story of 1,000 chapters: 3 × 60 ms = 0.18 CPU-seconds, against 60 CPU-seconds on the 1-CPU `web` container if every chapter page expired and was read again.

**Compress once.**
- The response is compressed by the upstream (Next.js gzip for HTML, the API's gzip or brotli for JSON). nginx stores the **compressed** bytes in its micro-cache, one gzip copy per page (M0-21), and never recompresses on a hit.
- Recompressing in nginx on every hit would cost about 1 ms of CPU for every 15 KB. At 50 views/s that wastes 5% of the shared core.
- `gunzip on` covers the rare client without gzip.
- Cloudflare adds brotli at the edge later.

**Zero JavaScript for text.**
- Chapter text is a React Server Component: its HTML is not hydrated, and no text appears in the JavaScript payload.
- Client islands are limited to the read beacon, reader settings and comments, and are loaded on interaction.
- Expected payload: about 15 KB of text → about 5 KB gzipped HTML, plus the island JavaScript within the budget (M0-13).

**Mark rendering.**
- `splitMarks` turns overlapping mark spans into non-overlapping segments by a sweep over the sorted boundary points, in O(m log m) for m marks per paragraph (M0-14).

**Images.**
- Encoded once at upload by the worker into fixed widths of 160, 320 and 640 px, as AVIF (quality about 50, speed 6) with a WebP fallback.
- Served by nginx with `immutable` caching and a content-hash file name, so they never need revalidating.
- Placeholder: the image's **dominant colour (3 bytes)** stored in the database and used as the CSS background. It costs zero decode time; a blurhash would cost CPU on cheap phones.

**Fonts.**
- Noto Serif Display is **subset** to Latin plus the Vietnamese ranges (U+0000-00FF, U+0102-0103, U+0110-0111, U+0128-0129, U+0168-0169, U+01A0-01A1, U+01AF-01B0, U+1EA0-1EF9, U+20AB) in WOFF2, about 35 KB instead of more than 200 KB, and loaded with `font-display: swap`.

## 12. Rate limiting, retries, scheduling

| Situation | Algorithm | Why |
|---|---|---|
| Rate limits per key (ADR-009) | **GCRA** (generic cell rate algorithm, `governor` crate) | one 8-byte "theoretical arrival time" per key instead of the two fields of a token bucket; O(1) per check; exact burst semantics |
| Rate-limit key table | bounded map with TinyLFU eviction, at most 100,000 keys (≈ 3 MB) | an attack spreading over many IPs cannot exhaust memory |
| Job retries | full jitter: uniform on `[0, min(2^attempt × 5 s, 1 h)]` (M0-05, ALGORITHMS-MATH §11) | after a shared outage, jitter spreads the retries out instead of sending them all at once |
| Scheduled heavy jobs | rankings every 10 min at a random offset, recommendations at 03:00, partitions at 00:05 Vietnam time | heavy jobs never overlap each other or peak reading hours (19:00–24:00) |
| Password hashing | Argon2id, at most 4 at once (BACKEND §3) | about 19 MiB each → at most 76 MiB; login bursts queue instead of exhausting memory |

## 13. Paragraph anchors across edits (paragraph comments)

Paragraph comments (Release 1) point to a `ParagraphId` and character offsets inside it. When an author edits a chapter, comments must stay on the right paragraph.

1. **The editor keeps ids:** an edited paragraph keeps its id, and only new paragraphs get new ids. This handles the normal case.
2. **Pasted or imported text has no ids.** The server then matches paragraphs between the old and new revision:
   1. a **longest common subsequence (Myers diff)** on paragraph hashes keeps the ids of unchanged paragraphs, in O((N + M)·D) where D is the number of differences;
   2. each new paragraph left unmatched takes the id of the unmatched old paragraph in the same gap if their trigram similarity is at least 0.6;
   3. everything else gets a new id.
3. **Character offsets** inside a changed paragraph are re-anchored by locating the quoted text (stored with the comment, at most 120 characters) with a bounded fuzzy match. If it is not found, the comment keeps the paragraph and drops the highlight.
4. **Comments on deleted paragraphs** move to the chapter level with a "đoạn đã được sửa" label.

## 14. Corrections to earlier docs found by this review

| Doc | Was | Now | Reason |
|---|---|---|---|
| DATA-MODEL `stories` | `search` tsvector generated through `unaccent`, from pen name and tags | `search_doc` tsvector + `title_norm`, written by catalog from Rust `normalize_vi` | a generated column cannot read other tables, and `unaccent` is not IMMUTABLE, so the original migration would not run (§7) |
| DATA-MODEL `stories` | counters on the stories row | `catalog.story_counters`, a narrow table with fillfactor 80 | HOT updates; no rewrite of the wide row (§4) |
| DATA-MODEL `chapter_revisions.content` | jsonb | jsonb `COMPRESSION lz4` | faster decompression on the read path (§4) |
| DATA-MODEL `story_counters` | — | + decayed hot sums (`hot_l_*`, f64) and `rating_sq_sum` | O(1) hot ranking and empirical Bayes (ALGORITHMS-MATH §3, §4) |
| BACKEND §7 | in-process LRU | W-TinyLFU (moka) + single-flight + TTL jitter | §10 |
| M0-03 | `VOCUC_DB_POOL` default 20 | default 10 (serve) / 4 (worker) | §2 |
| M0-26 | content jsonb, plain indexes | `COMPRESSION lz4`; table-of-contents index with `INCLUDE` | §4, §5 |
| M0-21 | — | nginx stores upstream-compressed responses and does not recompress (`gzip off` for proxied content, `gunzip on`) | §11 |

## 15. Decision summary

Hot paths in one table:

| Path | Per request | Work moved elsewhere |
|---|---|---|
| Read a chapter | nginx cache or Next.js disk cache: O(1) file read | render at publish; compress at render; text never hydrated |
| Story page | same | — |
| Autocomplete | O(log n) binary search in API memory | index rebuilt every 5 min |
| Search | GIN lookup, < 10 ms | document normalised at write time |
| Rankings page | read one snapshot row set | computed every 10 min from the decayed sums |
| Read beacon | O(1) in-memory insert | one batched, sorted statement every 60 s |
| Recommendations | read 10 precomputed rows | nightly sparse co-occurrence |

**Rule for future modules:** a reader request may read precomputed data but must not aggregate, sort large sets, or call an external service. Anything heavier becomes a job (BACKEND §5) whose output is a table or a cache entry.
