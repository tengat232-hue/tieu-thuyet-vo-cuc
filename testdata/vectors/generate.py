#!/usr/bin/env python3
"""Reference generator for the shared test vectors (ADR-047). Owned by the chief engineer.

Pure Python 3 standard library. Each function below is the *reference model* of a rule written
in the docs; running this file rewrites every testdata/vectors/*.json. CI re-runs it and fails on
any diff, so the vectors can never drift from the reference. Coders never edit the JSON files;
a vector that seems wrong is reported as `BLOCKED: vector dispute — <file>#<case>`.
"""
import hashlib, ipaddress, json, math, os, unicodedata
from datetime import datetime, timedelta, timezone
from math import comb

HERE = os.path.dirname(os.path.abspath(__file__))

def write(name, doc):
    with open(os.path.join(HERE, name), "w", encoding="utf-8") as f:
        json.dump(doc, f, ensure_ascii=False, indent=2)
        f.write("\n")

# ---------------------------------------------------------------- text (M0-28)
def normalize_vi(s):
    s = unicodedata.normalize("NFC", s)
    s = s.replace("đ", "d").replace("Đ", "D")
    s = "".join(c for c in unicodedata.normalize("NFD", s) if not unicodedata.combining(c))
    s = s.lower()
    return " ".join(s.split())

def slugify(s):
    out, dash = [], False
    for c in normalize_vi(s):
        if ("a" <= c <= "z") or ("0" <= c <= "9"):
            out.append(c); dash = False
        elif not dash:
            out.append("-"); dash = True
    slug = "".join(out).strip("-")
    return slug[:80].rstrip("-")

def char_len(s):
    return len(unicodedata.normalize("NFC", s))

NFD = lambda s: unicodedata.normalize("NFD", s)
TEXT_INPUTS = [
    ("title", "Tiểu Thuyết Vô Cực"),
    ("d_stroke", "Đấu Phá Thương Khung!!"),
    ("lowercase_d", "đường đời"),
    ("horn_u_o", "Người Ơi"),
    ("stacked_tones", "Kiếm Hiệp Kỳ Duyên – Hồi Ức"),
    ("all_tone_marks", "a à á ả ã ạ ă ằ ắ ẳ ẵ ặ â ầ ấ ẩ ẫ ậ"),
    ("decomposed_input", NFD("Tiểu Thuyết Vô Cực")),
    ("digits", "Chương 123: Trở Về"),
    ("emoji", "Truyện hay 😀🔥 nhất"),
    ("extra_spaces", "  Vô   Cực \t Thiên\nĐạo  "),
    ("punctuation_only", "!!! ??? ..."),
    ("empty", ""),
    ("ascii", "Hello World 2026"),
    ("mixed_case_vowels", "ÔNG LÃO ĐÁNH CÁ"),
    ("long_title", "Một " * 40 + "Kết Thúc"),
]
write("text.normalize_vi.json", {
    "rule": "NFC → đ/Đ→d/D → remove combining marks (NFD) → lowercase → trim and collapse whitespace to one space",
    "consumers": ["M0-28 text::vectors_normalize_vi"],
    "cases": [{"name": n, "input": s, "expected": normalize_vi(s)} for n, s in TEXT_INPUTS]})
write("text.slugify.json", {
    "rule": "normalize_vi → every run of characters outside [a-z0-9] becomes one '-' → trim '-' → truncate to 80 → trim trailing '-'",
    "consumers": ["M0-28 text::vectors_slugify"],
    "cases": [{"name": n, "input": s, "expected": slugify(s)} for n, s in TEXT_INPUTS]})
write("text.char_len.json", {
    "rule": "number of Unicode scalar values after NFC",
    "consumers": ["M0-28 text::vectors_char_len"],
    "cases": [{"name": n, "input": s, "expected": char_len(s)} for n, s in TEXT_INPUTS + [
        ("astral_emoji", "😀"), ("combining_only_decomposed", NFD("ế"))]]})

