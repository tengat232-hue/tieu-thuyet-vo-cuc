# Media: formats, upload, storage, delivery

Status: accepted (owner, 2026-12-20) (ADR-045). Extends ADR-014 (media behind the `ObjectStore` port) and respects ADR-033 (v1 publishes text only). It designs every format now, so the data model and the interfaces do not change later. It then states **which formats ship in which release** and the hard prerequisites the mathematics imposes on each.

Notation and method are as in [ALGORITHMS-MATH.md](ALGORITHMS-MATH.md). Numbers marked *computed* come from Appendix A.

Contents:
1. Formats authors can publish
2. One content model for every format
3. The decisive numbers: bandwidth, storage, CPU
4. Upload protocol
5. Validation and safety
6. Processing pipeline
7. Storage layout
8. Delivery and reading
9. Downloads, offline reading and author exports
10. Detecting stolen content
11. Quotas and fairness
12. Release plan and prerequisites
13. Required tests

Appendix A: the script.

## 1. Formats authors can publish

| Work format | What the author uploads | Reading mode | Release |
|---|---|---|---|
| **Novel** (truyện chữ) | typed in the editor, or imported from **DOCX, EPUB, TXT, Markdown** | text, paragraphs | **v1** (import: v1) |
| **Illustrated novel** | novel + images inside chapters (JPEG, PNG, WebP) | text with inline images | **v1.1** |
| **Manga** | page images (JPEG, PNG, WebP), or a **CBZ/ZIP** of pages unpacked in the browser | paged, **right-to-left** | Release 2 |
| **Comic** | page images, CBZ/ZIP | paged, left-to-right | Release 2 |
| **Webtoon** (vertical strip) | tall images or strips of any height | continuous vertical scroll | Release 2 |
| **Cover, avatar, banner** | JPEG, PNG, WebP | — | v1 (covers, avatars) |

Not accepted, with the reason:

| Format | Reason |
|---|---|
| PDF | an untrusted document format with a large attack surface, and it does not reflow on phones. Authors export pages as images. |
| SVG | can contain script |
| GIF / APNG animation | large, and no reading value |
| PSD / CLIP / KRA | source files, not publishable |
| HEIC | iOS converts it to JPEG when the file input asks for JPEG/PNG/WebP; native support can be added later |

## 2. One content model for every format

A chapter is already a `BlockDocument` (ADR-008), whose `image` block was reserved for this purpose (ARCHITECTURE extension points). Every format uses the same document:

```
Block::Paragraph { id, text, marks }                          // novels
Block::Image     { id, media_id, width, height, alt, role }   // role: page | strip | illustration
```

Each format is then only a mix of blocks plus two fields on the story:

| Format | Blocks in a chapter | `stories.format` | `stories.reading_direction` |
|---|---|---|---|
| Novel | paragraphs | `novel` | — |
| Illustrated novel | paragraphs + `illustration` images | `novel` | — |
| Manga | `page` images | `manga` | `rtl` |
| Comic | `page` images | `comic` | `ltr` |
| Webtoon | `strip` images | `webtoon` | `vertical` |

**Consequence:** publishing, ISR pages, events, cache refresh, moderation, rankings and paragraph comments work unchanged for every format.
- A comment on block id `p17` is a comment on page 17.
- `word_count` becomes `unit_count`, meaning syllables for text and pages for images. Reading time uses 250 syllables per minute or 8 seconds per page.

## 3. The decisive numbers: bandwidth, storage, CPU

### 3.1 Bandwidth: images are 3,600 times heavier than text (*computed*)

| | Per reader | 1,000 concurrent readers |
|---|---|---|
| Novel: 5 KB per chapter every 12 min | 6.9 B/s | 7 KB/s |
| Manga: 200 KB per page every 8 s (1080 px WebP) | 25,000 B/s | **25 MB/s = 200 Mbit/s** |

Monthly traffic for manga at an average concurrency of 100 / 150 / 300 readers: **6.5 / 9.7 / 19.4 TB a month**.

