//! Module plug-in interface and registry (M0-29, INTEGRATION section 4).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use axum::Router;
use futures::future::BoxFuture;
use kernel::{AppError, ErrorCode};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::jobs::{JobHandlerDef, ScheduleDef};
use crate::state::AppState;

#[derive(Debug, Clone, Copy)]
pub struct SubscriptionDef {
    pub event_kind: &'static str,
    pub handler_kind: &'static str,
}

#[derive(Clone, Copy)]
pub struct ModuleDef {
    pub name: &'static str,
    pub routes: fn(Router<AppState>) -> Router<AppState>,
    pub openapi: fn() -> utoipa::openapi::OpenApi,
    pub jobs: &'static [JobHandlerDef],
    pub subscriptions: &'static [SubscriptionDef],
    pub schedules: &'static [ScheduleDef],
    pub error_codes: &'static [ErrorCode],
    /// Long-running tasks that `vocuc serve` starts and stops with the process (M0-31 contract).
    pub background: &'static [BackgroundDef],
}

/// The function a background task runs: it gets the application state and a token that
/// is cancelled at shutdown. It must return soon after the token is cancelled.
pub type BackgroundFn = fn(AppState, CancellationToken) -> BoxFuture<'static, ()>;

/// A module's background task, such as the stats flush timer (M0-31).
#[derive(Clone, Copy)]
pub struct BackgroundDef {
    pub name: &'static str,
    pub run: BackgroundFn,
}

impl fmt::Debug for BackgroundDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundDef")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// The running background tasks of all modules.
///
/// `vocuc serve` starts them before it accepts connections and stops them after the
/// HTTP drain, so work that requests handed to a task (for example buffered reads) is
/// still flushed. The token is not linked to the shutdown signal for that reason.
pub struct BackgroundTasks {
    token: CancellationToken,
    tasks: Vec<(&'static str, JoinHandle<()>)>,
}

impl BackgroundTasks {
    /// Spawns every `background` entry of `modules`, in order. Needs a Tokio runtime.
    #[must_use]
    pub fn start(modules: &[ModuleDef], state: &AppState) -> Self {
        let token = CancellationToken::new();
        let tasks = modules
            .iter()
            .flat_map(|module| module.background.iter())
            .map(|def| {
                (
                    def.name,
                    tokio::spawn((def.run)(state.clone(), token.clone())),
                )
            })
            .collect();
        Self { token, tasks }
    }

    /// The names of the started tasks, in start order.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.tasks.iter().map(|(name, _)| *name).collect()
    }

