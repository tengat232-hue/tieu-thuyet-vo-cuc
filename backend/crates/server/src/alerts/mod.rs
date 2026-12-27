//! Alerts without false alarms (OP-02, ALGORITHMS-R1 section 21).
#![allow(clippy::pedantic)]

pub mod forecast;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use kernel::{AppError, Clock, Timestamp};
use platform::ports::{Alert, Alerter};
use platform::{Config, Db, with_tx};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Duration as Span, OffsetDateTime};
use tokio_util::sync::CancellationToken;

use forecast::Holt;

fn db_err(error: sqlx::Error) -> AppError {
    AppError::internal(error.into())
}

fn minute(clock: &Arc<dyn Clock>) -> i64 {
    clock.now().as_offset().unix_timestamp().div_euclid(60)
}

/// Requests and errors of each minute, until they are stored.
pub struct RequestCounts {
    clock: Arc<dyn Clock>,
    counts: Mutex<BTreeMap<i64, (i64, i64)>>,
}

async fn count_one(
    State(counts): State<Arc<RequestCounts>>,
    request: Request,
    next: Next,
) -> Response {
    let probe = matches!(request.uri().path(), "/health" | "/ready");
    let response = next.run(request).await;
    if !probe {
        let error = i64::from(response.status().is_server_error());
        counts.add(minute(&counts.clock), 1, error);
    }
    response
}

