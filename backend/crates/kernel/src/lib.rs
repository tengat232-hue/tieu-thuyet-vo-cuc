//! Kernel: shared pure types. M0-02 provides ids, time and errors;
//! Actor/Capability/Ctx arrive in M0-27, text/CacheTag/Event in M0-28,
//! `BlockDocument` in M0-07. No I/O in this crate.

pub mod actor;
pub mod blocks;
pub mod capability;
pub mod clock;
pub mod ctx;
pub mod error;
pub mod ids;
pub mod page;
pub mod time;

pub use actor::{Actor, DeviceKey, RoleKey};
pub use blocks::{Block, BlockDocument, BlockType, Mark, MarkSpan, ParagraphId};
pub use capability::{Capability, CapabilitySet};
pub use clock::{Clock, FixedClock, SystemClock};
pub use ctx::{Ctx, RequestId};
pub use error::{AppError, ErrorCode};
pub use ids::{CaseId, ChapterId, CommentId, MediaId, NotificationId, RevisionId, StoryId, UserId};
pub use page::{Cursor, Page, PageRequest};
pub use time::Timestamp;
