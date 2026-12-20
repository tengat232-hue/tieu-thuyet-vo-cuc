//! Module plug-in definition and startup registry (M0-29 verify stub, DO NOT MERGE).

use std::collections::{HashMap, HashSet};
use std::fmt;

use axum::Router;
use kernel::{ErrorCode, is_valid_event_kind};
use utoipa::openapi::OpenApi;

use crate::jobs::{JobHandlerDef, ScheduleDef};
use crate::state::AppState;

#[derive(Debug, Clone, Copy)]
pub struct SubscriptionDef {
    pub event_kind: &'static str,
    pub handler_kind: &'static str,
}

pub struct ModuleDef {
    pub name: &'static str,
    pub routes: fn(Router<AppState>) -> Router<AppState>,
    pub openapi: fn() -> OpenApi,
    pub jobs: &'static [JobHandlerDef],
    pub subscriptions: &'static [SubscriptionDef],
    pub schedules: &'static [ScheduleDef],
    pub error_codes: &'static [ErrorCode],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    DuplicateJobKind(&'static str),
    DuplicateErrorCode(ErrorCode),
    UnknownHandler {
        event_kind: &'static str,
        handler_kind: &'static str,
    },
    InvalidEventKind(&'static str),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateJobKind(kind) => write!(f, "duplicate job kind: {kind}"),
            Self::DuplicateErrorCode(code) => write!(f, "duplicate error code: {code}"),
            Self::UnknownHandler {
                event_kind,
                handler_kind,
            } => write!(
                f,
                "subscription for {event_kind} references unknown handler: {handler_kind}"
            ),
            Self::InvalidEventKind(kind) => write!(f, "invalid event kind: {kind}"),
        }
    }
}

impl std::error::Error for RegistryError {}

pub struct Registry {
    jobs: Vec<JobHandlerDef>,
    schedules: Vec<ScheduleDef>,
    error_codes: Vec<ErrorCode>,
    subscribers: HashMap<&'static str, Vec<&'static str>>,
}

impl Registry {
    pub fn build(modules: &[ModuleDef]) -> Result<Self, RegistryError> {
        let mut job_kinds: HashSet<&'static str> = HashSet::new();
        let mut jobs: Vec<JobHandlerDef> = Vec::new();
        let mut schedules: Vec<ScheduleDef> = Vec::new();
        let mut error_set: HashSet<ErrorCode> = HashSet::new();
        let mut error_codes: Vec<ErrorCode> = Vec::new();

        for m in modules {
            for j in m.jobs {
                if !job_kinds.insert(j.kind) {
                    return Err(RegistryError::DuplicateJobKind(j.kind));
                }
                jobs.push(JobHandlerDef {
                    kind: j.kind,
                    handler: j.handler,
                    timeout: j.timeout,
                });
            }
            schedules.extend_from_slice(m.schedules);
            for &code in m.error_codes {
                if !error_set.insert(code) {
                    return Err(RegistryError::DuplicateErrorCode(code));
                }
                error_codes.push(code);
            }
        }

        let mut subscribers: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for m in modules {
            for sub in m.subscriptions {
                if !is_valid_event_kind(sub.event_kind) {
                    return Err(RegistryError::InvalidEventKind(sub.event_kind));
                }
                if !job_kinds.contains(sub.handler_kind) {
                    return Err(RegistryError::UnknownHandler {
                        event_kind: sub.event_kind,
                        handler_kind: sub.handler_kind,
                    });
                }
                subscribers
                    .entry(sub.event_kind)
                    .or_default()
                    .push(sub.handler_kind);
            }
        }

        Ok(Self {
            jobs,
            schedules,
            error_codes,
            subscribers,
        })
    }

    #[must_use]
    pub fn job_handlers(&self) -> Vec<JobHandlerDef> {
        self.jobs
            .iter()
            .map(|j| JobHandlerDef {
                kind: j.kind,
                handler: j.handler,
                timeout: j.timeout,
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
