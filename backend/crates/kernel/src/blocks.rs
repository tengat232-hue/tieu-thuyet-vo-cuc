//! Chapter content as a validated block document (ADR-008).
//! VERIFY BRANCH ONLY: chief engineer's reference implementation, never merged.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::AppError;

const MAX_BLOCKS: usize = 5_000;
const MAX_TEXT_CHARS: usize = 20_000;
const MAX_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParagraphId(String);

impl ParagraphId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn is_valid(&self) -> bool {
        (1..=12).contains(&self.0.chars().count())
            && self
                .0
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockType {
    Paragraph,
    Heading,
    Quote,
    SceneBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Bold,
    Italic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkSpan {
    pub mark: Mark,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: ParagraphId,
    #[serde(rename = "type")]
    pub kind: BlockType,
    pub text: String,
    pub marks: Vec<MarkSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockDocument {
    pub version: u8,
    pub blocks: Vec<Block>,
}

fn invalid(path: String) -> AppError {
    let mut fields = BTreeMap::new();
    fields.insert(path, "invalid");
    AppError::invalid("content.invalid", fields)
}

/// Index of the first mark that is out of bounds or overlaps an earlier mark
/// of the same kind. `O(m log m)`.
fn first_bad_mark(marks: &[MarkSpan], len: usize) -> Option<usize> {
    let mut accepted: [BTreeMap<u32, u32>; 2] = [BTreeMap::new(), BTreeMap::new()];
    for (j, m) in marks.iter().enumerate() {
        let end_ok = usize::try_from(m.end).is_ok_and(|e| e <= len);
        if m.start >= m.end || !end_ok {
            return Some(j);
        }
        let set = &mut accepted[usize::from(m.mark == Mark::Italic)];
        let before = set
            .range(..=m.start)
            .next_back()
            .is_some_and(|(_, &e)| e > m.start);
        let after = set.range(m.start..).next().is_some_and(|(&s, _)| s < m.end);
        if before || after {
            return Some(j);
        }
        set.insert(m.start, m.end);
    }
    None
}

impl BlockDocument {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.version != 1 {
            return Err(invalid("version".into()));
        }
        if self.blocks.is_empty() || self.blocks.len() > MAX_BLOCKS {
            return Err(invalid("blocks".into()));
        }
        let mut seen = HashSet::with_capacity(self.blocks.len());
        for (i, b) in self.blocks.iter().enumerate() {
            if !b.id.is_valid() || !seen.insert(b.id.as_str()) {
                return Err(invalid(format!("blocks[{i}].id")));
            }
            let n = b.text.chars().count();
            if b.kind == BlockType::SceneBreak {
                if n != 0 {
                    return Err(invalid(format!("blocks[{i}].text")));
                }
                if !b.marks.is_empty() {
                    return Err(invalid(format!("blocks[{i}].marks")));
                }
                continue;
            }
            let bad_char = b
                .text
                .chars()
                .any(|c| c.is_control() && (c != '\n' || b.kind != BlockType::Quote));
            if n == 0 || n > MAX_TEXT_CHARS || bad_char {
                return Err(invalid(format!("blocks[{i}].text")));
            }
            if let Some(j) = first_bad_mark(&b.marks, n) {
                return Err(invalid(format!("blocks[{i}].marks[{j}]")));
            }
        }
        let size = serde_json::to_vec(self)
            .map_err(|e| AppError::internal(e.into()))?
            .len();
        if size > MAX_BYTES {
            return Err(invalid("blocks".into()));
        }
        Ok(())
    }

    pub fn paragraph_ids(&self) -> impl Iterator<Item = &ParagraphId> {
        self.blocks.iter().map(|b| &b.id)
    }

    pub fn word_count(&self) -> u32 {
        let n: usize = self
            .blocks
            .iter()
            .filter(|b| b.kind != BlockType::SceneBreak)
            .map(|b| b.text.split_whitespace().count())
            .sum();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    pub fn from_plain_text(text: &str, mut id_gen: impl FnMut() -> ParagraphId) -> BlockDocument {
        let norm = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut paragraphs: Vec<String> = Vec::new();
        let mut current: Vec<&str> = Vec::new();
        for line in norm.split('\n') {
            if line.trim().is_empty() {
                if !current.is_empty() {
                    paragraphs.push(current.join(" "));
                    current.clear();
                }
            } else {
                current.push(line);
            }
        }
        if !current.is_empty() {
            paragraphs.push(current.join(" "));
        }
        let blocks = paragraphs
            .iter()
            .map(|p| Block {
                id: id_gen(),
                kind: BlockType::Paragraph,
                text: p
                    .split(' ')
                    .filter(|w| !w.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
                marks: Vec::new(),
            })
            .collect();
        BlockDocument { version: 1, blocks }
    }
}
