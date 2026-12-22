//! Architecture test crate (M0-33 verify stub, DO NOT MERGE).

#[must_use]
pub const fn stub_name() -> &'static str {
    "archtest"
}

#[cfg(test)]
mod tests {
    use super::stub_name;

    #[test]
    fn stub_name_is_archtest() {
        assert_eq!(stub_name(), "archtest");
    }
}
