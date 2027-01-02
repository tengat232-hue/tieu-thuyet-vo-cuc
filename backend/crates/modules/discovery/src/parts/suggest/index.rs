//! The sorted list of all word starts of all titles.

use std::cmp::Reverse;
use std::collections::HashMap;

use catalog::api::{SuggestEntry, search_words};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const BEST: usize = 8;
/// A beginning with more entries than this has its best stories computed in advance.
const LARGE: usize = 1_000;

/// A title from one of its words on, once without and once with accents (byte offsets).
struct Start {
    story: u32,
    plain: u32,
    spoken: u32,
}

/// The smallest comes first: the typed accents are missing, not the start of the title,
/// the place of the story by reads.
type Rank = (bool, bool, u32);

struct Large {
    /// The best without a look at accents, twice as many as are shown.
    any: Vec<Rank>,
    /// The best for each spelling with accents.
    spoken: HashMap<String, Vec<Rank>>,
}

pub struct Index {
    /// By reads, then by id, both descending.
    stories: Vec<SuggestEntry>,
    texts: Vec<(Box<str>, Box<str>)>,
    starts: Vec<Start>,
    large: HashMap<String, Large>,
}

/// The words with their accents, in small letters and in the composed form.
pub fn spoken(text: &str) -> String {
    let text: String = text.nfc().collect::<String>().to_lowercase();
    let words = text.split(|c: char| !c.is_alphanumeric() && !is_combining_mark(c));
    let words = words.filter(|word| !search_words(word).is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// The place where the first `count` characters end.
fn end_of(text: &str, count: usize) -> Option<usize> {
    let (at, letter) = text.char_indices().nth(count - 1)?;
    Some(at + letter.len_utf8())
}

/// Keeps the best `most` stories, each once with its best rank.
fn offer(best: &mut Vec<Rank>, most: usize, rank: Rank) {
    if best.len() == most && best.last().is_some_and(|last| *last <= rank) {
        return;
    }
    if let Some(old) = best.iter().position(|old| old.2 == rank.2) {
        if best[old] <= rank {
            return;
        }
        best.remove(old);
    }
    let place = best.partition_point(|old| *old < rank);
    best.insert(place, rank);
    best.truncate(most);
}

impl Index {
    pub fn new(mut stories: Vec<SuggestEntry>) -> Self {
        stories.sort_unstable_by_key(|s| (Reverse(s.total_reads), Reverse(s.story_id.as_uuid())));
        let mut texts = Vec::with_capacity(stories.len());
        let mut starts = Vec::new();
        for (story, entry) in (0_u32..).zip(&stories) {
            let plain = search_words(&entry.title).join(" ");
            let spoken = spoken(&entry.title);
            let begins = |text: &str| -> Vec<u32> {
                let bytes = (0_u32..).zip(text.bytes());
                let spaces = bytes.filter(|(_, byte)| *byte == b' ');
                let after = spaces.map(|(at, _)| at + 1);
                std::iter::once(0).chain(after).collect()
            };
            if !plain.is_empty() {
                let pairs = begins(&plain).into_iter().zip(begins(&spoken));
                starts.extend(pairs.map(|(plain, spoken)| Start {
                    story,
                    plain,
                    spoken,
                }));
            }
            texts.push((plain.into_boxed_str(), spoken.into_boxed_str()));
        }
        let mut index = Self {
            stories,
            texts,
            starts,
            large: HashMap::new(),
        };
        let mut starts = std::mem::take(&mut index.starts);
        starts.sort_unstable_by(|a, b| index.plain(a).cmp(index.plain(b)));
        starts.shrink_to_fit();
        index.starts = starts;
        index.prepare();
        index
    }

    fn plain(&self, start: &Start) -> &str {
        let from = usize::try_from(start.plain).unwrap_or_default();
        &self.text(start).0[from..]
    }

    fn spoken(&self, start: &Start) -> &str {
        let from = usize::try_from(start.spoken).unwrap_or_default();
        &self.text(start).1[from..]
    }

    fn text(&self, start: &Start) -> &(Box<str>, Box<str>) {
        &self.texts[usize::try_from(start.story).unwrap_or_default()]
    }

    /// The best stories of every beginning that very many entries share.
    fn prepare(&mut self) {
        let mut large = HashMap::new();
        for length in 2.. {
            let mut more = false;
            let mut from = 0;
            while from < self.starts.len() {
                let text = self.plain(&self.starts[from]);
                let Some(end) = end_of(text, length) else {
                    from += 1;
                    continue;
                };
                let prefix = &text[..end];
                let count = self.range(prefix, from);
                if count > LARGE {
                    large.insert(prefix.to_owned(), self.best_of(from, count, length));
                    more = true;
                }
                from += count;
            }
            if !more {
                break;
            }
        }
        self.large = large;
    }

    fn best_of(&self, from: usize, count: usize, length: usize) -> Large {
        let mut large = Large {
            any: Vec::new(),
            spoken: HashMap::new(),
        };
        for start in &self.starts[from..from + count] {
            let rank = (false, start.plain > 0, start.story);
            offer(&mut large.any, 2 * BEST, rank);
            let text = self.spoken(start);
            if let Some(end) = end_of(text, length) {
                let best = large.spoken.entry(text[..end].to_owned()).or_default();
                offer(best, BEST, rank);
            }
        }
        large
    }

    /// How many entries from `from` on begin with `prefix`.
    fn range(&self, prefix: &str, from: usize) -> usize {
        self.starts[from..].partition_point(|start| self.plain(start).starts_with(prefix))
    }

    /// The best stories for the words `plain`, which were typed as `typed`.
    pub fn find(&self, plain: &str, typed: &str) -> Vec<&SuggestEntry> {
        let accents = plain != typed;
        let same_length = plain.chars().count() == typed.chars().count();
        let mut best = Vec::new();
        if let Some(large) = self.large.get(plain).filter(|_| same_length && plain.len() < 3) {
            if accents {
                best.extend(large.spoken.get(plain).into_iter().flatten().copied());
            }
            for (_, later, story) in &large.any {
                offer(&mut best, BEST, (accents, *later, *story));
            }
        } else {
            for start in &self.starts {
                if !self.plain(start).starts_with(plain) {
                    continue;
                }
                let missing = accents && !self.spoken(start).starts_with(typed);
                offer(&mut best, BEST, (missing, start.plain > 0, start.story));
            }
        }
        let stories = best.into_iter().map(|(_, _, story)| story);
        stories
            .filter_map(|story| self.stories.get(usize::try_from(story).ok()?))
            .collect()
    }
}