# ---------------------------------------------------------------- cache tags / event kinds (M0-28)
U = "0190f1a2-3b4c-7d5e-8f60-718293a4b5c6"
write("kernel.cache_tag.json", {
    "rule": "Display/parse round trip; anything else parses to None",
    "consumers": ["M0-28 cache_tag::vectors"],
    "valid": [f"story:{U}", f"chapter:{U}", f"story-chapters:{U}", "genre:7", f"tag:{U}", "home",
              "rankings:hot", "rankings:weekly", "rankings:monthly", "rankings:all_time",
              "rankings:top_rated", "rankings:new", "latest", "announcement"],
    "invalid": ["", "story:", "story:not-a-uuid", f"Story:{U}", f"story:{U} ", "genre:-1", "genre:abc",
                "rankings:daily", "rankings:", "homepage", "tag:7", f"chapter:{U}:x"]})
write("kernel.event_kind.json", {
    "rule": "^[a-z_]+\\.[a-z_]+\\.v[0-9]+$",
    "consumers": ["M0-28 event::vectors_kind"],
    "valid": ["catalog.chapter_published.v1", "stats.read_counted.v12", "a.b.v0"],
    "invalid": ["ChapterPublished", "catalog.x", "catalog.chapter_published", "catalog.chapter-published.v1",
                "Catalog.chapter_published.v1", "catalog.chapter_published.v", "catalog..v1", ""]})

# ---------------------------------------------------------------- blocks (M0-07)
def P(i, text, marks=None, kind="paragraph"):
    return {"id": f"p{i}", "type": kind, "text": text, "marks": marks or []}
def doc(*blocks): return {"version": 1, "blocks": list(blocks)}
def mk(m, s, e): return {"mark": m, "start": s, "end": e}
BLOCK_CASES = [
    ("valid_basic", doc(P(1, "Một đoạn văn."), P(2, "Chương mới", kind="heading"), P(3, "", kind="scene_break"),
                        P(4, "Câu dẫn\ndòng hai", kind="quote")), None),
    ("valid_marks_touching", doc(P(1, "abcdef", [mk("bold", 0, 3), mk("bold", 3, 6)])), None),
    ("valid_marks_overlap_different", doc(P(1, "abcdef", [mk("bold", 0, 4), mk("italic", 2, 6)])), None),
    ("valid_mark_ends_at_len_astral", doc(P(1, "😀ab", [mk("italic", 1, 3)])), None),
    ("valid_html_is_text", doc(P(1, "<script>alert(1)</script>")), None),
    ("valid_id_charset", doc(P(1, "x") | {"id": "A_b-9"}), None),
    ("empty_document", doc(), "blocks"),
    ("bad_version", {"version": 2, "blocks": [P(1, "x")]}, "version"),
    ("duplicate_id", doc(P(1, "a"), P(2, "b") | {"id": "p1"}), "blocks[1].id"),
    ("id_too_long", doc(P(1, "a") | {"id": "abcdefghijklm"}), "blocks[0].id"),
    ("id_bad_char", doc(P(1, "a") | {"id": "p 1"}), "blocks[0].id"),
    ("id_empty", doc(P(1, "a") | {"id": ""}), "blocks[0].id"),
    ("paragraph_empty_text", doc(P(1, "")), "blocks[0].text"),
    ("scene_break_with_text", doc(P(1, "a"), P(2, "x", kind="scene_break")), "blocks[1].text"),
    ("scene_break_with_marks", doc(P(1, "", [mk("bold", 0, 1)], kind="scene_break")), "blocks[0].marks"),
    ("newline_in_paragraph", doc(P(1, "a\nb")), "blocks[0].text"),
    ("tab_in_quote", doc(P(1, "a\tb", kind="quote")), "blocks[0].text"),
    ("nul_char", doc(P(1, "a\u0000b")), "blocks[0].text"),
    ("text_20001_chars", doc(P(1, "a" * 20001)), "blocks[0].text"),
    ("mark_start_equals_end", doc(P(1, "abc", [mk("bold", 1, 1)])), "blocks[0].marks[0]"),
    ("mark_end_past_len_astral", doc(P(1, "😀ab", [mk("bold", 0, 4)])), "blocks[0].marks[0]"),
    ("overlap_same_mark", doc(P(1, "abcdef", [mk("bold", 0, 3), mk("italic", 0, 6), mk("bold", 2, 5)])), "blocks[0].marks[2]"),
]
write("blocks.validate.json", {
    "rule": "docs: M0-07 validation rules. Offsets are Unicode scalar values. The error path names the first failing field in document order; for duplicate ids and overlapping same marks it is the later element.",
    "valid_text_max_chars": 20000,
    "consumers": ["M0-07 blocks::vectors_validate"],
    "cases": [{"name": n, "document": d, "expected_error_path": e} for n, d, e in BLOCK_CASES]})

