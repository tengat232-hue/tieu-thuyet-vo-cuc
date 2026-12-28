//! Chapter content as a validated block document (ADR-008).
//! No HTML exists anywhere in the system; text is plain text.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::AppError;
use crate::text::is_direction;

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParagraphId(String);

impl ParagraphId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn is_valid(&self) -> bool {
        let len = self.0.chars().count();
        (1..=12).contains(&len)
            && self
                .0
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlockType {
    Paragraph,
    Heading,
    Quote,
    SceneBreak,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Bold,
    Italic,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, ToSchema)]
pub struct MarkSpan {
    pub mark: Mark,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, ToSchema)]
pub struct Block {
    #[schema(value_type = String)]
    pub id: ParagraphId,
    #[serde(rename = "type")]
    pub kind: BlockType,
    pub text: String,
    pub marks: Vec<MarkSpan>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, ToSchema)]
pub struct BlockDocument {
    pub version: u8,
    pub blocks: Vec<Block>,
}

const MAX_BLOCKS: usize = 5_000;
const MAX_TEXT_CHARS: usize = 20_000;
const MAX_SERIALIZED_BYTES: usize = 1_048_576;

fn invalid(path: String) -> AppError {
    let mut fields = BTreeMap::new();
    // Leak is avoided by mapping to a static message; the path is the key,
    // so it must be owned. AppError fields keys are String.
    fields.insert(path, "invalid");
    AppError::invalid("content.invalid", fields)
}

impl BlockDocument {
    /// Validate in document order; the error names exactly one field:
    /// the first failing path (`version`, `blocks`, `blocks[i].id`, ...).
    ///
    /// # Errors
    /// `content.invalid` (422) with the failing field path.
    pub fn validate(&self) -> Result<(), AppError> {
        if self.version != 1 {
            return Err(invalid("version".to_owned()));
        }
        if self.blocks.is_empty() || self.blocks.len() > MAX_BLOCKS {
            return Err(invalid("blocks".to_owned()));
        }
        let mut seen: HashSet<&str> = HashSet::with_capacity(self.blocks.len());
        for (i, block) in self.blocks.iter().enumerate() {
            if !block.id.is_valid() || !seen.insert(block.id.as_str()) {
                return Err(invalid(format!("blocks[{i}].id")));
            }
            Self::validate_text(i, block)?;
            Self::validate_marks(i, block)?;
        }
        let size = serde_json::to_vec(self).map_or(usize::MAX, |v| v.len());
        if size > MAX_SERIALIZED_BYTES {
            return Err(invalid("blocks".to_owned()));
        }
        Ok(())
    }

    fn validate_text(i: usize, block: &Block) -> Result<(), AppError> {
        let path = || format!("blocks[{i}].text");
        if block.kind == BlockType::SceneBreak {
            if !block.text.is_empty() {
                return Err(invalid(path()));
            }
            return Ok(());
        }
        let chars = block.text.chars().count();
        if chars == 0 || chars > MAX_TEXT_CHARS {
            return Err(invalid(path()));
        }
        // Verse keeps its lines: a line break may stand in a paragraph and
        // in a quote, never in a heading. Every other control character
        // and every direction character is refused (CN-02, #285).
        let verse = matches!(block.kind, BlockType::Paragraph | BlockType::Quote);
        let bad = block
            .text
            .chars()
            .any(|c| is_direction(c) || (c.is_control() && !(verse && c == '\n')));
        if bad {
            return Err(invalid(path()));
        }
        Ok(())
    }

    fn validate_marks(i: usize, block: &Block) -> Result<(), AppError> {
        if block.kind == BlockType::SceneBreak {
            if !block.marks.is_empty() {
                return Err(invalid(format!("blocks[{i}].marks")));
            }
            return Ok(());
        }
        let text_len = u32::try_from(block.text.chars().count()).unwrap_or(u32::MAX);
        // Per-kind sorted intervals (start -> end) keep overlap checks
        // near-linear while scanning marks in document order.
        let mut bold: BTreeMap<u32, u32> = BTreeMap::new();
        let mut italic: BTreeMap<u32, u32> = BTreeMap::new();
        for (j, span) in block.marks.iter().enumerate() {
            let path = || format!("blocks[{i}].marks[{j}]");
            if span.start >= span.end || span.end > text_len {
                return Err(invalid(path()));
            }
            let intervals = match span.mark {
                Mark::Bold => &mut bold,
                Mark::Italic => &mut italic,
            };
            let overlaps_prev = intervals
                .range(..=span.start)
                .next_back()
                .is_some_and(|(_, &end)| end > span.start);
            let overlaps_next = intervals
                .range(span.start..)
                .next()
                .is_some_and(|(&start, _)| start < span.end);
            if overlaps_prev || overlaps_next {
                return Err(invalid(path()));
            }
            intervals.insert(span.start, span.end);
        }
        Ok(())
    }

    pub fn paragraph_ids(&self) -> impl Iterator<Item = &ParagraphId> {
        self.blocks.iter().map(|b| &b.id)
    }

    #[must_use]
    pub fn word_count(&self) -> u32 {
        let words: usize = self
            .blocks
            .iter()
            .filter(|b| b.kind != BlockType::SceneBreak)
            .map(|b| b.text.split_whitespace().count())
            .sum();
        u32::try_from(words).unwrap_or(u32::MAX)
    }

    pub fn from_plain_text(text: &str, mut id_gen: impl FnMut() -> ParagraphId) -> Self {
        // Rule (blocks.from_plain_text.json, CN-02): one byte order mark at
        // the very start goes; CRLF and CR count as LF; a blank line
        // separates paragraphs and a single line break stays, so verse
        // keeps its lines. White space inside a line becomes one space and
        // none stays at its ends. Other control characters and direction
        // characters stay in the text, so `validate` refuses the document
        // with the path of the block: nothing is dropped in silence.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut paragraphs: Vec<String> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        for line in normalized.split('\n') {
            let line = imported_line(line);
            if line.is_empty() {
                if !current.is_empty() {
                    paragraphs.push(current.join("\n"));
                    current.clear();
                }
            } else {
                current.push(line);
            }
        }
        if !current.is_empty() {
            paragraphs.push(current.join("\n"));
        }
        let blocks = paragraphs
            .into_iter()
            .map(|text| Block {
                id: id_gen(),
                kind: BlockType::Paragraph,
                text,
                marks: Vec::new(),
            })
            .collect();
        Self { version: 1, blocks }
    }
}

/// One imported line: a run of white space (the tab and every character
/// with the Unicode property `White_Space` that is no control character)
/// becomes one space, and none stays at the ends. A line of white space
/// only becomes empty, which is a blank line.
fn imported_line(line: &str) -> String {
    let mut cleaned = String::with_capacity(line.len());
    let mut gap = false;
    for c in line.chars() {
        if c == '\t' || (c.is_whitespace() && !c.is_control()) {
            gap = true;
        } else {
            if gap && !cleaned.is_empty() {
                cleaned.push(' ');
            }
            gap = false;
            cleaned.push(c);
        }
    }
    cleaned
}