**Theorem (images must not be served by the origin).** The VPS is shared, and its free outbound transfer is about 10 TB a month. TLS and disk I/O for 25 MB/s would compete with the other sites. Manga traffic at an average concurrency of 150 already uses the whole allowance. ∎

Hence images are served from **Cloudflare R2 through a Cloudflare custom domain**: R2 has no egress charge and Cloudflare caches at the edge. The origin carries only the HTML, which is a few KB.

This makes **a real domain, Cloudflare and R2 hard prerequisites for comics and manga**, not just optimisations (§12).

### 3.2 Storage (*computed*, 40 pages per chapter)

Per page: original ≈ 1.2 MB; variants at 720 / 1080 / 1440 px ≈ 100 + 200 + 350 KB.

| Chapters | With originals | Variants only | R2 cost per month (10 GB free, $0.015/GB) |
|---|---|---|---|
| 1,000 | 74 GB | 26 GB | ≈ $1 |
| 10,000 | 740 GB | 260 GB | ≈ $11 |
| 50,000 | 3.7 TB | 1.3 TB | ≈ $55 |

The local disk (136 GB, shared) cannot hold even 2,000 manga chapters. Image media therefore **lives in R2 from the first comic upload**, and the local disk is only a processing scratch area.

Originals are kept, because they let pages be re-encoded later (for example to AVIF) without asking authors to upload again. They cost 2.8 times the variants, about $8 a month per 10,000 chapters.

### 3.3 CPU: what the worker can encode

Measured order of magnitude for libvips on ARM: decode, resize and encode to WebP at three widths take about 0.4 core-seconds per manga page. **On the worker's 0.3 CPU, that is 1.3 s per page, about 53 s per 40-page chapter** (*computed*).

| Uploads per day | Worker utilisation ρ |
|---|---|
| 20 chapters | 0.012 |
| 50 chapters | 0.031 |
| 200 chapters | 0.12 |

There is ample headroom (ALGORITHMS-MATH §2 requires ρ ≤ 0.7).

**AVIF** costs about 10 times WebP, about 9 minutes per chapter on this worker. Decision:
- **WebP at upload time.**
- AVIF is produced **lazily by a night-time backfill** (00:30–06:00 Vietnam time, `nice` 19), only for the 1,000 most-read chapters, whose bandwidth saving (about 30%) pays for the CPU.

The figure of 0.4 core-seconds is checked by a benchmark test in the first media module. If it is more than 2 times off, this section is updated.

## 4. Upload protocol

**Uploads go directly from the browser to storage**, bypassing the API and nginx:
1. The browser asks the API for upload slots (`POST /studio/uploads`) with the file name, size, type and the SHA-256 of each file, computed in the browser with WebCrypto.
2. The API checks quota, capability (`media.upload`) and limits. It returns one **presigned PUT URL per file**, valid for 15 minutes, with the size and checksum bound into the signature, and creates `media` rows in state `uploading`.
3. The browser uploads the files, **3 at a time**.
4. The browser calls `POST /studio/uploads/{id}/complete`. The API confirms with a HEAD that each object exists, has the declared size and the declared checksum, then enqueues `media.process`.

On the test site (no R2), the presigned URL points to the API's local-storage handler (`PUT /media-upload/{token}`), which has the same contract and a dedicated body limit. The rest of the API keeps the 64 KB limit.

**Why one file per request, and how large a request should be.** Mobile connections drop. Model a drop as a Poisson event at rate f per byte, and a fixed cost per request of o bytes (bandwidth × round trip). For a chunk of c bytes that is retried from the start on failure, the expected attempts are e^(f·c). The cost per useful byte is then:

g(c) = (o + c)·e^(f·c) / c

Setting d/dc ln g = 0 gives f = o / (c(o + c)), so **c\* ≈ √(o/f)** when c ≫ o.

With 5 Mbit/s and 100 ms round trip, o = 62.5 KB (*computed*):

| Mean bytes between drops | c* |
|---|---|
| 10 MB | 0.8 MB |
| 50 MB | 1.8 MB |
| 200 MB | 3.5 MB |

