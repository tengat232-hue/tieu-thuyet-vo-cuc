//! Throwaway: a source file with a non-ASCII name.

/// One more than `n`.
#[must_use]
pub fn next(n: u8) -> u8 {
    n.saturating_add(1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn next_is_one_more() {
        assert_eq!(super::next(4), 5);
    }
}
