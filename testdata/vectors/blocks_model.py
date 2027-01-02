"""Reference model of the block rules (M0-07, CN-02). `generate.py` writes VECTORS.

A file of its own, so that a module that changes these rules can bring the new model and
its vectors in its acceptance pack, without a copy of the whole generator (CN-02).

PROTECTED: comes from acceptance/packs/CN-02/vectors/ (ADR-048).
"""
import unicodedata

NEW = ["M0-07 blocks::vectors_validate", "CN-02 blocks::vectors_from_plain_text"]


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
    ("newline_in_paragraph", doc(P(1, "a\nb")), None),
    ("tab_in_quote", doc(P(1, "a\tb", kind="quote")), "blocks[0].text"),
    ("nul_char", doc(P(1, "a\u0000b")), "blocks[0].text"),
    ("text_20001_chars", doc(P(1, "a" * 20001)), "blocks[0].text"),
    ("mark_start_equals_end", doc(P(1, "abc", [mk("bold", 1, 1)])), "blocks[0].marks[0]"),
    ("mark_end_past_len_astral", doc(P(1, "😀ab", [mk("bold", 0, 4)])), "blocks[0].marks[0]"),
    ("overlap_same_mark", doc(P(1, "abcdef", [mk("bold", 0, 3), mk("italic", 0, 6), mk("bold", 2, 5)])), "blocks[0].marks[2]"),
    # CN-02: verse, and what a sent document may not hold
    ("newline_in_heading", doc(P(1, "a\nb", kind="heading")), "blocks[0].text"),
    ("verse_mark_counts_the_line_break", doc(P(1, "ab\ncd", [mk("bold", 1, 5)])), None),
    ("verse_mark_past_the_end", doc(P(1, "ab\ncd", [mk("bold", 1, 6)])), "blocks[0].marks[0]"),
    ("tab_in_paragraph", doc(P(1, "a"), P(2, "a\tb")), "blocks[1].text"),
    ("tab_in_heading", doc(P(1, "a\tb", kind="heading")), "blocks[0].text"),
    ("carriage_return_in_paragraph", doc(P(1, "a\r\nb")), "blocks[0].text"),
    ("form_feed_in_paragraph", doc(P(1, "a\u000cb")), "blocks[0].text"),
    ("nul_in_quote", doc(P(1, "a\u0000b", kind="quote")), "blocks[0].text"),
    ("delete_in_paragraph", doc(P(1, "a\u007fb")), "blocks[0].text"),
    ("next_line_in_paragraph", doc(P(1, "a\u0085b")), "blocks[0].text"),
    ("override_in_paragraph", doc(P(1, "a"), P(2, "b"), P(3, "giá \u202e100")), "blocks[2].text"),
    ("embedding_in_quote", doc(P(1, "\u202aa\u202c", kind="quote")), "blocks[0].text"),
    ("isolate_in_paragraph", doc(P(1, "\u2066a\u2069")), "blocks[0].text"),
    ("arabic_letter_mark_in_heading", doc(P(1, "a\u061c", kind="heading")), "blocks[0].text"),
    ("left_to_right_mark_in_paragraph", doc(P(1, "\u200ea")), "blocks[0].text"),
    ("right_to_left_mark_in_paragraph", doc(P(1, "\u200fa")), "blocks[0].text"),
    ("text_is_checked_before_marks", doc(P(1, "a\u202eb", [mk("bold", 0, 9)])), "blocks[0].text"),
    ("valid_family_emoji", doc(P(1, "👨\u200d👩\u200d👧 về nhà")), None),
    ("valid_decomposed", doc(P(1, "Kie\u0302\u0301m To\u0302n Vo\u0302 Cu\u031b\u0323c")), None),
]
VECTORS["blocks.validate.json"] = {
    "rule": "docs: M0-07 validation rules. Offsets are Unicode scalar values. The error path names the first failing field in document order; for duplicate ids and overlapping same marks it is the later element.",
    "valid_text_max_chars": 20000,
    "consumers": NEW,
    "cases": [{"name": n, "document": d, "expected_error_path": e} for n, d, e in BLOCK_CASES]}

def word_count(document):
    return sum(len(b["text"].split()) for b in document["blocks"] if b["type"] != "scene_break")
WC = [("basic", doc(P(1, "Một hai ba"), P(2, "bốn năm"))),
      ("punctuation_token", doc(P(1, "Anh ấy — người lạ — bước vào."))),
      ("quote_newline", doc(P(1, "dòng một\ndòng hai", kind="quote"))),
      ("scene_break_zero", doc(P(1, "", kind="scene_break"))),
      ("extra_spaces", doc(P(1, "  a   b  "))),
      ("paragraph_verse", doc(P(1, "Trăm năm trong cõi người ta,\nChữ tài chữ mệnh khéo là ghét nhau.")))]
