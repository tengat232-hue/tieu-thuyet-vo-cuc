//! Ports to outside systems (M0-30, ARCHITECTURE section 10): the
//! backend talks to Next.js only through `PageRevalidator`.

mod revalidator;

#[cfg(feature = "testing")]
pub use revalidator::{Call, FakeRevalidator};
pub use revalidator::{NextJsRevalidator, NoopRevalidator, PageRevalidator, PortError, WarmReport};