def word_count(document):
    return sum(len(b["text"].split()) for b in document["blocks"] if b["type"] != "scene_break")
WC = [("basic", doc(P(1, "Một hai ba"), P(2, "bốn năm"))),
      ("punctuation_token", doc(P(1, "Anh ấy — người lạ — bước vào."))),
      ("quote_newline", doc(P(1, "dòng một\ndòng hai", kind="quote"))),
      ("scene_break_zero", doc(P(1, "", kind="scene_break"))),
      ("extra_spaces", doc(P(1, "  a   b  ")))]
write("blocks.word_count.json", {"rule": "whitespace-separated tokens in non-scene_break blocks",
    "consumers": ["M0-07 blocks::vectors_word_count"],
    "cases": [{"name": n, "document": d, "expected": word_count(d)} for n, d in WC]})

def from_plain_text(text):
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    paras, cur = [], []
    for line in text.split("\n"):
        if line.strip() == "":
            if cur: paras.append(" ".join(cur)); cur = []
        else:
            cur.append(line.strip())
    if cur: paras.append(" ".join(cur))
    return [{"id": f"p{i}", "type": "paragraph", "text": " ".join(p.split()), "marks": []} for i, p in enumerate(paras, 1)]
FPT = [("two_paragraphs", "Đoạn một.\n\nĐoạn hai."),
       ("single_newlines_join", "dòng a\ndòng b\n\ndòng c"),
       ("crlf_and_blank_lines", "a\r\n\r\n\r\n  b  \r\n"),
       ("whitespace_only_lines", "x\n   \n\t\ny"),
       ("empty", "")]
write("blocks.from_plain_text.json", {
    "rule": "normalise CRLF/CR → split on runs of blank (whitespace-only) lines → join a paragraph's lines with one space → collapse spaces; ids from a counter p1, p2, …",
    "consumers": ["M0-07 blocks::vectors_from_plain_text", "M0-11 seed"],
    "cases": [{"name": n, "input": t, "expected_blocks": from_plain_text(t)} for n, t in FPT]})

# ---------------------------------------------------------------- splitMarks (M0-14)
ORDER = ["bold", "italic"]
def split_marks(text, marks):
    cps = list(text)
    if not cps: return []
    cuts = sorted({0, len(cps)} | {m["start"] for m in marks} | {m["end"] for m in marks})
    segs = []
    for a, b in zip(cuts, cuts[1:]):
        if a == b: continue
        active = sorted({m["mark"] for m in marks if m["start"] <= a and b <= m["end"]}, key=ORDER.index)
        piece = "".join(cps[a:b])
        if segs and segs[-1]["marks"] == active: segs[-1]["text"] += piece
        else: segs.append({"text": piece, "marks": active})
    return segs
SM = [("no_marks", "xin chào", []),
      ("one_bold", "abcdef", [mk("bold", 1, 3)]),
      ("overlap_bold_italic", "abcdef", [mk("bold", 0, 4), mk("italic", 2, 6)]),
      ("adjacent_same_mark_merged", "abcdef", [mk("bold", 0, 2), mk("bold", 2, 4)]),
      ("nested", "abcdefgh", [mk("italic", 0, 8), mk("bold", 2, 5)]),
      ("astral_offsets", "😀ab😀", [mk("bold", 1, 3)]),
      ("vietnamese_text", "Tiếng Việt có dấu", [mk("italic", 6, 10)]),
      ("whole_text", "abc", [mk("bold", 0, 3)]),
      ("empty_text", "", [])]
write("render.split_marks.json", {
    "rule": "segments cover the text in order; offsets are Unicode code points; each segment's marks are the marks whose range covers it, in the order [bold, italic]; adjacent segments with equal mark sets are merged; empty text → []",
    "consumers": ["M0-14 splitMarks vectors"],
    "cases": [{"name": n, "text": t, "marks": m, "expected": split_marks(t, m)} for n, t, m in SM]})

