//! Retroactive acceptance tests for M0-02 (kernel core types: ids, time, clock, error).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` for `ids::sqlx_roundtrip_uuid` (never skips).
#![allow(clippy::pedantic)]

use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::Duration;

use kernel::{
    AppError, CaseId, ChapterId, Clock, CommentId, FixedClock, MediaId, NotificationId, RevisionId,
    StoryId, SystemClock, Timestamp, UserId,
};
use sqlx::postgres::PgPoolOptions;

mod ids {
    use super::*;

    macro_rules! check_v7 {
        ($ty:ident) => {{
            let id = $ty::new();
            let s = id.to_string();
            assert_eq!(s.len(), 36, "{} length", stringify!($ty));
            assert_eq!(s.chars().nth(14), Some('7'), "{} version", stringify!($ty));
            let variant = s.chars().nth(19).expect("variant nibble");
            assert!(
                matches!(variant, '8' | '9' | 'a' | 'b'),
                "{} variant {variant}",
                stringify!($ty)
            );
        }};
    }

    macro_rules! check_str_roundtrip {
        ($ty:ident) => {{
            let id = $ty::new();
            let s = id.to_string();
            assert_eq!($ty::from_str(&s).expect("parse"), id);
            assert!($ty::from_str("not-a-uuid").is_err());
        }};
    }

    macro_rules! check_serde {
        ($ty:ident) => {{
            let id = $ty::new();
            let json = serde_json::to_string(&id).expect("serialize");
            assert_eq!(json, format!("\"{id}\""));
            assert_eq!(serde_json::from_str::<$ty>(&json).expect("deserialize"), id);
        }};
    }

    macro_rules! check_sqlx {
        ($pool:expr, $ty:ident) => {{
            let id = $ty::new();
            let back: $ty = sqlx::query_scalar("select $1")
                .bind(id)
                .fetch_one($pool)
                .await
                .expect("sqlx roundtrip");
            assert_eq!(back, id, "{}", stringify!($ty));
        }};
    }

    #[test]
    fn uuidv7_version() {
        let sample = UserId::new().to_string();
        assert_eq!(sample.len(), 36);
        assert_eq!(sample.chars().nth(14), Some('7'));
        check_v7!(UserId);
        check_v7!(StoryId);
        check_v7!(ChapterId);
        check_v7!(RevisionId);
        check_v7!(CommentId);
        check_v7!(MediaId);
        check_v7!(CaseId);
        check_v7!(NotificationId);
    }

    #[test]
    fn roundtrip_string() {
        let u = UserId::new();
        assert_eq!(UserId::from_str(&u.to_string()).expect("parse"), u);
        check_str_roundtrip!(UserId);
        check_str_roundtrip!(StoryId);
        check_str_roundtrip!(ChapterId);
        check_str_roundtrip!(RevisionId);
        check_str_roundtrip!(CommentId);
        check_str_roundtrip!(MediaId);
        check_str_roundtrip!(CaseId);
        check_str_roundtrip!(NotificationId);
    }

    #[test]
    fn serde_as_string() {
        let u = UserId::new();
        assert_eq!(
            serde_json::to_string(&u).expect("serialize"),
            format!("\"{u}\"")
        );
        check_serde!(UserId);
        check_serde!(StoryId);
        check_serde!(ChapterId);
        check_serde!(RevisionId);
        check_serde!(CommentId);
        check_serde!(MediaId);
        check_serde!(CaseId);
        check_serde!(NotificationId);
    }

    #[tokio::test]
    async fn sqlx_roundtrip_uuid() {
        let url =
            std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(10))
            .connect(&url)
            .await
            .expect("connect test postgres");
        check_sqlx!(&pool, UserId);
        check_sqlx!(&pool, StoryId);
        check_sqlx!(&pool, ChapterId);
        check_sqlx!(&pool, RevisionId);
        check_sqlx!(&pool, CommentId);
        check_sqlx!(&pool, MediaId);
        check_sqlx!(&pool, CaseId);
        check_sqlx!(&pool, NotificationId);
    }

    #[test]
    fn distinct_types_do_not_mix() {
        // Compile-fail doctest also lives in backend/crates/kernel/src/ids.rs.
        let type_ids = std::collections::HashSet::from([
            std::any::TypeId::of::<UserId>(),
            std::any::TypeId::of::<StoryId>(),
            std::any::TypeId::of::<ChapterId>(),
            std::any::TypeId::of::<RevisionId>(),
            std::any::TypeId::of::<CommentId>(),
            std::any::TypeId::of::<MediaId>(),
            std::any::TypeId::of::<CaseId>(),
            std::any::TypeId::of::<NotificationId>(),
        ]);
        assert_eq!(type_ids.len(), 8);
    }
}

mod time {
    use super::*;

    #[test]
    fn serializes_utc_z() {
        let ts: Timestamp = serde_json::from_str("\"2026-12-19T10:00:00Z\"").expect("parse");
        let out = serde_json::to_string(&ts).expect("serialize");
        assert_eq!(out, "\"2026-12-19T10:00:00Z\"");
        assert!(!out.contains("+00:00"));
    }

    #[test]
    fn offset_input_normalised_to_utc() {
        let plus: Timestamp = serde_json::from_str("\"2026-12-19T17:00:00+07:00\"").expect("parse");
        assert_eq!(
            serde_json::to_string(&plus).expect("serialize"),
            "\"2026-12-19T10:00:00Z\""
        );
        let minus: Timestamp =
            serde_json::from_str("\"2026-12-19T05:00:00-05:00\"").expect("parse");
        assert_eq!(minus, plus);
    }
}

mod clock {
    use super::*;

    #[test]
    fn fixed_advances() {
        let start: Timestamp = serde_json::from_str("\"2026-12-19T10:00:00Z\"").expect("parse");
        let clock = FixedClock::new(start);
        assert_eq!(clock.now(), start);
        assert_eq!(clock.now(), start);
        clock.advance(Duration::from_secs(90));
        assert_eq!(
            serde_json::to_string(&clock.now()).expect("serialize"),
            "\"2026-12-19T10:01:30Z\""
        );
        let _ = SystemClock.now();
    }
}

mod error {
    use super::*;

    #[test]
    fn display_hides_source() {
        let err = AppError::internal(anyhow::anyhow!("db password hunter2"));
        let shown = err.to_string();
        assert!(!shown.contains("hunter2"), "display leaked source: {shown}");
        assert!(shown.contains("internal.error"), "{shown}");
        assert!(shown.contains("500"), "{shown}");
    }

    #[test]
    fn constructors_set_status() {
        let nf = AppError::not_found("story.not_found");
        assert_eq!(nf.status, 404);
        assert_eq!(nf.code, "story.not_found");
        assert!(nf.source.is_none());
        assert!(nf.fields.is_none());

        let mut fields = BTreeMap::new();
        fields.insert("title".to_owned(), "required");
        let inv = AppError::invalid("story.invalid", fields);
        assert_eq!(inv.status, 422);
        assert_eq!(inv.code, "story.invalid");
        assert_eq!(inv.fields.expect("fields").get("title"), Some(&"required"));

        assert_eq!(AppError::forbidden("auth.forbidden").status, 403);
        assert_eq!(AppError::conflict("story.conflict").status, 409);

        let internal = AppError::internal(anyhow::anyhow!("boom"));
        assert_eq!(internal.status, 500);
        assert_eq!(internal.code, "internal.error");
        assert!(internal.source.is_some());
    }
}