A manga page (about 1.5 MB) is already close to c\*, so **each page is one request and the unit of retry**. A failed page costs one page, which happens with probability 3% at a 50 MB mean between drops. No resumable-chunk protocol is needed for pages.

**Large files** (DOCX/EPUB up to 20 MB, long webtoon strips up to 30 MB) use R2 multipart upload with 5 MiB parts, the S3 minimum and close to c\* on good connections. Parts are uploaded 3 at a time and the upload resumes from the parts already confirmed.

**CBZ/ZIP archives are unpacked in the browser** (a JavaScript unzip library), and the pages are uploaded one by one.
- The server **never opens an untrusted archive**, which removes zip bombs and path traversal on the server.
- Pages are ordered by **natural sort** of their file names ("2.jpg" before "10.jpg"), and the author can reorder them before publishing.

**Three uploads at a time.** Throughput saturates when the bytes in flight cover the bandwidth × delay product. With two or three files in flight, the per-request latency is hidden. More than three only adds contention on a phone link.

## 5. Validation and safety

| Check | Where | Rule |
|---|---|---|
| Declared size and checksum | presign + complete | bound into the signature; verified with HEAD |
| Real type | worker | magic bytes: JPEG, PNG, WebP for images; ZIP containers for DOCX/EPUB. The extension and the browser's MIME type are ignored. |
| Decompression bomb (images) | worker | **header-only read before decoding**: width ≤ 4,000 (pages) or ≤ 1,600 (strips), height ≤ 30,000, pixels ≤ 40 MP. libvips then decodes with shrink-on-load and sequential access, so memory stays O(width × strip height), not O(pixels). |
| Zip bomb (DOCX/EPUB) | worker | entries ≤ 2,000; total uncompressed ≤ 100 MB; **ratio ≤ 100** per entry and overall; no absolute paths or `..`; streaming parse with a 30 s timeout |
| Text encoding (TXT) | worker | UTF-8 or UTF-16 with a BOM; otherwise legacy Vietnamese encodings, chosen by likelihood (below) |
| Metadata | worker | everything stripped (EXIF, GPS, ICC converted to sRGB) by full re-encode; originals are kept only in private storage, never served |
| Polyglot files | worker | only re-encoded variants are served, so a file that is both a valid JPEG and something else is neutralised |
| Isolation | delivery | media is served from a **separate cookieless origin** (`media.<domain>`), with `X-Content-Type-Options: nosniff`, a fixed `Content-Type` and a CSP sandbox. A malicious file cannot read site cookies. |

**Legacy Vietnamese encodings.** Many older novels circulate as TXT files in TCVN3 or VNI.
1. Decode the file with each candidate encoding k ∈ {UTF-8, Windows-1258, TCVN3, VNI}.
2. Score each result by its log-likelihood under a **syllable bigram model** of Vietnamese: ℓ_k = Σ log P(sᵢ | sᵢ₋₁), with add-one smoothing.
3. Choose argmax_k ℓ_k, and ask the author to confirm when the best and second-best scores differ by less than 2 nats per 100 syllables.
   - The model is trained once from the seed syllable list and the published catalog, and stored as about 200 KB in the binary.
   - A wrong decoding produces syllables that never occur in Vietnamese, so their probability is near zero. The separation is large in practice, and a test checks it on samples.

**Chapter splitting for imports.** A line counts as a chapter heading if it matches `^(Chương|Chapter|Hồi|Quyển)\s+[0-9IVXLC]+`, or is a DOCX/EPUB heading at level 1–2. The author sees the proposed split and can adjust it before anything is published.

## 6. Processing pipeline

`media.process` job (worker; at most 2 images at once, DEPLOYMENT §4):

1. Fetch the original from storage to scratch space (`/tmp`, tmpfs limited to 256 MB).
2. Validate (§5).
3. Produce the variants:

| Role | Widths | Format | Quality |
|---|---|---|---|
| page | 720, 1080, 1440 (never upscaled) | WebP | 75 for colour; 80 for greyscale line art, with `-sharp_yuv` so thin lines stay clean |
| strip | 720, 1080 | WebP | as above |
| illustration | 480, 960 | WebP | 75 |
| cover | 160, 320, 640 at 2:3 | WebP | 75 |

4. **Webtoon strips are cut into segments** of height H_seg = 1.5 × the reference viewport height at the variant width (1,280 px at 720 wide), cut at the nearest near-white or near-uniform row within ±10% so a cut never goes through a speech bubble.
   - Why 1.5 viewports: one request then covers one screen of scrolling plus lookahead.
   - Smaller segments mean more requests (overhead o per request); larger ones download pixels the reader may never reach.
   - The expected waste per strip is about half a segment, and 1.5 viewports balances it against about 1 request per screen.
5. Compute the **dominant colour** (3 bytes), a **perceptual hash** (64-bit dHash), and image dimensions. Width and height are stored so the page reserves its space and nothing shifts while images load.
6. Write the variants under content-addressed keys (§7), set state `ready`, and emit `media.ready.v1`.

**Fairness.** Jobs are claimed per author by **deficit round robin**: each author with pending pages gets a quantum of 10 pages per round. An author bulk-uploading 30 chapters (1,200 pages, about 27 minutes of worker time) delays another author's 40-page chapter by at most one quantum per waiting author, instead of by 27 minutes.

## 7. Storage layout

