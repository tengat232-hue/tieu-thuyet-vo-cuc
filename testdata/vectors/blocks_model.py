"""Reference model of the block rules (M0-07). `generate.py` writes VECTORS.

A file of its own, so that a module that changes these rules can bring the new model and
its vectors in its acceptance pack, without a copy of the whole generator (CN-02).
"""


def P(i, text, marks=None, kind="paragraph"):
    return {"id": f"p{i}", "type": kind, "text": text, "marks": marks or []}

def doc(*blocks): return {"version": 1, "blocks": list(blocks)}
def mk(m, s, e): return {"mark": m, "start": s, "end": e}
VECTORS = {}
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
VECTORS["blocks.validate.json"] = {
    "rule": "docs: M0-07 validation rules. Offsets are Unicode scalar values. The error path names the first failing field in document order; for duplicate ids and overlapping same marks it is the later element.",
    "valid_text_max_chars": 20000,
    "consumers": ["M0-07 blocks::vectors_validate"],
    "cases": [{"name": n, "document": d, "expected_error_path": e} for n, d, e in BLOCK_CASES]}

def word_count(document):
    return sum(len(b["text"].split()) for b in document["blocks"] if b["type"] != "scene_break")
WC = [("basic", doc(P(1, "Một hai ba"), P(2, "bốn năm"))),
      ("punctuation_token", doc(P(1, "Anh ấy — người lạ — bước vào."))),
      ("quote_newline", doc(P(1, "dòng một\ndòng hai", kind="quote"))),
      ("scene_break_zero", doc(P(1, "", kind="scene_break"))),
      ("extra_spaces", doc(P(1, "  a   b  ")))]
VECTORS["blocks.word_count.json"] = {"rule": "whitespace-separated tokens in non-scene_break blocks",
    "consumers": ["M0-07 blocks::vectors_word_count"],
    "cases": [{"name": n, "document": d, "expected": word_count(d)} for n, d in WC]}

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
VECTORS["blocks.from_plain_text.json"] = {
    "rule": "normalise CRLF/CR → split on runs of blank (whitespace-only) lines → join a paragraph's lines with one space → collapse spaces; ids from a counter p1, p2, …",
    "consumers": ["M0-07 blocks::vectors_from_plain_text", "M0-11 seed"],
    "cases": [{"name": n, "input": t, "expected_blocks": from_plain_text(t)} for n, t in FPT]}