# ---------------------------------------------------------------- stats day + dedupe (M0-12)
VN = timezone(timedelta(hours=7))
def vn_day(ts): return datetime.fromisoformat(ts.replace("Z", "+00:00")).astimezone(VN).date().isoformat()
DAYS = ["2026-12-20T16:59:59Z", "2026-12-20T17:00:00Z", "2026-12-31T16:59:59.999Z", "2026-12-31T17:00:00Z",
        "2027-01-01T00:00:00Z", "2026-02-28T17:00:00Z", "2028-02-28T17:00:00Z"]
write("stats.vietnam_day.json", {"rule": "Vietnam calendar date = (UTC + 7 h).date, no DST",
    "consumers": ["M0-12 aggregator::vectors_vietnam_day"],
    "cases": [{"at": t, "expected_day": vn_day(t)} for t in DAYS]})

def dedupe_scenario(events, known):
    mem, db, outcomes, counts, dropped = set(), set(), [], {}, 0
    for e in events:
        if e == "FLUSH":
            for (day, v, c) in sorted(mem):
                if c not in known: dropped += 1; continue
                if (day, v, c) not in db:
                    db.add((day, v, c)); counts[f"{c}|{day}"] = counts.get(f"{c}|{day}", 0) + 1
            mem = set(); outcomes.append("flushed"); continue
        key = (vn_day(e["at"]), e["viewer"], e["chapter"])
        outcomes.append("duplicate" if key in mem else "accepted"); mem.add(key)
    return outcomes, dict(sorted(counts.items())), dropped
EV = [{"chapter": "c1", "viewer": "v1", "at": "2026-12-20T10:00:00Z"},
      {"chapter": "c1", "viewer": "v1", "at": "2026-12-20T16:00:00Z"},   # same VN day → duplicate
      {"chapter": "c1", "viewer": "v2", "at": "2026-12-20T10:00:01Z"},
      {"chapter": "c2", "viewer": "v1", "at": "2026-12-20T10:00:02Z"},
      {"chapter": "c9", "viewer": "v1", "at": "2026-12-20T10:00:03Z"},   # unknown chapter → dropped at flush
      "FLUSH",
      {"chapter": "c1", "viewer": "v1", "at": "2026-12-20T16:59:59Z"},   # already counted today → accepted in memory, not counted
      {"chapter": "c1", "viewer": "v1", "at": "2026-12-20T17:00:00Z"},   # next VN day → counts again
      "FLUSH"]
out, counts, dropped = dedupe_scenario(EV, {"c1", "c2"})
write("stats.dedupe_scenario.json", {
    "rule": "in-memory set per flush window (duplicate within the window); database unique key resolves duplicates across windows; unknown chapters dropped at flush",
    "consumers": ["M0-12 flush::vectors_dedupe_scenario (integration, TestDb)"],
    "fixtures": {"chapters": {"c1": "s1", "c2": "s1"}, "unknown": ["c9"]},
    "events": EV, "expected_outcomes": out, "expected_chapter_reads": counts, "expected_dropped_unknown": dropped})

# ---------------------------------------------------------------- viewer key (M0-31)
def ip_prefix(ip):
    a = ipaddress.ip_address(ip)
    if a.version == 6 and a.ipv4_mapped: a = a.ipv4_mapped
    net = ipaddress.ip_network(f"{a}/{24 if a.version == 4 else 48}", strict=False)
    return net.compressed
def viewer_key(device, ip):
    msg = "\x1f".join(["guest", device, ip_prefix(ip)]).encode()
    return hashlib.sha256(msg).digest()[:16].hex()
def user_key(uid): return hashlib.sha256("\x1f".join(["user", uid]).encode()).digest()[:16].hex()
VK = [("ipv4", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "203.0.113.57"),
      ("ipv4_same_prefix", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "203.0.113.200"),
      ("ipv4_other_prefix", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "203.0.114.57"),
      ("ipv6", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "2001:db8:abcd:12::1"),
      ("ipv6_same_48", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "2001:db8:abcd:ffff::9"),
      ("ipv4_mapped_v6", "6f1c2b3a-0d4e-4f5a-9b8c-7d6e5f4a3b2c", "::ffff:203.0.113.57"),
      ("other_device", "0a0b0c0d-1111-4222-8333-444455556666", "203.0.113.57")]
