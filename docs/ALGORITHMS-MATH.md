# Mathematical foundations

Status: accepted (owner, 2026-12-20) (ADR-044). Companion to [ALGORITHMS.md](ALGORITHMS.md): that file says **what** we use; this file says **why it is correct and how its parameters follow from the model**. Each section ends with the decision and a property test that a module spec must include.

Notation: λ is an arrival rate (per second), S a service time, ρ = λ·E[S] the utilisation, N the number of objects, p_i the popularity of object i. "Zipf(s)" means p_i ∝ i^(−s). All numbers marked *computed* were produced by the script in Appendix A, not estimated by hand.

Contents:
1. Caching under Zipf traffic: the TTL cache theorem
2. Queueing: why variance matters as much as the mean
3. Hot ranking as an exponentially decayed score
4. Top-rated: empirical Bayes shrinkage
5. Comment ordering: the Wilson interval
6. Exactly-once effects from at-least-once delivery
7. Progress merge as a join-semilattice
8. Recommendations: significance before similarity
9. Typo tolerance: trigram similarity thresholds
10. Rate limiting: GCRA equals a token bucket
11. Retry storms and jitter
12. Detecting read-count anomalies
13. Forecasting disk usage
14. Load-test statistics
15. Hashing and sampling
16. Decisions and required property tests

Appendix A: the script.

## 1. Caching under Zipf traffic: the TTL cache theorem

**Model.** Requests for page i form a Poisson process with rate λ_i = λ·p_i (the independent reference model). nginx keeps a 200 response for a fixed time T, starting at the miss that fetched it.

**Theorem 1 (hit ratio of a TTL cache).** For page i, h_i = λ_i·T / (1 + λ_i·T). The overall hit ratio is h = Σ p_i·h_i, and the miss (origin) rate is Σ λ_i / (1 + λ_i·T).

*Proof.* Consider the renewal cycles that start at each miss. A cycle is the time T during which the entry is valid, plus the time until the next request arrives. By memorylessness, that wait has mean 1/λ_i. Each cycle contains exactly 1 miss and, on average, λ_i·T hits (the expected number of Poisson arrivals in a window of length T). By the renewal-reward theorem, the long-run hit ratio is λ_i·T / (λ_i·T + 1). ∎

**Computed** for λ = 50 requests/s (the design burst, ALGORITHMS §1) and N = 50,500 pages:

| TTL T | hit, Zipf(1.0) | origin req/s | hit, Zipf(0.8) | origin req/s |
|---|---|---|---|---|
| 30 s | 0.48 | 26.1 | 0.24 | 38.1 |
| 600 s | 0.74 | 13.2 | 0.59 | 20.7 |
| 3,600 s | 0.87 | 6.3 | 0.83 | 8.6 |
| 86,400 s | 0.99 | 0.5 | 0.99 | 0.6 |

**Consequence: a correction.** ALGORITHMS.md first claimed that the 30-second micro-cache serves about 70–90% of requests. The theorem gives 24–48%. A short TTL protects only the head of the distribution, while Zipf traffic has a heavy tail. Two conclusions follow:
1. The component that actually bears the load is the **Next.js ISR cache**: every page is rendered once and then served from disk or memory, so an nginx miss is a cheap file read, not a render.
2. The way to a high hit ratio is a **long TTL with explicit refresh on change**, not a shorter TTL.