impl RequestCounts {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            counts: Mutex::default(),
        }
    }

    pub fn count(self: &Arc<Self>, router: Router) -> Router {
        router.layer(from_fn_with_state(Arc::clone(self), count_one))
    }

    fn add(&self, minute: i64, requests: i64, errors: i64) {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = counts.entry(minute).or_default();
        entry.0 += requests;
        entry.1 += errors;
    }

    pub async fn flush(&self, db: &Db) -> Result<(), AppError> {
        let taken =
            std::mem::take(&mut *self.counts.lock().unwrap_or_else(PoisonError::into_inner));
        let rows: Vec<(i64, i64, i64)> = taken.iter().map(|(m, (r, e))| (*m, *r, *e)).collect();
        let stored = with_tx(db, |conn| {
            Box::pin(async move {
                for (minute, requests, errors) in rows {
                    sqlx::query(
                        "insert into platform.request_counts (minute, requests, errors)
                         values ($1, $2, $3)
                         on conflict (minute) do update set
                                requests = request_counts.requests + excluded.requests,
                                errors = request_counts.errors + excluded.errors",
                    )
                    .bind(minute)
                    .bind(requests)
                    .bind(errors)
                    .execute(&mut *conn)
                    .await
                    .map_err(db_err)?;
                }
                Ok(())
            })
        })
        .await;
        if stored.is_err() {
            for (minute, (requests, errors)) in taken {
                self.add(minute, requests, errors);
            }
        }
        stored
    }

    pub async fn run(self: Arc<Self>, db: Db, shutdown: CancellationToken) {
        loop {
            let last = tokio::select! {
                () = shutdown.cancelled() => true,
                () = tokio::time::sleep(Duration::from_secs(10)) => false,
            };
            let _ = self.flush(&db).await;
            if last {
                return;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Disk {
    pub used: u64,
    pub capacity: u64,
}

pub struct Sources {
    pub state_dir: Option<PathBuf>,
    pub disk: Arc<dyn Fn() -> std::io::Result<Disk> + Send + Sync>,
}

impl Sources {
    pub fn from_config(config: &Config) -> Self {
        let path = config.state_dir.clone().unwrap_or_else(|| "/".into());
        Self {
            state_dir: config.state_dir.clone(),
            disk: Arc::new(move || {
                let disk = rustix::fs::statvfs(&path)?;
                Ok(Disk {
                    used: (disk.f_blocks - disk.f_bfree) * disk.f_frsize,
                    capacity: disk.f_blocks * disk.f_frsize,
                })
            }),
        }
    }
}

/// Time between two rounds.
pub const EVERY: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct Backup {
    backup_at: Timestamp,
    // Not there is damaged; `null` is no second machine.
    #[serde(deserialize_with = "Option::deserialize")]
    collected_at: Option<Timestamp>,
    waiting_bytes: u64,
}

#[derive(Deserialize)]
struct Certificate {
    expires_at: Timestamp,
}

fn read<T: serde::de::DeserializeOwned>(dir: &Path, file: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(dir.join(file)).ok()?).ok()
}

/// A kind of alert, and what is wrong with it now.
type Finding = (&'static str, Option<String>);

fn files(dir: &Path, now: OffsetDateTime) -> Vec<Finding> {
    let age = |at: Timestamp| now - at.as_offset();
    let soon = -Span::minutes(5);
    let backup = read::<Backup>(dir, "backup.json").filter(|backup| {
        age(backup.backup_at) >= soon && backup.collected_at.is_none_or(|at| age(at) >= soon)
    });
    let left = read::<Certificate>(dir, "certificate.json").map(|c| c.expires_at.as_offset() - now);
    let mut found = match backup {
        None => vec![
            (
                "backup",
                Some("Báo cáo sao lưu bị thiếu hoặc hỏng.".to_owned()),
            ),
            ("collection", None),
            ("wal", None),
        ],
        Some(backup) => {
            let old = age(backup.backup_at);
            let collected = backup.collected_at.map(age);
            vec![
                (
                    "backup",
                    (old > Span::hours(26)).then(|| {
                        format!(
                            "Bản sao lưu cuối đã {} giờ (giới hạn 26).",
                            old.whole_hours()
                        )
                    }),
                ),
                (
                    "collection",
                    collected.filter(|age| *age > Span::minutes(30)).map(|age| {
                        format!(
                            "Máy thứ hai không lấy bản sao {} phút (giới hạn 30).",
                            age.whole_minutes()
                        )
                    }),
                ),
                (
                    "wal",
                    (backup.waiting_bytes >= 1 << 30).then(|| {
                        format!(
                            "{} MiB WAL đang chờ (giới hạn 1024).",
                            backup.waiting_bytes >> 20
                        )
                    }),
                ),
            ]
        }
    };
    let certificate = match left {
        None => Some("Báo cáo chứng chỉ bị thiếu hoặc hỏng.".to_owned()),
        Some(left) => (left < Span::days(14))
            .then(|| format!("Chứng chỉ còn {} ngày (giới hạn 14).", left.whole_days())),
    };
    found.push(("certificate", certificate));
    found
}

pub struct Alerts {
    db: Db,
    alerter: Arc<dyn Alerter>,
    clock: Arc<dyn Clock>,
    sources: Sources,
    fresh: std::sync::atomic::AtomicBool,
}

struct Message {
    kind: &'static str,
    text: String,
    over: bool,
}

impl Alerts {
    pub fn new(db: Db, alerter: Arc<dyn Alerter>, clock: Arc<dyn Clock>, sources: Sources) -> Self {
        Self {
            db,
            alerter,
            clock,
            sources,
            fresh: true.into(),
        }
    }

    pub async fn run(self, every: Duration, shutdown: CancellationToken) {
        let mut down = false;
        loop {
            let round = tokio::select! {
                () = shutdown.cancelled() => return,
                round = self.round() => round,
            };
            match round {
                Ok(()) => {
                    if std::mem::take(&mut down) {
                        tracing::info!("alert checks work again");
                    }
                }
                Err(e) if !down => {
                    down = true;
                    tracing::warn!(
                        error = format!("{:#}", anyhow::Error::from(e)),
                        "alert checks failed"
                    );
                }
                Err(_) => {}
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
        }
    }

    pub async fn round(&self) -> Result<(), AppError> {
        let now = self.clock.now().as_offset();
        let disk = (self.sources.disk)().ok().filter(|disk| disk.capacity > 0);
        let mut found = match &self.sources.state_dir {
            Some(dir) => files(dir, now),
            None => Vec::new(),
        };
        let fresh = self.fresh.swap(false, std::sync::atomic::Ordering::SeqCst);
        let messages = with_tx(&self.db, |conn| {
            Box::pin(async move {
                let Some(checks) = take_minute(conn, now).await? else {
                    return Ok(Vec::new());
                };
                if fresh {
                    sqlx::query("delete from platform.alert_state")
                        .execute(&mut *conn)
                        .await
                        .map_err(db_err)?;
                }
                let (measured, deaths) = measure(conn, now).await?;
                found.extend(measured);
                found.push(("disk", judge_disk(conn, now, disk, checks).await?));
                let mut messages = Vec::new();
                for finding in found {
                    messages.extend(step(conn, now, finding).await?);
                }
                for message in &mut messages {
                    if message.over && message.kind == "jobs_dead" {
                        message.text = format!("{}\n{deaths}", message.text);
                    }
                }
                Ok(messages)
            })
        })
        .await?;
        futures::future::join_all(messages.into_iter().map(|m| self.send(m, now))).await;
        Ok(())
    }

    async fn send(&self, message: Message, now: OffsetDateTime) {
        let Message { kind, text, over } = message;
        let sending = self.alerter.alert(Alert { text });
        let error = match tokio::time::timeout(Duration::from_secs(10), sending).await {
            Ok(Ok(())) => match self.told(kind, over, now).await {
                Ok(()) => return,
                Err(e) => format!("sent, but not stored: {:#}", anyhow::Error::from(e)),
            },
            Ok(Err(e)) => format!("{e:?}"),
            Err(_) => "no answer within 10 s".to_owned(),
        };
        tracing::warn!(alert = kind, error, "alert could not be sent");
    }

    async fn told(&self, kind: &str, over: bool, now: OffsetDateTime) -> Result<(), AppError> {
        let mut conn = self.db.acquire().await?;
        sqlx::query(
            "update platform.alert_state set told = not $2, suppressed = 0,
                    last_alarm_at = case when $2 then last_alarm_at else $3 end
             where kind = $1",
        )
        .bind(kind)
        .bind(over)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}

/// (day of the last value, number of values, level, trend)
type Checks = (i64, i64, f64, f64);

/// Every minute belongs to one program.
async fn take_minute(
    conn: &mut PgConnection,
    now: OffsetDateTime,
) -> Result<Option<Checks>, AppError> {
    sqlx::query_as(
        "insert into platform.alert_checks (last_minute) values ($1)
         on conflict (id) do update set last_minute = excluded.last_minute
         where alert_checks.last_minute < excluded.last_minute
         returning disk_day, disk_values, disk_level, disk_trend",
    )
    .bind(now.unix_timestamp().div_euclid(60))
    .fetch_optional(conn)
    .await
    .map_err(db_err)
}

/// What is wrong, and the sentence about dead jobs, which also ends their alarm.
async fn measure(
    conn: &mut PgConnection,
    now: OffsetDateTime,
) -> Result<(Vec<Finding>, String), AppError> {
    let minute = now.unix_timestamp().div_euclid(60);
    sqlx::query("delete from platform.request_counts where minute < $1 - 60")
        .bind(minute)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let (requests, errors): (i64, i64) = sqlx::query_as(
        "select coalesce(sum(requests), 0)::bigint, coalesce(sum(errors), 0)::bigint
         from platform.request_counts where minute between $1 - 4 and $1",
    )
    .bind(minute)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let (urgent, normal, dead, all): (Option<f64>, Option<f64>, i64, i64) = sqlx::query_as(
        "select extract(epoch from $1::timestamptz - min(since) filter (where lane = 0))::float8,
                extract(epoch from $1 - min(since) filter (where lane <> 0))::float8,
                (select count(*) from platform.jobs
                 where dead_at > $1 - interval '60 minutes'),
                (select count(*) from platform.jobs where dead_at is not null)
         from (select lane, greatest(run_at, locked_until) as since from platform.jobs
               where finished_at is null and dead_at is null) as waiting
         where since <= $1",
    )
    .bind(now)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let waits = |seconds: Option<f64>, limit: f64| {
        seconds
            .filter(|seconds| *seconds > limit)
            .map(|seconds| format!("Một việc đã chờ {seconds:.0} giây (giới hạn {limit:.0})."))
    };
    let deaths = format!("Hỏng trong 60 phút qua: {dead}. Tất cả: {all}.");
    let found = vec![
        (
            "errors",
            (errors >= 10 && errors * 50 > requests).then(|| {
                format!("{errors} lỗi trong {requests} yêu cầu, 5 phút qua (giới hạn 2%).")
            }),
        ),
        ("jobs_urgent", waits(urgent, 120.0)),
        ("jobs_normal", waits(normal, 1_800.0)),
        ("jobs_dead", (dead > 0).then(|| deaths.clone())),
    ];
    Ok((found, deaths))
}

async fn judge_disk(
    conn: &mut PgConnection,
    now: OffsetDateTime,
    disk: Option<Disk>,
    checks: Checks,
) -> Result<Option<String>, AppError> {
    let Some(disk) = disk else {
        return Ok(Some("Không đọc được dung lượng đĩa.".to_owned()));
    };
    let (day, mut values, level, trend) = checks;
    let mut state = Holt { level, trend };
    let today = now.unix_timestamp().div_euclid(86_400);
    if day < today {
        let used = disk.used as f64;
        state = match values {
            0 => Holt {
                level: used,
                trend: 0.0,
            },
            1 => Holt::new(state.level, used),
            _ => state.next(used),
        };
        values += 1;
        sqlx::query(
            "update platform.alert_checks set disk_day = $1, disk_values = $2,
                    disk_level = $3, disk_trend = $4",
        )
        .bind(today)
        .bind(values)
        .bind(state.level)
        .bind(state.trend)
        .execute(conn)
        .await
        .map_err(db_err)?;
    }
    if u128::from(disk.used) * 100 > u128::from(disk.capacity) * 80 {
        let percent = u128::from(disk.used) * 100 / u128::from(disk.capacity);
        return Ok(Some(format!("Đĩa đã đầy {percent}% (giới hạn 80%).")));
    }
    let left = state
        .days_left(disk.capacity as f64)
        .filter(|left| values >= 14 && *left < 30.0);
    Ok(left.map(|left| format!("Đĩa sẽ đầy trong {left:.0} ngày (giới hạn 30).")))
}

/// Remembers the finding and says what the owner should hear.
async fn step(
    conn: &mut PgConnection,
    now: OffsetDateTime,
    (kind, wrong): Finding,
) -> Result<Option<Message>, AppError> {
    let (told, last, suppressed): (bool, Option<OffsetDateTime>, i64) = sqlx::query_as(
        "insert into platform.alert_state (kind, suppressed) values ($1, $2)
         on conflict (kind) do update set suppressed = alert_state.suppressed + $2
         returning told, last_alarm_at, suppressed - $2",
    )
    .bind(kind)
    .bind(i64::from(wrong.is_some()))
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    let count = if told || suppressed > 0 {
        format!(" +{suppressed}")
    } else {
        String::new()
    };
    let head = if told { "VẪN CÒN" } else { "BÁO ĐỘNG" };
    let due = last.is_none_or(|last| now - last >= Span::minutes(30));
    Ok(match wrong {
        Some(why) if due => Some(Message {
            kind,
            text: format!("{head} [{kind}]{count}\n{why}"),
            over: false,
        }),
        None if told => Some(Message {
            kind,
            text: format!("ĐÃ HẾT [{kind}]"),
            over: true,
        }),
        _ => None,
    })
}