write("stats.viewer_key.json", {
    "rule": "guest: first 16 bytes of SHA-256(UTF-8 of 'guest' 0x1F device 0x1F prefix); prefix = /24 (IPv4) or /48 (IPv6) network in canonical text (RFC 5952), IPv4-mapped IPv6 treated as IPv4. user: SHA-256('user' 0x1F user_id)[0..16]",
    "consumers": ["M0-31 viewer::vectors", "Release 1 logged-in keys"],
    "cases": [{"name": n, "device": d, "ip": i, "prefix": ip_prefix(i), "expected_hex": viewer_key(d, i)} for n, d, i in VK],
    "user_cases": [{"user_id": u, "expected_hex": user_key(u)} for u in ["0190f1a2-3b4c-7d5e-8f60-718293a4b5c6"]]})

# ---------------------------------------------------------------- jobs back-off caps (M0-05)
write("jobs.backoff_cap.json", {"rule": "cap(attempt) = min(2^attempt × 5 s, 3600 s), attempt = number of the attempt that just failed (1-based); delay ~ Uniform[0, cap]",
    "consumers": ["M0-05 jobs::vectors_backoff_cap"],
    "cases": [{"attempt": a, "cap_seconds": min(2 ** a * 5, 3600)} for a in range(1, 13)]})

# ---------------------------------------------------------------- load-test verdict (M0-23)
def p_interval(n, p=0.95, z=1.96):
    sd = math.sqrt(n * p * (1 - p))
    return max(1, math.floor(n * p - z * sd)), min(n, math.ceil(n * p + z * sd))
write("load.percentile_interval.json", {
    "rule": "95% distribution-free interval for the p-quantile: 1-based ranks floor(np − 1.96√(np(1−p))) and ceil(np + 1.96√(np(1−p))), clamped to [1, n] (outer rounding is conservative)",
    "consumers": ["M0-23 verdict.vectors_percentile_interval"],
    "cases": [{"n": n, "p": 0.95, "expected_ranks": list(p_interval(n))} for n in (100, 500, 2000, 10000, 60000)]})

def quantile(xs, p):  # nearest rank
    s = sorted(xs)
    return s[max(1, math.ceil(p * len(s) - 1e-9)) - 1]