**Theorem 2 (staleness under event-driven refresh).** Suppose every event that changes a page also replaces its cached copy within time δ (the refresh job's latency). Then readers see a stale copy for at most δ, whatever the TTL. The TTL bounds staleness only for changes we did not anticipate.

**Decision (cache classes).**

| Page class | What changes it | nginx TTL | Refresh |
|---|---|---|---|
| Chapter page | publish or edit of this chapter or its neighbours; story title; moderation | **1 h** | event-driven refresh of this chapter **and its published neighbours** (M0-18) |
| Story page | publish, metadata, moderation | **10 min** | event-driven refresh |
| Rankings | the 10-minute rankings job | **10 min**, aligned with the job | none needed |
| Home, latest, genre lists | many small events | 60 s | none (TTL bounded) |

**Refresh mechanism.** Open-source nginx cannot purge, but `proxy_cache_bypass` fetches a fresh copy **and stores it**, replacing the entry.
- M0-21 adds a refresh listener on port 8008 (already labelled `http_port_t` under SELinux), reachable only from the Compose network. It always bypasses the cache.
- M0-18 warms pages through it (`warm_base_url`). Theorem 2 holds only for pages that are actually refreshed, so a failed refresh is retried, not ignored.
- A refresh replaces one stored copy. nginx must therefore keep exactly **one copy per page**, not one per `Accept-Encoding` and not one per query string or spelling of the address (M0-21, "One copy per page" and "Cache keys"); otherwise δ applies only to the variant the refresh asked for.

**These times hold only if nginx decides them.** Next.js sends its own `Cache-Control` (`s-maxage=31536000` for a chapter), and nginx prefers that header to `proxy_cache_valid`. M0-21 therefore ignores `Cache-Control` and `Expires` from upstream (measured in #117).

**Lemma (takedowns).** If `proxy_cache_valid` covers only 200 responses, a refresh that receives 404 is not stored, and **the old 200 copy survives for the full TTL**. A hidden story would then stay visible for up to an hour.
- M0-21 therefore caches 404 and 410 for 10 seconds, so the refresh replaces the entry with the 404.
- The refresh must also run when a page disappears: M0-18 warms hidden pages too.
- Takedown latency is then δ (seconds), not T.
- The refresh asks for the plain address. A copy stored under `…/chuong-7?utm_source=zalo` would survive it, so story and chapter pages are keyed without the query (#180).
- Tests: `hidden_page_replaced_by_404`, `hidden_chapter_gone_with_any_query`.

## 2. Queueing: why variance matters as much as the mean

**Pollaczek–Khinchine formula (M/G/1).** Mean waiting time in the queue is W_q = λ·E[S²] / (2(1 − ρ)) = (ρ / (1 − ρ)) · E[S] · (1 + c²) / 2, where c is the coefficient of variation of S.

**Computed** for E[S] = 60 ms:

| ρ | c = 1 | c = 3 |
|---|---|---|
| 0.5 | 60 ms | 300 ms |
| 0.7 | 140 ms | 700 ms |

At the same average CPU use, **service times that vary three times as much make waits five times longer**. Two rules follow:
1. **Keep slow, irregular work off request-serving processes.** Image encoding, ranking and recommendations run in the worker, under `nice`. Renders happen in the background through stale-while-revalidate, so no reader waits for one.
2. **Measure the spread, not only the mean.** M0-24 reports p50, p95, p99 and the ratio p99/p50 for each endpoint. A ratio above 5 is a finding even if p95 passes.

**Little's law** (L = λW) and the utilisation rule ρ ≤ 0.7 stay as in ALGORITHMS §2.

## 3. Hot ranking as an exponentially decayed score

The first formula divided windowed counts by `(hours since last chapter + 2)^1.2`. It has three defects:
- it needs an exact sliding window, and so an hourly table;
- its decay depends only on when the last chapter was published, not on when readers read;
- weights can be changed only by recomputing from history.

**Definition.** Each story has, for each event type k (reads, follows, comments, ratings, qualifying chapters), a decayed sum with half-life H:

S_k(t) = Σ_e w_e · 2^(−(t − t_e)/H)

Store instead the log-domain value relative to a fixed epoch t₀:

L_k = log₂ Σ_e w_e · 2^((t_e − t₀)/H), so that S_k(t) = 2^(L_k − (t − t₀)/H)

**Hot score:** hot(t) = Σ_k ω_k · S_k(t) = 2^(−(t − t₀)/H) · Σ_k ω_k · 2^(L_k)

**Theorem 3 (order is time-invariant).** The factor 2^(−(t − t₀)/H) is the same for every story. So the hot order equals the order of R = log₂ Σ_k ω_k · 2^(L_k), which does not depend on t. **Two stories change places only when one of them receives events.** ∎

**Consequences:**
1. **No hourly table:** each story stores five f64 values (L_reads, L_follows, L_comments, L_ratings, L_chapters).
2. **O(1) per flush:** a batch of weight W at time t updates L ← lse₂(L, log₂ W + (t − t₀)/H), where lse₂(a, b) = max(a, b) + log₂(1 + 2^(−|a − b|)). This is numerically stable. An empty sum is L = −∞, and it needs its own case: **if one side is −∞, the result is the other side** (the formula would give −∞ − (−∞) = NaN).
3. **Weights apply at query time** (the ω_k), so the admin weight preview (API `POST /admin/rankings/preview`) is exact without history.
4. **Numerical range:** with H = 12 h, (t − t₀)/H grows by 730 a year. An f64 holds about 10³⁰⁸, and the log domain never overflows, so precision is about 10⁻¹² for centuries.

**Choosing H.** The effective window of an exponential is ∫₀^∞ 2^(−t/H) dt = H / ln 2. With **H = 12 h**, the effective window is 17.3 h, close to the "24 hours" readers expect, and a burst from yesterday counts 1/4.

**Chapter freshness and gaming.** A chapter counts as an event of weight ω_chapters only if it has at least 1,000 words, and at most once per 6 hours (the existing rule). Its influence is bounded:
- the decayed sum of an event stream with at most one event every 6 hours is at most Σ_{j≥0} 2^(−6j/12) = 1 / (1 − 2^(−1/2)) ≈ 3.41 events' worth;
- so no publishing pattern can raise S_chapters above 3.41·ω_chapters. ∎

**One reader, one vote.** Only the first follow, rating or comment of a user on a story adds to the score. Otherwise following and unfollowing in a loop raises it without limit.

**New-story boost.** At first publish, add a prior event of weight b. It fades smoothly (half after 12 h, about 1/16 after two days) instead of switching off after 7 days.

**Weekly and monthly** rankings stay **exact window sums** from `story_stats_daily`, because readers read "tuần này" literally.

**Decision.**
- Hot ranking uses decayed log-scores in `catalog.story_counters` (`hot_l_reads`, … f64); `story_stats_hourly` is removed from the design.
- Starting weights ω = (reads 1, follows 5, comments 3, ratings 4, chapters 30), H = 12 h, b = 50.

**Property tests:**
- `hot::order_invariant_without_events`: recompute at t and at t + 10 days with no new events gives the same order;
- `hot::lse_matches_naive_sum`: random streams, compared with direct summation, relative error < 10⁻⁹;
- `hot::chapter_spam_bounded`: chapter events every minute give S_chapters ≤ 3.42·ω.

## 4. Top-rated: empirical Bayes shrinkage

**Model.** Story s has a true mean μ_s ~ N(m, τ²). Each rating is r ~ N(μ_s, σ²). With n ratings averaging x̄, the posterior mean is:

E[μ_s | data] = (n·x̄/σ² + m/τ²) / (n/σ² + 1/τ²) = (Σr + C·m) / (n + C), where **C = σ²/τ²**

So the "Bayesian average with C = 10" is the posterior mean of a normal model, and **C should be estimated from the data rather than fixed**:
- σ² is the pooled within-story variance: Σ_s (Σr² − (Σr)²/n_s) / Σ_s (n_s − 1);
- τ² is the between-story variance: Var_s(x̄_s) − mean_s(σ²/n_s), method of moments, over stories with n ≥ 5;
- **C = clamp(σ²/τ², 3, 50)**, and C = 50 when τ² ≤ 0 or fewer than two stories have n ≥ 5 (this also covers 0/0): when the data show no difference between stories, every mean stays close to m. Recomputed nightly, logged, and shown in the admin preview.

**Data structure consequence:** `story_counters` keeps `rating_count`, `rating_sum` **and `rating_sq_sum`**. Variances are then O(1) per story, with no scan of the ratings.

**Property test:** `bayes::shrinks_small_samples`: 2 five-star ratings rank below 500 ratings averaging 4.8 for any C ∈ [3, 50] when the site mean m ≤ 4.5. At m = 4.5 and C = 3 the posterior means are 4.70 versus 4.80.

## 5. Comment ordering: the Wilson interval

For k likes out of n votes, the Wilson score lower bound at confidence z is the smallest p that a score test does not reject:

W⁻(k, n) = (p̂ + z²/2n − z·√(p̂(1 − p̂)/n + z²/4n²)) / (1 + z²/n), with p̂ = k/n and z = 1.96

**Computed:** 1/1 → 0.207; 3/3 → 0.438; 95/100 → 0.888. A small perfect record ranks below a large near-perfect one. This is the property a naive ratio or a raw count lacks.

**Why not a Bayesian Beta posterior?** It needs a prior that would have to be tuned per community; Wilson needs none and is monotone in k for fixed n.

**Decision:**
- votes = likes + reports + 1 (the +1 keeps a new comment with 0 likes at W⁻ = 0);
- stored in `comments.wilson_lb`, updated in the same statement as the like counter;
- index `(chapter_id, wilson_lb DESC, id)`.

**Release 2 (#126):** the bound alone keeps old comments on top, because nobody sees the new ones. The order also needs age or the number of views; to be chosen with real data.

**Property test:** `wilson::monotone_in_likes` and `wilson::small_sample_penalised` (3/3 < 95/100).

## 6. Exactly-once effects from at-least-once delivery

**Setting.** Jobs and events are delivered **at least once**: a worker can crash after doing the work but before marking it done. Counter changes are vectors in the commutative group (ℤᵏ, +).

**Theorem 4.** Suppose each delivery d with key κ(d) runs `if insert κ(d) into D succeeds then state += Δ(d)`, and the insert and the update are in **one transaction**. Then the final state equals the initial state plus Σ Δ over the distinct keys, for any order of deliveries and any number of duplicates or crashes.

*Proof.*
- **Atomicity:** each attempt either commits both the key and the delta, or neither.
- **Uniqueness of D:** after the first commit for κ, every later attempt fails the insert and changes nothing.
- **Commutativity of +:** the sum of the committed deltas does not depend on order. ∎

This covers both places where it is used:
- `read_dedupe` plus the daily counters (M0-12, already a single transaction);
- the outbox fan-out with dedupe key `{eventId}:{handler}` (M0-29).

**Required property tests:**
- M0-12 `flush::idempotent_under_redelivery`: random batches, random duplicates and random aborted transactions give the counts of a reference model;
- M0-29 `events::handler_effect_once_under_crash`: the handler is killed after its effect but before the job is marked done; after the retry the effect is still applied exactly once.

## 7. Progress merge as a join-semilattice

Reading progress per (user, story) is a last-writer-wins register. Its value is (chapter, paragraph, updated_at, device). The merge keeps the maximum by the key (updated_at, device), compared lexicographically.

Taking a maximum under a total order is **commutative, associative and idempotent** (a join-semilattice). So merging gives the same result in any order and however often it is retried, **if a retry carries the same key**. ∎

**Clock skew.** Client clocks are untrusted. An earlier version stored min(client time, server now + 5 min) and called the merge idempotent. **That was wrong (#128):** for a phone whose clock is ahead, a retry 20 minutes later gets a time 20 minutes later, and overwrites what another device wrote in between.

**Rule (E6):** the client sends the time of the update **and** its current clock. The server stores server_now − max(0, client_now − client_updated_at). A constant clock error cancels out, so a retry lands on the same moment, up to the difference in network delay. The value itself is the last part of the key, so equal times have one fixed order too. If the E6 property test shows that the network delay matters, the server stores update ids instead.

**Property test:** `progress::merge_is_semilattice`: random sets of updates with random arrival times, retries and constant clock errors, merged in random orders and groupings, give equal results.

## 8. Recommendations: significance before similarity

Raw co-reading counts and cosine both reward pairs that co-occur **only because both stories are popular**. Two stories each read by 30,000 of 100,000 readers share about 9,000 readers by pure chance (cosine 0.30), and that says nothing about taste.

Significance is tested first with **Dunning's log-likelihood ratio** on the 2×2 table:

| | read b | not b |
|---|---|---|
| read a | k₁₁ = co(a,b) | k₁₂ = rₐ − k₁₁ |
| not a | k₂₁ = r_b − k₁₁ | k₂₂ = U − rₐ − r_b + k₁₁ |

G² = 2·(Σ k·ln k − Σ rows·ln rows − Σ cols·ln cols + U·ln U), where 0·ln 0 = 0. Under independence, G² ~ χ²₁.

**Decision:**
1. Keep a pair only if co ≥ 3 and G² ≥ 10.83 (p < 0.001).
   - LLR rejects the popular-by-chance pair (9,000 shared of 30,000 and 30,000 → G² ≈ 0), and keeps 9,300 shared (G² ≈ 20).
   - The co ≥ 3 floor handles the opposite case. LLR alone accepts tiny samples (3, 3, 2 shared → G² ≈ 40), so a pair needs both.
2. Rank the surviving pairs by shrunk cosine, co / √(rₐ·r_b) · co / (co + 10).
3. Blend with the genre's hot list as in ALGORITHMS §9.

LLR is cheap: four logarithms per pair, which is negligible next to the counting.

**Counting (Release 2, #126).** Pairs are counted one story a at a time: read the readers of a, count the other stories in their lists, keep the best, forget the rest. This is exact and needs memory for one story only. The cap and eviction below are not used: evicting pairs with a count of 1 also removes pairs that would have grown later.

**Bound on the number of pairs (theorem).** The number of distinct pairs is at most Σ_u C(min(k_u, 50), 2) ≤ 1,225·U.

**Property test:** `recs::llr_rejects_popular_by_chance` (U = 100,000: 30,000/30,000/9,000 rejected, 30,000/30,000/9,300 and 300/300/200 kept), `recs::min_cooccurrence_floor` (3/3/2 rejected by the floor) and `recs::llr_matches_reference` (known tables).

## 9. Typo tolerance: trigram similarity thresholds

pg_trgm pads a word of n characters with two leading spaces and one trailing space, so the word has n + 1 trigrams. A single substitution in the middle changes 3 of them. The Jaccard similarity to the correct word is therefore:

sim(n) = (n + 1 − 3) / (n + 1 + 3) = **(n − 2) / (n + 4)**

| n | 4 | 5 | 6 | 8 | 10 |
|---|---|---|---|---|---|
| sim | 0.25 | 0.33 | 0.40 | 0.50 | 0.57 |

A fixed threshold of 0.4 tolerates one typo only in words of 6 or more letters. Vietnamese syllables are short (2–7 letters), so a fixed threshold is wrong.

**Decision (corrected 2026-12-22, #125):** the threshold t(n) = max(0.25, (n − 2)/(n + 4) − 0.05) holds **for one word**, with n its length. The first version applied it to a whole query with the length of its longest word. That finds unrelated titles, because one common word is enough: `word_similarity` gives 0.31 for "toan chuc cao thu" / "toan nang phap su" and 0.43 for "vo cuc" / "vo dich".
- Each word of the query is compared with the words of the title, and a minimum share of the words must match. The share is chosen on a labelled set of queries (E5), not by formula.
- Words of up to 3 letters must match exactly: "tn" and "ton" share 1 of 6 trigrams, so no threshold separates a typo from another word.
- Results are ordered by similarity, then by popularity.

**Property test:** `search::one_typo_found` for generated typos in one word at every length from 4 to 10, and `search::unrelated_not_found` (titles that share only one common word with the query, the two pairs above included, are not returned).

## 10. Rate limiting: GCRA equals a token bucket

**GCRA** with rate r and burst b uses an emission interval T = 1/r and a tolerance τ = (b − 1)·T. Each key stores one value, the theoretical arrival time (TAT).

A request at time t:
- is **rejected** if t < TAT − τ;
- otherwise is accepted, and TAT ← max(TAT, t) + T.

**Theorem 5.** GCRA accepts exactly the sequences that a token bucket of capacity b and refill rate r accepts.

*Proof sketch.* Define tokens(t) = min(b, (t − TAT + τ + T)/T). Then:
- the accept condition t ≥ TAT − τ is equivalent to tokens(t) ≥ 1;
- the update TAT ← max(TAT, t) + T lowers tokens by exactly 1, with tokens capped at b when TAT < t.

So the two state machines are isomorphic. ∎

**Consequence:** the same semantics in 8 bytes per key instead of 16, which matters for the 100,000-key table. Redis (ADR-027) can run it as a single compare-and-set.

**Property test:** `ratelimit::gcra_equals_token_bucket`: random arrival sequences give identical accept/reject decisions from both implementations.

## 11. Retry storms and jitter

After a dependency is down for a time D, the m jobs that failed retry together.
- **Without jitter,** they all retry at the same instant after the delay: a burst of m.
- **With full jitter** (delay uniform on [0, d_a], where d_a = min(5 s·2^a, 1 h)), retries arrive at an average rate of m/d_a. The expected peak in any 1-second window is about m/d_a + √(m/d_a)·3 (Poisson approximation).

Example: 2,000 failed email jobs, with d₃ = 40 s, arrive at about 50/s at peak instead of 2,000 in one second.

**Decision:** M0-05 uses **full jitter**, U(0, d_a), not a plain delay plus a small jitter. The expected delay is d_a/2. Doubling the attempt count keeps the total retry horizon the same.

**Property test:** `jobs::backoff_full_jitter_bounds`: delays are in [0, d_a] and their empirical mean is within 5% of d_a/2 over 10,000 samples.

## 12. Detecting read-count anomalies

Purchased traffic and bot farms show up as reads far above a story's own baseline.

The baseline is already available. A decayed read sum is a rate estimate: the reads per second just before a flush are approximately λ̂ = S_reads(t)·ln 2 / H. The expected reads in a 60-second flush window are μ = 60·λ̂.

**Poisson test with the Anscombe transform.** If X ~ Poisson(μ), then 2√(X + 3/8) is approximately N(2√(μ + 3/8), 1). Flag the flush when:

z = 2√(x + 3/8) − 2√(μ + 3/8) > 4 and x ≥ 50

| baseline μ per window | 4 | 25 | 100 | 1,000 |
|---|---|---|---|---|
| flag at x ≥ *(computed)* | 17 | 50 | 145 | 1,131 |

The threshold scales with √μ: a story that is popular on its own is not flagged for normal variation, and a quiet story with a sudden spike is.

z > 4 has a one-sided false-alarm probability of about 3·10⁻⁵ per story per window. With about 2,000 active stories and 1,440 windows a day, that is about 90 candidates a day. That is too many to raise as alerts, so a story is flagged only after **3 consecutive windows**: about 3·10⁻¹⁴ per window if the windows are independent, which is effectively zero.

**Decision:**
- Flagged stories go to the staff queue as a `stats.anomaly` case (Release 1, E8). Nothing is removed automatically.
- The baseline is computed **before** the flush's reads are applied, so a spike does not raise its own baseline.

**Property test:** `anomaly::poisson_false_alarm_rate`: simulated Poisson traffic over 10⁶ windows gives no 3-in-a-row flags; an injected 5× spike is flagged within 3 windows.

## 13. Forecasting disk usage

A fixed threshold ("disk > 80%") warns either too late (fast growth) or too often (slow growth). **Holt's linear smoothing** on daily usage y_t tracks a level ℓ and a trend b:

ℓ_t = α·y_t + (1 − α)(ℓ_{t−1} + b_{t−1}), b_t = β(ℓ_t − ℓ_{t−1}) + (1 − β)·b_{t−1}, with α = 0.3 and β = 0.1

Days to 90% full = (0.9·capacity − ℓ_t)/b_t, when b_t > 0.

**Decision:** the ops job (Release 1, E15) alerts through Telegram when the days left fall below 30, and also on the fixed 80% threshold as a backstop. State is two numbers.

**Property test:** `forecast::linear_growth_exact`: for a linear series it converges to the true slope within 1% in 30 days.

## 14. Load-test statistics

**Confidence interval for a percentile, without assumptions.** Order the n samples. A 95% interval for the p-th percentile lies between the order statistics at ranks n·p ± 1.96·√(n·p·(1 − p)).

**Computed** for p95:

| n | interval (as percentiles) |
|---|---|
| 500 | [93.1, 96.9] |
| 2,000 | [94.0, 96.0] |
| 10,000 | [94.6, 95.4] |

**Decision (M0-24):**
- Each scenario collects at least **2,000 samples per judged endpoint**. The number follows from the request rate, not from habit: 300 readers who think for 55 s on average make 5.45 page views per second, so L1 needs three runs of 10 minutes (about 2,450 story pages and 7,360 chapters).
- A stage **passes only if the upper end of the interval** is under the target.

**Requests in a queue are not independent.** The interval above assumes that they are. Near saturation it passes systems that should fail. Simulated on an M/M/1 queue whose true p95 is exactly the target (1,500 runs of 3,000 samples), share of runs that pass wrongly:

| Utilisation | interval rule | batch means | both |
|---|---|---|---|
| independent samples | 2% | 8% | 2% |
| 0.5 | 25% | 8% | 8% |
| 0.7 | 40% | 17% | 17% |
| 0.9 | 63% | 73% | 63% |

 Therefore a stage must also pass two more checks:
- **Batch means:** cut the samples, in time order, into 10 equal batches; take the p95 of each; the interval is mean ± 2.262·s/√10 (Student's t, 9 degrees of freedom). Its upper end must be under the target too.
- **Headroom:** no container may use more than 70% of its CPU limit during the stage (ALGORITHMS.md §2). Above that, no statistic of this size is reliable, as the last row shows. A stage without CPU figures cannot pass.

**Open or closed model (coordinated omission).** A closed test with N virtual users sends each user's next request only after the previous one returns. By the interactive response-time law, throughput is X = N / (R + Z), where R is the response time and Z the think time.
- **When Z ≫ R** (readers who think for 20–90 s while R < 1 s), a slower server barely lowers X, so a closed model with think time is a faithful model of readers.
- **When Z is small** (a spike, beacons, bots), a slower server lowers the offered load, and the test hides exactly the delays it should measure.

**Decision (M0-23):** reader scenarios keep virtual users with think time. **L4 (spike), L5 (beacons) and the bot traffic use `ramping-arrival-rate` / `constant-arrival-rate`**, which send requests on schedule whatever the latency. Verdicts come from `load/verdict.mjs`, which applies the interval rule above to the raw samples.

## 15. Hashing and sampling

| Use | Choice | Reason |
|---|---|---|
| Dedupe and viewer keys | first 128 bits of SHA-256 | collision probability ≈ n²/2¹²⁹, about 10⁻²⁷ at 10⁶ a day (birthday bound) |
| Hash maps keyed by user-controlled input (IPs, queries, rate-limit keys) | keyed hashing (`ahash` or the default SipHash) | an attacker cannot choose colliding keys (HashDoS) and turn O(1) into O(n) |
| Hash maps keyed by internal ids | `ahash` | fast |
| Seed data (M0-11) | ChaCha8 PRNG with a fixed seed; Zipf sampling by **Vose's alias method** | the same output on every platform; O(n) build, O(1) per sample |
| Viewer privacy | /24 (IPv4) or /48 (IPv6) prefix in the key, plus a device cookie | a key cannot be reversed to a full IP address |

## 16. Decisions and required property tests

| Area | Change | Spec affected |
|---|---|---|
| Cache classes | chapter TTL 1 h, story 10 min, rankings 10 min, lists 60 s; refresh listener on 8008; 404 and 410 cached 10 s | M0-21 (now), M0-18/M0-30 use `warm_base_url` through the listener |
| Hot ranking | decayed log-scores; `story_stats_hourly` removed | DATA-MODEL, ARCHITECTURE §8, Release 1 E6 |
| Top-rated | empirical-Bayes C; `rating_sq_sum` | DATA-MODEL, Release 1 |
| Retries | full jitter | M0-05 (now) |
| Exactly-once | crash and redelivery property tests | M0-12, M0-29 (now) |
| Load test | at least 2,000 samples per stage; interval upper bound; open model | M0-23, M0-24 (now) |
| Search | adaptive trigram threshold | Release 1 E5 |
| Recommendations | LLR filter | Release 1 E6 |
| Anomalies, disk forecast | Anscombe test; Holt smoothing | Release 1 E8, E15 |

Specs marked "now" have been updated in the same PR as this document.

## Appendix A — the script

The tables marked *computed* come from this code (pure Python 3, no libraries), kept here so anyone can re-run it:

```python
import math
def ttl_hit(s, T, N=50500, lam=50.0):
    w = [i ** -s for i in range(1, N + 1)]; W = sum(w)
    miss = sum((lam * x / W) / (1 + lam * x / W * T) for x in w)
    return 1 - miss / lam, miss
def pk_wait(rho, cv, ES=0.06):
    return rho / (1 - rho) * ES * (1 + cv * cv) / 2
def wilson(k, n, z=1.96):
    p = k / n
    return (p + z*z/(2*n) - z*math.sqrt(p*(1-p)/n + z*z/(4*n*n))) / (1 + z*z/n)
def anscombe_threshold(mu, z=4):
    return math.ceil(((2 * math.sqrt(mu + 3/8) + z) / 2) ** 2 - 3/8)
def p95_interval(n, p=0.95):
    sd = math.sqrt(n * p * (1 - p)); return (n*p - 1.96*sd) / n, (n*p + 1.96*sd) / n
```
