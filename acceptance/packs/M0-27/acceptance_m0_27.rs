//! Retroactive acceptance tests for M0-27 (kernel: Actor, Capability, Ctx, pagination).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-27/` and checks
//! that every test below runs and passes.
#![allow(clippy::pedantic)]

use std::str::FromStr;

use kernel::{Actor, Capability, CapabilitySet, Cursor, Page, PageRequest, UserId};

const DOMAIN_TABLE: &[&str] = &[
    "library.manage",
    "comment.create",
    "rating.create",
    "report.create",
    "author.profile.create",
    "story.create",
    "story.manage.own",
    "chapter.manage.own",
    "media.upload",
    "comment.hide.own_story",
    "comment.reply.as_author",
    "moderation.queue.view",
    "story.review",
    "chapter.review",
    "story.hide.any",
    "chapter.hide.any",
    "comment.hide.any",
    "user.view",
    "user.suspend",
    "content.takedown",
    "user.ban",
    "user.roles.assign",
    "role.manage",
    "settings.manage",
    "flags.manage",
    "ranking.manage",
    "announcement.manage",
    "audit.view",
    "admin.dashboard.view",
    "owner.transfer",
];

fn user(caps: &[Capability]) -> Actor {
    Actor::User {
        id: UserId::new(),
        roles: vec![],
        capabilities: caps.iter().copied().collect(),
        verified: true,
        mfa_at: None,
        is_owner: false,
    }
}

mod capability {
    use super::*;

    #[test]
    fn all_names_match_domain_table() {
        let names: Vec<&str> = Capability::ALL.iter().map(Capability::as_str).collect();
        assert_eq!(names, DOMAIN_TABLE);
    }

    #[test]
    fn roundtrip_str() {
        for cap in Capability::ALL {
            assert_eq!(Capability::from_str(cap.as_str()).expect("from_str"), *cap);
            let json = serde_json::to_string(cap).expect("serialize");
            assert_eq!(json, format!("\"{}\"", cap.as_str()));
            assert_eq!(
                serde_json::from_str::<Capability>(&json).expect("deserialize"),
                *cap
            );
        }
        assert!(Capability::from_str("nope.nope").is_err());
    }

    #[test]
    fn set_contains_insert() {
        let mut set = CapabilitySet::default();
        assert!(!set.contains(Capability::LibraryManage));
        set.insert(Capability::LibraryManage);
        assert!(set.contains(Capability::LibraryManage));
        assert!(!set.contains(Capability::OwnerTransfer));
        let set2: CapabilitySet = [Capability::CommentCreate, Capability::RatingCreate]
            .into_iter()
            .collect();
        assert!(set2.contains(Capability::CommentCreate));
        assert!(set2.contains(Capability::RatingCreate));
        assert!(!set2.contains(Capability::LibraryManage));
    }
}

mod actor {
    use super::*;

    #[test]
    fn guest_requires_login_401() {
        let guest = Actor::Guest { device: None };
        let err = guest.require(Capability::CommentCreate).unwrap_err();
        assert_eq!(err.status, 401);
        assert_eq!(err.code, "auth.required");
        assert!(guest.user_id().is_none());
        assert!(!guest.can(Capability::CommentCreate));
    }

    #[test]
    fn user_without_cap_403() {
        let actor = user(&[Capability::LibraryManage]);
        let err = actor.require(Capability::StoryCreate).unwrap_err();
        assert_eq!(err.status, 403);
        assert_eq!(err.code, "auth.forbidden");
        assert!(actor.user_id().is_some());
        assert!(!actor.can(Capability::StoryCreate));
    }

    #[test]
    fn user_with_cap_ok() {
        let actor = user(&[Capability::StoryCreate]);
        assert!(actor.can(Capability::StoryCreate));
        actor.require(Capability::StoryCreate).expect("allowed");
    }
}

mod page {
    use super::*;

    #[test]
    fn limit_clamped() {
        assert_eq!(PageRequest::new(Some(0)).limit, 1);
        assert_eq!(PageRequest::new(Some(1)).limit, 1);
        assert_eq!(PageRequest::new(Some(50)).limit, 50);
        assert_eq!(PageRequest::new(Some(999)).limit, 50);
        assert_eq!(PageRequest::new(Some(10)).limit, 10);
    }

    #[test]
    fn default_20() {
        assert_eq!(PageRequest::new(None).limit, 20);
        assert_eq!(PageRequest::default().limit, 20);
    }

    #[test]
    fn cursor_roundtrip() {
        let cursor = Cursor::encode(&(42_u64, "abc".to_owned()));
        let back: (u64, String) = cursor.decode().expect("decode");
        assert_eq!(back, (42, "abc".to_owned()));
        assert_eq!(Cursor::encode(&42_u64).as_str(), "NDI");
        assert_eq!(Cursor::encode(&"a".to_owned()).as_str(), "ImEi");
    }

    #[test]
    fn tampered_cursor_422() {
        for raw in ["!!!not-base64!!!", "N", "not_json"] {
            let err = Cursor::from_raw(raw).decode::<u64>().unwrap_err();
            assert_eq!(err.status, 422, "raw={raw}");
            assert_eq!(err.code, "pagination.bad_cursor", "raw={raw}");
        }
    }

    #[test]
    fn serializes_next_cursor_camel() {
        let empty = Page {
            items: vec![1, 2],
            next_cursor: None,
        };
        assert_eq!(
            serde_json::to_string(&empty).expect("serialize"),
            "{\"items\":[1,2],\"nextCursor\":null}"
        );
        let more = Page {
            items: vec![1],
            next_cursor: Some(Cursor::encode(&7_u64)),
        };
        let json = serde_json::to_string(&more).expect("serialize");
        assert!(json.contains("\"nextCursor\":\""), "{json}");
    }
}