    /// Cancels the token, then waits for the tasks for at most `grace` in total.
    /// Tasks still running at the deadline are aborted; their names are returned.
    /// A task that panicked counts as finished (the panic is logged).
    pub async fn stop(self, grace: Duration) -> Vec<&'static str> {
        self.token.cancel();
        let deadline = tokio::time::Instant::now() + grace;
        let mut unfinished = Vec::new();
        for (name, mut handle) in self.tasks {
            match tokio::time::timeout_at(deadline, &mut handle).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::error!(task = name, error = %err, "background task failed");
                }
                Err(_) => {
                    handle.abort();
                    unfinished.push(name);
                }
            }
        }
        unfinished
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    DuplicateJobKind(&'static str),
    DuplicateErrorCode(ErrorCode),
    UnknownHandler(&'static str),
    InvalidEventKind(&'static str),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateJobKind(kind) => write!(f, "duplicate job kind: {kind}"),
            Self::DuplicateErrorCode(code) => write!(f, "duplicate error code: {code}"),
            Self::UnknownHandler(kind) => {
                write!(f, "subscription to unknown handler kind: {kind}")
            }
            Self::InvalidEventKind(kind) => write!(f, "invalid event kind: {kind}"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Built once from all module definitions; validated at build time.
pub struct Registry {
    job_handlers: Vec<JobHandlerDef>,
    schedules: Vec<ScheduleDef>,
    error_codes: Vec<ErrorCode>,
    subscribers: HashMap<&'static str, Vec<&'static str>>,
}

impl Registry {
    /// # Errors
    /// Duplicate job kind, duplicate error code, subscription to an
    /// unknown handler, or a malformed event kind — naming the culprit.
    pub fn build(modules: &[ModuleDef]) -> Result<Self, RegistryError> {
        let mut job_kinds: HashSet<&'static str> = HashSet::new();
        let mut error_codes_seen: HashSet<ErrorCode> = HashSet::new();
        let mut job_handlers = Vec::new();
        let mut schedules = Vec::new();
        let mut error_codes = Vec::new();
        for module in modules {
            for job in module.jobs {
                if !job_kinds.insert(job.kind) {
                    return Err(RegistryError::DuplicateJobKind(job.kind));
                }
                job_handlers.push(JobHandlerDef {
                    kind: job.kind,
                    handler: job.handler,
                    timeout: job.timeout,
                });
            }
            for code in module.error_codes {
                if !error_codes_seen.insert(code) {
                    return Err(RegistryError::DuplicateErrorCode(code));
                }
                error_codes.push(*code);
            }
            schedules.extend_from_slice(module.schedules);
        }
        let mut subscribers: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for module in modules {
            for sub in module.subscriptions {
                if !kernel::is_valid_event_kind(sub.event_kind) {
                    return Err(RegistryError::InvalidEventKind(sub.event_kind));
                }
                if !job_kinds.contains(sub.handler_kind) {
                    return Err(RegistryError::UnknownHandler(sub.handler_kind));
                }
                subscribers
                    .entry(sub.event_kind)
                    .or_default()
                    .push(sub.handler_kind);
            }
        }
        Ok(Self {
            job_handlers,
            schedules,
            error_codes,
            subscribers,
        })
    }

    #[must_use]
    pub fn job_handlers(&self) -> Vec<JobHandlerDef> {
        self.job_handlers
            .iter()
            .map(|job| JobHandlerDef {
                kind: job.kind,
                handler: job.handler,
                timeout: job.timeout,
            })
            .collect()
    }

    #[must_use]
    pub fn schedules(&self) -> Vec<ScheduleDef> {
        self.schedules.clone()
    }

    #[must_use]
    pub fn error_codes(&self) -> Vec<ErrorCode> {
        self.error_codes.clone()
    }

    #[must_use]
    pub fn subscribers(&self, event_kind: &str) -> &[&'static str] {
        self.subscribers.get(event_kind).map_or(&[], Vec::as_slice)
    }
}

/// A route or facade that is declared but not built yet (PL-01): 501, and the
/// source names the part for the log. `scripts/check-release.py` refuses a
/// release while such a call exists in the source.
#[must_use]
pub fn not_built(part: &'static str) -> AppError {
    AppError {
        code: "server.not_built",
        status: 501,
        fields: None,
        source: Some(anyhow::anyhow!("{part} is declared but not built yet")),
        details: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{JobContext, JobError};
    use std::future::Future;
    use std::pin::Pin;
    use std::time::Duration;

    fn handler(
        _ctx: JobContext,
        _payload: serde_json::Value,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
        Box::pin(async { Ok(()) })
    }

    const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
        kind: "a.handler",
        handler,
        timeout: Duration::from_secs(1),
    }];

    fn module(
        jobs: &'static [JobHandlerDef],
        subs: &'static [SubscriptionDef],
        codes: &'static [ErrorCode],
    ) -> ModuleDef {
        ModuleDef {
            name: "test",
            routes: |r| r,
            openapi: utoipa::openapi::OpenApi::default,
            jobs,
            subscriptions: subs,
            schedules: &[],
            error_codes: codes,
            background: &[],
        }
    }

    #[test]
    fn build_ok_and_accessors() {
        let registry = Registry::build(&[module(
            JOBS,
            &[SubscriptionDef {
                event_kind: "catalog.chapter_published.v1",
                handler_kind: "a.handler",
            }],
            &["story.not_found"],
        )])
        .unwrap();
        assert_eq!(registry.job_handlers().len(), 1);
        assert_eq!(registry.job_handlers()[0].kind, "a.handler");
        assert_eq!(registry.schedules().len(), 0);
        assert_eq!(registry.error_codes(), vec!["story.not_found"]);
        assert_eq!(
            registry.subscribers("catalog.chapter_published.v1"),
            &["a.handler"]
        );
        assert_eq!(registry.subscribers("nope.nope.v1").len(), 0);
    }

    #[test]
    fn rejections_name_the_culprit() {
        let dup_job = Registry::build(&[module(JOBS, &[], &[]), module(JOBS, &[], &[])]);
        assert!(matches!(
            dup_job,
            Err(RegistryError::DuplicateJobKind("a.handler"))
        ));
        let dup_code = Registry::build(&[module(&[], &[], &["x.y"]), module(&[], &[], &["x.y"])]);
        assert!(matches!(
            dup_code,
            Err(RegistryError::DuplicateErrorCode("x.y"))
        ));
        let unknown = Registry::build(&[module(
            &[],
            &[SubscriptionDef {
                event_kind: "a.b.v1",
                handler_kind: "ghost.handler",
            }],
            &[],
        )]);
        assert!(matches!(
            unknown,
            Err(RegistryError::UnknownHandler("ghost.handler"))
        ));
        let bad_kind = Registry::build(&[module(
            JOBS,
            &[SubscriptionDef {
                event_kind: "Not Valid",
                handler_kind: "a.handler",
            }],
            &[],
        )]);
        assert!(matches!(
            bad_kind,
            Err(RegistryError::InvalidEventKind("Not Valid"))
        ));
        for err in [
            RegistryError::DuplicateJobKind("k"),
            RegistryError::DuplicateErrorCode("c"),
            RegistryError::UnknownHandler("h"),
            RegistryError::InvalidEventKind("e"),
        ] {
            assert_ne!(err.to_string().len(), 0);
        }
    }
}
