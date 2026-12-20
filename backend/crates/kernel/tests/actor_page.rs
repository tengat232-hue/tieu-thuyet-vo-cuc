use kernel::{Actor, Capability, CapabilitySet, Cursor, Page, PageRequest, UserId};
use std::str::FromStr;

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

#[test]
fn capability_all_names_match_domain_table() {
    let names: Vec<&str> = Capability::ALL.iter().map(Capability::as_str).collect();
    assert_eq!(names, DOMAIN_TABLE);
}

#[test]
fn capability_roundtrip_str() {
    for cap in Capability::ALL {
        assert_eq!(Capability::from_str(cap.as_str()).unwrap(), *cap);
        let json = serde_json::to_string(cap).unwrap();
        assert_eq!(json, format!("\"{}\"", cap.as_str()));
        assert_eq!(serde_json::from_str::<Capability>(&json).unwrap(), *cap);
    }
    assert!(Capability::from_str("nope.nope").is_err());
}

#[test]
fn capability_set_contains_insert() {
    let mut set = CapabilitySet::default();
    assert!(!set.contains(Capability::LibraryManage));
    set.insert(Capability::LibraryManage);
    assert!(set.contains(Capability::LibraryManage));
    assert!(!set.contains(Capability::OwnerTransfer));
    let set2: CapabilitySet = [Capability::CommentCreate, Capability::RatingCreate]
        .into_iter()
        .collect();
    assert!(set2.contains(Capability::CommentCreate));
    assert!(!set2.contains(Capability::LibraryManage));
}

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

#[test]
fn actor_guest_requires_login_401() {
    let guest = Actor::Guest { device: None };
    let err = guest.require(Capability::CommentCreate).unwrap_err();
    assert_eq!(err.status, 401);
    assert_eq!(err.code, "auth.required");
    assert!(guest.user_id().is_none());
    assert!(!guest.can(Capability::CommentCreate));
}

#[test]
fn actor_user_without_cap_403() {
    let actor = user(&[Capability::LibraryManage]);
    let err = actor.require(Capability::StoryCreate).unwrap_err();
    assert_eq!(err.status, 403);
    assert_eq!(err.code, "auth.forbidden");
    assert!(actor.user_id().is_some());
}

#[test]
fn actor_user_with_cap_ok() {
    let actor = user(&[Capability::StoryCreate]);
    assert!(actor.can(Capability::StoryCreate));
    actor.require(Capability::StoryCreate).unwrap();
}

#[test]
fn page_limit_clamped() {
    assert_eq!(PageRequest::new(Some(0)).limit, 1);
    assert_eq!(PageRequest::new(Some(999)).limit, 50);
    assert_eq!(PageRequest::new(Some(10)).limit, 10);
}

#[test]
fn page_default_20() {
    assert_eq!(PageRequest::new(None).limit, 20);
    assert_eq!(PageRequest::default().limit, 20);
}

#[test]
fn page_cursor_roundtrip() {
    let cursor = Cursor::encode(&(42_u64, "abc".to_string()));
    let back: (u64, String) = cursor.decode().unwrap();
    assert_eq!(back, (42, "abc".to_string()));
}

#[test]
fn page_tampered_cursor_422() {
    let cursor = Cursor::from_raw("!!!not-base64!!!");
    let err = cursor.decode::<u64>().unwrap_err();
    assert_eq!(err.status, 422);
    assert_eq!(err.code, "pagination.bad_cursor");
}

#[test]
fn page_serializes_next_cursor_camel() {
    let page = Page {
        items: vec![1, 2],
        next_cursor: None,
    };
    assert_eq!(
        serde_json::to_string(&page).unwrap(),
        "{\"items\":[1,2],\"nextCursor\":null}"
    );
    let page = Page {
        items: vec![1],
        next_cursor: Some(Cursor::encode(&7_u64)),
    };
    let json = serde_json::to_string(&page).unwrap();
    assert!(json.contains("\"nextCursor\":\""), "{json}");
}

#[test]
fn page_cursor_exact_encoding() {
    // JSON of 42 is "42" -> base64url "NDI"; of "a" is "\"a\"" -> "ImEi"
    assert_eq!(Cursor::encode(&42_u64).as_str(), "NDI");
    assert_eq!(Cursor::encode(&"a".to_string()).as_str(), "ImEi");
    assert_eq!(Cursor::encode(&1_u64).as_str(), "MQ");
    assert_eq!(Cursor::from_raw("NDI").decode::<u64>().unwrap(), 42);
    assert_eq!(Cursor::from_raw("MQ").decode::<u64>().unwrap(), 1);
    // single-char cursor is invalid length
    assert_eq!(
        Cursor::from_raw("N").decode::<u64>().unwrap_err().status,
        422
    );
}
