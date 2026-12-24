//! Ports to outside systems (M0-30, ARCHITECTURE section 10): the
//! backend talks to Next.js only through `PageRevalidator`.

mod alerter;
mod captcha;
mod cdn;
mod mailer;
mod revalidator;
mod store;

pub use alerter::{Alert, Alerter, LogAlerter};
pub use captcha::{Captcha, KeylessCaptcha};
pub use cdn::{CdnPurger, NoCdn};
pub use mailer::{LogMailer, Mail, Mailer};
pub use store::{NoStore, ObjectKey, ObjectStore};

#[cfg(feature = "testing")]
pub use revalidator::{Call, FakeRevalidator};
pub use revalidator::{NextJsRevalidator, NoopRevalidator, PageRevalidator, PortError, WarmReport};