def batch_means(xs, p=0.95, k=10, t=2.262):
    n = len(xs)
    q = [quantile(xs[i * n // k:(i + 1) * n // k], p) for i in range(k)]
    mean = math.fsum(q) / k
    half = t * math.sqrt(math.fsum((x - mean) ** 2 for x in q) / (k - 1) / k)
    return [mean - half, mean + half]
def slow_wave(n):  # latency that drifts, as it does near saturation; integers only, so every language agrees
    out, x = [], 12345
    for i in range(n):
        x = (x * 1103515245 + 12345) % 2147483648
        out.append(50 + (x >> 16) % 100 + (300 if (i // 37) % 5 == 0 else 0))
    return out
write("load.batch_means.json", {
    "rule": "samples in time order; batch i of 10 is samples[floor(i*n/10) : floor((i+1)*n/10)]; quantile of a batch by nearest rank ceil(p*m); interval = mean of the 10 quantiles -/+ 2.262 * s / sqrt(10), with s the sample standard deviation (n-1)",
    "consumers": ["M0-23 verdict.vectors_batch_means"],
    "cases": [{"p": p, "samples": slow_wave(n), "expected": batch_means(slow_wave(n), p)} for n, p in ((100, 0.95), (237, 0.95), (1000, 0.95), (237, 0.5))]})

# ---------------------------------------------------------------- Release 1 mathematics (ALGORITHMS-MATH)
def wilson(k, n, z=1.96):
    if n == 0: return 0.0
    p = k / n
    return (p + z*z/(2*n) - z*math.sqrt(p*(1-p)/n + z*z/(4*n*n))) / (1 + z*z/n)
def lse2(a, b):
    if a == -math.inf: return b
    if b == -math.inf: return a
    return max(a, b) + math.log2(1 + 2 ** (-abs(a - b)))
def hot_L(events, H=12.0):
    L = -math.inf
    for t, w in events: L = lse2(L, math.log2(w) + t / H)
    return L
def gcra(arrivals, r, b):
    T = 1.0 / r; tau = (b - 1) * T; tat = -math.inf; out = []
    for t in arrivals:
        if t < tat - tau: out.append(False)
        else: tat = max(tat, t) + T; out.append(True)
    return out
def llr(k11, ra, rb, U):
    f = lambda x: x * math.log(x) if x > 0 else 0.0
    k12, k21 = ra - k11, rb - k11; k22 = U - ra - rb + k11
    return 2 * (f(k11) + f(k12) + f(k21) + f(k22) - f(ra) - f(U - ra) - f(rb) - f(U - rb) + f(U))
def anscombe_threshold(mu, z=4.0): return math.ceil(((2 * math.sqrt(mu + 3/8) + z) / 2) ** 2 - 3/8)
def empirical_bayes_C(stories):
    num = sum(sum((r - sum(rs)/len(rs))**2 for r in rs) for rs in stories if len(rs) >= 2)
    den = sum(len(rs) - 1 for rs in stories if len(rs) >= 2)
    sigma2 = num / den
    big = [rs for rs in stories if len(rs) >= 5]
    means = [sum(rs)/len(rs) for rs in big]; mbar = sum(means)/len(means)
    var_means = sum((x - mbar)**2 for x in means) / (len(means) - 1)
    tau2 = var_means - sum(sigma2/len(rs) for rs in big)/len(big)
    C = 50.0 if tau2 <= 0 else min(50.0, max(3.0, sigma2 / tau2))
    return sigma2, tau2, C
BAYES_STORIES = [[5,5,4,5,5,4,5], [3,4,3,2,3,4,3,3], [4,4,5,4,3,4], [2,1,2,3,2,2], [5,4,5,5,5,5,4,5,5], [4]]
s2, t2, C = empirical_bayes_C(BAYES_STORIES)
write("math.release1.json", {
    "source": "docs/ALGORITHMS-MATH.md; consumed by the Release 1 specs that implement each formula",
    "tolerance_relative": 1e-9,
    "wilson_lower_bound_z1_96": [{"likes": k, "votes": n, "expected": wilson(k, n)} for k, n in
                                 [(0, 1), (1, 1), (3, 3), (95, 100), (50, 100), (0, 10), (999, 1000)]],
    "bayes_posterior_mean": [{"sum": s, "n": n, "m": 4.5, "C": c, "expected": (s + c * 4.5) / (n + c)} for s, n, c in
                             [(10, 2, 3), (2400, 500, 3), (10, 2, 50), (0, 0, 10)]],
    "empirical_bayes_C": {"stories_ratings": BAYES_STORIES, "expected_sigma2": s2, "expected_tau2": t2, "expected_C": C,
                          "rule": "σ² pooled within-story over n≥2; τ² = sample var of means − mean(σ²/n), stories n≥5; C = clamp(σ²/τ², 3, 50), 50 if τ² ≤ 0"},
    "hot_log2_sum_H12": [{"events_hours_weight": ev, "expected_L": hot_L(ev)} for ev in
                         [[(0, 1)], [(0, 1), (12, 1)], [(0, 5), (6, 1), (30, 3)], [(1000, 1), (1000.5, 2)]]],
    "chapter_spam_bound": {"interval_hours": 6, "H": 12, "expected_bound_factor": 1 / (1 - 2 ** -0.5)},
    "gcra": [{"rate_per_s": 1, "burst": 3, "arrivals_s": a, "expected_accept": gcra(a, 1, 3)} for a in
             [[0, 0, 0, 0], [0, 0.5, 1, 1.5, 2, 2.5, 3], [0, 0, 0, 10, 10, 10, 10]]],
    "trigram_threshold": [{"n": n, "expected": max(0.25, (n - 2) / (n + 4) - 0.05)} for n in range(2, 13)],
    "llr_g2": [{"k11": k, "ra": a, "rb": b, "U": u, "expected": llr(k, a, b, u)} for k, a, b, u in
               [(2, 3, 3, 100000), (9000, 30000, 30000, 100000), (9300, 30000, 30000, 100000), (200, 300, 300, 100000)]],
    "anscombe_flag_threshold_z4": [{"mu": m, "expected_x": anscombe_threshold(m)} for m in (4, 25, 100, 1000)],
    "lsh_candidate_probability_b20_r5": [{"s": s, "expected": 1 - (1 - s ** 5) ** 20} for s in (0.3, 0.5, 0.7, 0.8, 0.9)],
    "phash_random_match_d8": sum(comb(64, k) for k in range(9)) / 2 ** 64,
})
print("vectors written")