VECTORS["blocks.word_count.json"] = {"rule": "whitespace-separated tokens in non-scene_break blocks",
    "consumers": ["M0-07 blocks::vectors_word_count"],
    "cases": [{"name": n, "document": d, "expected": word_count(d)} for n, d in WC]}

def is_space(c):
    """White space that an import may turn into one space. Of the control characters only the tab counts."""
    return c == "\t" or (c.isspace() and unicodedata.category(c) != "Cc")

def from_plain_text(text):
    text = text[1:] if text.startswith("\ufeff") else text
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    paras, cur = [], []
    for line in text.split("\n"):
        words = [w for w in "".join(" " if is_space(c) else c for c in line).split(" ") if w]
        if words:
            cur.append(" ".join(words))
        elif cur:
            paras.append("\n".join(cur))
            cur = []
    if cur: paras.append("\n".join(cur))
    return [{"id": f"p{i}", "type": "paragraph", "text": p, "marks": []} for i, p in enumerate(paras, 1)]

DIRECTION = [0x061C, 0x200E, 0x200F, *range(0x202A, 0x202F), *range(0x2066, 0x206A)]
def error_path(blocks):
    """What `validate` says about an imported text: only its characters can be wrong."""
    if not blocks: return "blocks"
    for i, b in enumerate(blocks):
        if any((unicodedata.category(c) == "Cc" and c != "\n") or ord(c) in DIRECTION for c in b["text"]):
            return f"blocks[{i}].text"
    return None

FPT = [("two_paragraphs", "Đoạn một.\n\nĐoạn hai."),
       ("single_newlines_join", "dòng a\ndòng b\n\ndòng c"),
       ("crlf_and_blank_lines", "a\r\n\r\n\r\n  b  \r\n"),
       ("whitespace_only_lines", "x\n   \n\t\ny"),
       ("empty", ""),
       # CN-02
       ("verse", "Trăm năm trong cõi người ta,\nChữ tài chữ mệnh khéo là ghét nhau.\n\n"
                 "Trải qua một cuộc bể dâu,\nNhững điều trông thấy mà đau đớn lòng."),
       ("verse_with_every_line_end", "a\r\nb\rc\nd\r\n\r\ne\r\rf"),
       ("verse_lines_are_trimmed", "  a  \n\tb\t\n\u3000c\u00a0"),
       ("byte_order_mark", "\ufeffĐoạn một.\nDòng hai."),
       ("byte_order_mark_then_blank_line", "\ufeff\r\n\r\nĐoạn một."),
       ("byte_order_mark_alone", "\ufeff"),
       ("byte_order_mark_inside_stays", "a\ufeffb\n\n\ufeffc"),
       ("only_the_first_byte_order_mark_goes", "\ufeff\ufeffa"),
       ("tab_becomes_a_space", "a\tb\t\t c \t d"),
       ("other_white_space_becomes_a_space", "a\u00a0b\u3000\u2003c\u2028d\u2029e"),
       ("nul_stays_and_is_refused", "Đoạn một.\n\na\u0000b"),
       ("form_feed_stays_and_is_refused", "a\n\u000c\nb"),
       ("vertical_tab_stays_and_is_refused", "a\u000bb"),
       ("next_line_stays_and_is_refused", "a\u0085b"),
       ("escape_at_the_end_stays_and_is_refused", "a\n\nb\n\nc\u001b"),
       ("override_stays_and_is_refused", "a\n\nb\nc \u202edlo\u202c"),
       ("isolate_stays_and_is_refused", "\u2066a"),
       ("zero_width_joiner_stays", "👨\u200d👩\u200d👧 về nhà"),
       ("decomposed_stays_decomposed", "Kie\u0302\u0301m To\u0302n\nVo\u0302 Cu\u031b\u0323c"),
       ("html_is_text", "<script>alert(1)</script>\n<br>")]
VECTORS["blocks.from_plain_text.json"] = {
    "rule": "remove one byte order mark at the start → normalise CRLF/CR → every line: a run of white space (the tab, and Unicode White_Space that is no control character) becomes one space, none at the ends → blank lines separate paragraphs → the lines of a paragraph stay lines, joined with \\n; every other character stays; ids from a counter p1, p2, …; expected_error_path = what validate says about the result",
    "line_breaks": "kept",
    "consumers": ["M0-07 blocks::vectors_from_plain_text", "M0-11 seed", "CN-02 blocks::vectors_from_plain_text"],
    "cases": [{"name": n, "input": t, "expected_blocks": from_plain_text(t),
               "expected_error_path": error_path(from_plain_text(t))} for n, t in FPT]}
