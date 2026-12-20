//! Kernel: shared pure types. M0-02 provides ids, time and errors;
//! Actor/Capability/Ctx arrive in M0-27, text/CacheTag/Event in M0-28,
//! `BlockDocument` in M0-07. No I/O in this crate.

pub mod clock;
pub mod error;
pub mod ids;
pub mod time;

pub use clock::{Clock, FixedClock, SystemClock};
pub use error::{AppError, ErrorCode};
pub use ids::{CaseId, ChapterId, CommentId, MediaId, NotificationId, RevisionId, StoryId, UserId};
pub use time::Timestamp;