**Content-addressed keys:** `orig/{sha256}`, `v/{sha256}/{role}-{width}.webp`.
- **Deduplication for free:** the same page uploaded twice, for example after an author re-imports a chapter, is stored once. A `media_refs` count releases objects only when nothing refers to them.
- **Immutable URLs:** a new image means a new hash and a new URL, so every variant can be cached for a year with `immutable`, and no purge is needed for a change. The exception is a takedown: a blocked hash answers 410, and nginx asks again after at most 1 h (#304).
- **Integrity:** the key is the checksum, so a corrupted object is detected at every read (spot-checked by a daily job that verifies a random 0.1%).

Buckets:

| Bucket | Contents | Visibility |
|---|---|---|
| `vocuc-orig` | originals | private, Infrequent Access class |
| `vocuc-pub` | variants | public, through the Cloudflare custom domain |
| `vocuc-backup` | database backups | private (DEPLOYMENT §11) |

**Garbage collection.** A daily mark-and-sweep (`media.orphans`):
- **mark:** collect every hash referenced from published or draft documents, covers and avatars;
- **sweep:** delete objects that are unmarked and older than 7 days, so that uploads in progress are never collected.

The cost is O(referenced media + objects), streamed.

## 8. Delivery and reading

**Choosing the image size.** `srcset` lists the 720/1080/1440 variants, and the browser picks one from the screen's CSS width × device pixel ratio.
- A phone 400 px wide at DPR 2.75 needs 1,100 px and gets 1,080.
- With `Save-Data: on` or the reader's "tiết kiệm dữ liệu" setting, the reader always gets 720, about half the bytes.

**Prefetch by reading speed.** Let v be the reader's measured pace in pages per second (an exponentially weighted mean of their page turns), and L the 95th percentile of image load time (measured in the browser). Pages are loaded k = ⌈v·L⌉ + 1 ahead.
- At 8 s per page and L = 1.5 s, k = 2.
- A fast skimmer at 2 s per page gets k = 2. An extremely fast one at 0.5 s per page gets k = 4.
- **Waste bound:** if the reader stops at a uniformly random page, the expected number of wasted pages is at most k. At 200 KB each, that is at most about 400 KB per session for k = 2.

**Next chapter.** At 80% of a chapter, the first 3 pages of the next chapter are loaded. Readers continue to the next chapter with probability q ≈ 0.7 (to be measured). The expected waste is (1 − q)·3 pages ≈ 0.9 pages, which pays for the instant start of the next chapter.

**Reading modes:**
- **manga:** RTL paging, with the tap zones mirrored;
- **comic:** LTR paging;
- **webtoon:** vertical scroll with no gaps between segments;
- **illustrated novel:** text, with images lazy-loaded when they come within 1.5 viewports.

All modes reserve each image's box from the stored width and height, so the layout never shifts (CLS = 0).

**Caching headers:**
- variants: `Cache-Control: public, max-age=31536000, immutable`;
- `ETag` = content hash;
- HTTP `Range` requests are supported by R2.

## 9. Downloads, offline reading and author exports

**Offline reading (readers, Release 2).** Implemented with a Service Worker and Cache Storage, under a budget the reader can choose (default 200 MB):

| Format | Per chapter | Chapters in 200 MB |
|---|---|---|
| Novel | ≈ 5 KB | about 40,000, effectively unlimited |
| Manga | ≈ 8 MB at 1080 px | 25 (*computed*); 50 at 720 px |

**Eviction** removes the least recently read chapter first. Exception: chapters the reader explicitly downloaded are evicted only by the reader.

Downloaded content stays inside the site's storage. **No raw file downloads** are offered to readers, which avoids making piracy a one-click operation. This does not prevent scraping (nothing can); it only stops encouraging it.

**Author exports (v1).** "Tải toàn bộ truyện" gives the author their own work:
- novels as EPUB or DOCX;
- comics as a CBZ of the originals.

A worker job builds it into a private object and returns a **signed URL** (HMAC-SHA256 over path and expiry, valid 24 h). It is limited to 1 export per story per day.

**Signed URLs are used only for private objects.** Public variants are unsigned, because a signature in the URL would make every reader's URL different and destroy the CDN hit ratio (ALGORITHMS-MATH §1). Hotlinking from other sites is limited with Cloudflare's hotlink protection (a Referer check), which is free.

## 10. Detecting stolen content

Copying is the largest legal risk for manga and comics (re-uploaded scanlations) and a real one for novels (copied chapters). Detection only informs moderators, who decide (Release 1 E8 queue). Nothing is removed automatically.

**Images: perceptual hash.**
- 64-bit dHash per page, compared by Hamming distance; d ≤ 8 counts as the same image after resizing or recompression.
- For two **unrelated** uniformly random hashes, P(d ≤ 8) = Σ_{k≤8} C(64, k) / 2⁶⁴ ≈ 2.8·10⁻¹⁰ (*computed*).
- Real image hashes are not uniform (flat colours cluster), so the true rate is higher. That is why a single match only *flags*, and **at least 3 matching pages in one chapter** are required to open a case.
- **Search:** at 10⁶ stored hashes, a brute-force XOR and popcount over an 8 MB in-memory array takes about 1 ms per page. No index structure is needed below about 10⁸ hashes. Above that, multi-index hashing applies: split the 64 bits into d + 1 blocks, and by the pigeonhole principle any pair within distance d agrees exactly on at least one block.

**Text: MinHash with locality-sensitive hashing.**
- Each chapter becomes a set of 5-syllable shingles, and 100 MinHash values estimate the Jaccard similarity s.
- The values are split into b = 20 bands of r = 5. Two chapters become a candidate pair when any band matches, with probability P(s) = 1 − (1 − s⁵)²⁰ (*computed*):

| s | 0.3 | 0.5 | 0.7 | 0.8 | 0.9 |
|---|---|---|---|---|---|
| P(candidate) | 0.047 | 0.47 | 0.975 | 0.9996 | ≈ 1 |

- This S-curve catches copies (s ≥ 0.7) and rarely flags stories that merely share common phrases (s ≈ 0.3).
- Candidates are confirmed by the exact Jaccard similarity of the shingle sets, at ≥ 0.6.
- Storage is 100 × 4 bytes per chapter, and the band lookups are index scans.

## 11. Quotas and fairness

The v1 rule "20 uploads per day" (DOMAIN §5) counts files, which suits covers but breaks comics, where one chapter has 40 pages. Limits become **bytes and pages**:

| Limit | Novel author | Comic author (Release 2) |
|---|---|---|
| Per file | 5 MB (images), 20 MB (DOCX/EPUB) | 10 MB per page, 30 MB per strip |
| Per day | 100 MB | 1 GB |
| Pages per chapter | — | 300 |
| Total storage | 200 MB | 5 GB (raised by staff) |

- Daily limits are enforced with the GCRA rate limiter (ALGORITHMS-MATH §10), counting bytes, with the rate equal to the daily quota per 24 h and the burst equal to one full day.
- **Abuse bound:** with N_c comic authors at full quota, storage grows by at most N_c × 1 GB a day. The disk forecast (ALGORITHMS-MATH §13) and the R2 cost alert (over $20 a month) fire long before the cost matters.

## 12. Release plan and prerequisites

| Release | Ships | Hard prerequisites (from §3) |
|---|---|---|
| **v1** | novels, typed or imported from DOCX/EPUB/TXT/MD; covers; avatars; author exports | none beyond the plan: local storage is enough for covers (≈ 100 KB each) |
| **v1.1** | illustrated novels (inline images, at most 20 per chapter) | R2 for media; images are light at 1 image per several minutes of reading |
| **Release 2** | manga, comics, webtoons, offline reading, stolen-image detection | **real domain + Cloudflare + R2 public bucket** (the bandwidth theorem), plus a copyright-complaint process published on the site |

ADR-033 (v1 is text only) is kept; the owner confirmed on 2026-12-20 that comics stay in Release 2. If the owner wants comics in v1, the three prerequisites in the Release 2 row move before launch, together with about 6 more modules (pages upload, reader modes, strip segmentation, perceptual hashes, comic quotas, complaint process).

## 13. Required tests (for the media modules when they are specified)

- `upload::presign_binds_size_and_checksum`: an upload with a different size or checksum is rejected by storage.
- `upload::complete_verifies_head`: a missing or wrong object leaves the media row `failed`.
- `validate::header_limits_before_decode`: a 100,000 × 100,000 PNG header is rejected without allocating.
- `validate::zip_ratio_and_paths`: a 42 KB zip bomb and a `../` entry are both rejected.
- `validate::magic_bytes_not_extension`: an HTML file named `.jpg` is rejected.
- `encoding::legacy_vietnamese_detected`: TCVN3 and VNI samples are detected; the score margin is checked.
- `process::variants_never_upscale`, `process::metadata_stripped` (no EXIF or GPS in any variant), `process::strip_cut_avoids_content`.
- `process::benchmark_page_cost` (records core-seconds per page; fails if more than 2 times the §3.3 assumption, so the doc gets updated).
- `fairness::drr_bounded_delay`: a bulk uploader does not delay a single chapter by more than one quantum per waiting author.
- `storage::content_addressed_dedupe` and `gc::never_collects_referenced_or_recent`.
- `delivery::immutable_headers` and `delivery::separate_origin_no_cookies`.
- `prefetch::k_from_pace_and_latency` and `offline::lru_respects_pinned`.
- `phash::near_duplicate_found` (resized or recompressed page, d ≤ 8) and `minhash::s_curve_matches_theory` (empirical candidate rate within ±3 points of P(s)).

## Appendix A — the script

```python
import math
from math import comb
novel_Bps = 5e3 / 720; manga_Bps = 200e3 / 8                  # §3.1
tb_month = lambda conc: conc * manga_Bps * 86400 * 30 / 1e12
chapter_bytes = lambda with_orig: 40 * ((1.2e6 if with_orig else 0) + 0.65e6)   # §3.2
s_per_page = 0.4 / 0.3; rho = lambda chapters_day: chapters_day * s_per_page * 40 / 86400  # §3.3
c_star = lambda bw, rtt, mtbf: math.sqrt(bw * rtt * mtbf)    # §4
p_phash = lambda d: sum(comb(64, k) for k in range(d + 1)) / 2**64           # §10
p_lsh = lambda s, b=20, r=5: 1 - (1 - s**r)**b                               # §10
```
