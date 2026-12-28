//! Alerts and nightly checks (OP-02): scheduled checks of the error rate,
//! waiting and dead jobs, the disk, and the host's reports of backup and
//! certificate. One message per kind in 30 minutes, with the number of
//! suppressed rounds, and one when it is over. The state lives in the
//! database, so a restart does not repeat messages, and a UTC minute
//! belongs to the program that takes it first.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::Response;
use kernel::{AppError, Clock};
use platform::ports::{Alert, Alerter};
use platform::{Config, Db};
use sqlx::Connection as _;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

/// How often the worker runs the checks.
pub const EVERY: Duration = Duration::from_secs(60);

/// One message per kind in this time, from the last alarm that arrived.
const QUIET: i64 = 30 * 60;

/// The disk in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    pub used: u64,
    pub capacity: u64,
}

/// Where the checks read the host: its report folder, and its disk.
pub struct Sources {
    pub state_dir: Option<PathBuf>,
    pub disk: Arc<dyn Fn() -> io::Result<Disk> + Send + Sync>,
}

impl Sources {
    /// The disk of `state_dir`, otherwise of `/`.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let path = config
            .state_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("/"));
        Self {
            state_dir: config.state_dir.clone(),
            disk: Arc::new(move || {
                let stat = rustix::fs::statvfs(&path)?;
                let block = stat.f_frsize;
                Ok(Disk {
                    used: stat
                        .f_blocks
                        .saturating_sub(stat.f_bfree)
                        .saturating_mul(block),
                    capacity: stat.f_blocks.saturating_mul(block),
                })
            }),
        }
    }
}

pub mod forecast {
    /// Holt's forecast (ALGORITHMS-MATH §13): level and trend of the daily
    /// disk values.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Holt {
        pub level: f64,
        pub trend: f64,
    }

    impl Holt {
        /// After the second value: level is that value, trend the difference.
        #[must_use]
        pub fn new(first: f64, second: f64) -> Self {
            Self {
                level: second,
                trend: second - first,
            }
        }

        /// The next daily value.
        #[must_use]
        pub fn next(self, y: f64) -> Self {
            let level = 0.3 * y + 0.7 * (self.level + self.trend);
            let trend = 0.1 * (level - self.level) + 0.9 * self.trend;
            Self { level, trend }
        }

        /// Days until 90% of `capacity`: `None` without growth, never below 0.
        #[must_use]
        pub fn days_left(&self, capacity: f64) -> Option<f64> {
            if self.trend > 0.0 {
                Some(((0.9 * capacity - self.level) / self.trend).max(0.0))
            } else {
                None
            }
        }
    }
}

/// Bytes as `f64` for the forecast, without a lossy cast.
fn as_f64(value: i64) -> f64 {
    let value = u64::try_from(value).unwrap_or(0);
    let high = u32::try_from(value >> 32).unwrap_or(u32::MAX);
    let low = u32::try_from(value & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(high) * 4_294_967_296.0 + f64::from(low)
}

fn db_error(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn at(unix: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(unix).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// Requests counted per UTC minute, stored in the database for the error
/// check. Counts that could not be stored are kept and stored later, once,
/// for the minute in which they happened.
pub struct RequestCounts {
    clock: Arc<dyn Clock>,
    pending: Mutex<BTreeMap<i64, (i64, i64)>>,
}

impl RequestCounts {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            pending: Mutex::new(BTreeMap::new()),
        }
    }

    /// The same router, counted. `/health` and `/ready` are counted neither
    /// as request nor as error; an error is an answer from 500 on.
    pub fn count(self: &Arc<Self>, router: Router) -> Router {
        router.layer(middleware::from_fn_with_state(
            Arc::clone(self),
            count_request,
        ))
    }

    /// Store the counted minutes, adding to what other programs stored.
    ///
    /// # Errors
    /// When the database cannot be reached; the counts are kept.
    pub async fn flush(&self, db: &Db) -> Result<(), AppError> {
        let snapshot = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if snapshot.is_empty() {
            return Ok(());
        }
        let mut conn = db.acquire().await?;
        let mut tx = conn.begin().await.map_err(db_error)?;
        for (minute, (requests, errors)) in &snapshot {
            sqlx::query(
                "insert into platform.request_counts (minute, requests, errors)
                 values ($1, $2, $3)
                 on conflict (minute) do update set
                     requests = platform.request_counts.requests + excluded.requests,
                     errors = platform.request_counts.errors + excluded.errors",
            )
            .bind(at(*minute))
            .bind(requests)
            .bind(errors)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        let old = at(self.clock.now().as_offset().unix_timestamp() - 86_400);
        sqlx::query("delete from platform.request_counts where minute < $1")
            .bind(old)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        tx.commit().await.map_err(db_error)?;
        // Only what was stored is taken away; what arrived meanwhile stays.
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (minute, (requests, errors)) in &snapshot {
            if let Some(counts) = pending.get_mut(minute) {
                counts.0 -= requests;
                counts.1 -= errors;
                if counts.0 == 0 && counts.1 == 0 {
                    pending.remove(minute);
                }
            }
        }
        Ok(())
    }

    /// Store every 10 s, and once at the end.
    pub async fn run(self: Arc<Self>, db: Db, shutdown: CancellationToken) {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(Duration::from_secs(10)) => {}
            }
            let _ = self.flush(&db).await;
        }
        let _ = self.flush(&db).await;
    }
}

async fn count_request(
    State(counts): State<Arc<RequestCounts>>,
    request: Request,
    next: Next,
) -> Response {
    let probe = matches!(request.uri().path(), "/health" | "/ready");
    let minute = counts
        .clock
        .now()
        .as_offset()
        .unix_timestamp()
        .div_euclid(60)
        * 60;
    let response = next.run(request).await;
    if !probe {
        let mut pending = counts
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = pending.entry(minute).or_default();
        entry.0 += 1;
        if response.status().as_u16() >= 500 {
            entry.1 += 1;
        }
    }
    response
}

/// One check of a round: its kind, whether the alarm is on, and the
/// sentence under the first line (measured value and limit, nothing else).
struct Check {
    kind: &'static str,
    firing: bool,
    detail: String,
}

#[derive(Default, Clone)]
struct AlertState {
    announced: bool,
    suppressed: i64,
    last_sent_at: Option<i64>,
}

struct Message {
    kind: &'static str,
    text: String,
    end: bool,
}

pub struct Alerts {
    db: Db,
    alerter: Arc<dyn Alerter>,
    clock: Arc<dyn Clock>,
    sources: Sources,
}

impl Alerts {
    #[must_use]
    pub fn new(db: Db, alerter: Arc<dyn Alerter>, clock: Arc<dyn Clock>, sources: Sources) -> Self {
        Self {
            db,
            alerter,
            clock,
            sources,
        }
    }

    /// A round at once, then one for each `every`. An outage of the checks
    /// is one line, and one when they work again.
    pub async fn run(self, every: Duration, shutdown: CancellationToken) {
        let mut down = false;
        loop {
            match self.round().await {
                Ok(()) => {
                    if down {
                        down = false;
                        tracing::info!("alert checks work again");
                    }
                }
                Err(e) => {
                    if !down {
                        down = true;
                        tracing::warn!(
                            error = %format!("{:#}", anyhow::Error::from(e)),
                            "alert checks failed"
                        );
                    }
                }
            }
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(every) => {}
            }
        }
    }

    /// All checks once. A UTC minute belongs to the program that takes it
    /// first in the database; for every other one this is `Ok` and does
    /// nothing. A message that could not be sent is no error: the next
    /// round tries again.
    ///
    /// # Errors
    /// When the database cannot be reached or a check cannot be read.
    pub async fn round(&self) -> Result<(), AppError> {
        let now = self.clock.now().as_offset();
        let unix = now.unix_timestamp();
        let minute = unix.div_euclid(60) * 60;
        let mut conn = self.db.acquire().await?;
        let taken: Option<i64> = sqlx::query_scalar(
            "insert into platform.alert_rounds (minute) values ($1)
             on conflict (minute) do nothing returning 1::bigint",
        )
        .bind(at(minute))
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_error)?;
        if taken.is_none() {
            return Ok(());
        }
        sqlx::query("delete from platform.alert_rounds where minute < $1")
            .bind(at(minute - 86_400))
            .execute(&mut *conn)
            .await
            .map_err(db_error)?;
        sqlx::query("delete from platform.request_counts where minute < $1")
            .bind(at(unix - 86_400))
            .execute(&mut *conn)
            .await
            .map_err(db_error)?;

        let checks = self.checks(&mut conn, now, unix, minute).await?;
        let states = load_states(&mut conn).await?;
        let (messages, updates) = decide(&checks, &states, unix);
        for (kind, firing, state) in &updates {
            save_state(&mut conn, kind, *firing, state).await?;
        }
        // No database connection is held while the messages are sent.
        drop(conn);

        let sent = send_all(&self.alerter, messages).await;
        if sent.is_empty() {
            return Ok(());
        }
        let mut conn = self.db.acquire().await?;
        for message in &sent {
            let mut state = states.get(message.kind).cloned().unwrap_or_default();
            state.suppressed = 0;
            if message.end {
                state.announced = false;
            } else {
                state.announced = true;
                state.last_sent_at = Some(unix);
            }
            let firing = checks
                .iter()
                .find(|check| check.kind == message.kind)
                .is_some_and(|check| check.firing);
            save_state(&mut conn, message.kind, firing, &state).await?;
        }
        Ok(())
    }

    async fn checks(
        &self,
        conn: &mut sqlx::PgConnection,
        now: OffsetDateTime,
        unix: i64,
        minute: i64,
    ) -> Result<Vec<Check>, AppError> {
        let mut checks = Vec::new();

        // Errors: at least 10 and more than 2% in this minute and the four
        // before it.
        let (requests, errors): (i64, i64) = sqlx::query_as(
            "select coalesce(sum(requests), 0)::bigint, coalesce(sum(errors), 0)::bigint
             from platform.request_counts where minute >= $1 and minute <= $2",
        )
        .bind(at(minute - 240))
        .bind(at(minute))
        .fetch_one(&mut *conn)
        .await
        .map_err(db_error)?;
        checks.push(Check {
            kind: "errors",
            firing: errors >= 10 && errors * 50 > requests,
            detail: format!(
                "Lỗi 5xx: {errors}/{requests} yêu cầu trong 5 phút (giới hạn: ít nhất 10 và hơn 2%)."
            ),
        });

        // Waiting jobs, by lane: since `run_at`, or since the end of the
        // lease if that is later.
        let waiting: Vec<(i16, f64)> = sqlx::query_as(
            "select lane, max(extract(epoch from
                 ($1::timestamptz - greatest(run_at, coalesce(locked_until, run_at)))))::float8
             from platform.jobs
             where finished_at is null and dead_at is null and run_at <= $1
               and (locked_until is null or locked_until <= $1)
             group by lane",
        )
        .bind(now)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_error)?;
        let waited = |lanes: &[i16]| {
            waiting
                .iter()
                .filter(|(lane, _)| lanes.contains(lane))
                .map(|(_, seconds)| *seconds)
                .fold(0.0, f64::max)
        };
        let urgent = waited(&[0]);
        checks.push(Check {
            kind: "jobs_urgent",
            firing: urgent > 120.0,
            detail: format!(
                "Việc khẩn cấp đã chờ {} giây (giới hạn 120 giây).",
                urgent.floor()
            ),
        });
        let normal = waited(&[1, 2]);
        checks.push(Check {
            kind: "jobs_normal",
            firing: normal > 1_800.0,
            detail: format!(
                "Việc thường đã chờ {} giây (giới hạn 1800 giây).",
                normal.floor()
            ),
        });

        // Dead jobs: one that went dead less than 60 minutes ago.
        let (recent, all): (i64, i64) = sqlx::query_as(
            "select count(*) filter (where dead_at > $1::timestamptz - interval '60 minutes'
                                       and dead_at <= $1),
                    count(*)
             from platform.jobs where dead_at is not null",
        )
        .bind(now)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_error)?;
        checks.push(Check {
            kind: "jobs_dead",
            firing: recent > 0,
            detail: format!("Hỏng trong 60 phút qua: {recent}. Tất cả: {all}."),
        });

        checks.push(self.disk_check(conn, now).await?);
        if let Some(dir) = &self.sources.state_dir {
            checks.extend(host_checks(dir, now));
        } else {
            // Without a folder there are no alerts about these files.
            for kind in ["backup", "collection", "wal", "certificate"] {
                checks.push(Check {
                    kind,
                    firing: false,
                    detail: String::new(),
                });
            }
        }
        let _ = unix;
        Ok(checks)
    }

    async fn disk_check(
        &self,
        conn: &mut sqlx::PgConnection,
        now: OffsetDateTime,
    ) -> Result<Check, AppError> {
        let disk = (self.sources.disk)();
        let Ok(disk) = disk else {
            return Ok(Check {
                kind: "disk",
                firing: true,
                detail: "Không đọc được đĩa (giới hạn 80%).".to_owned(),
            });
        };
        // The first value of each UTC day counts for the forecast.
        sqlx::query(
            "insert into platform.disk_days (day, used) values ($1, $2)
             on conflict (day) do nothing",
        )
        .bind(now.date())
        .bind(i64::try_from(disk.used).unwrap_or(i64::MAX))
        .execute(&mut *conn)
        .await
        .map_err(db_error)?;
        let days: Vec<i64> = sqlx::query_scalar("select used from platform.disk_days order by day")
            .fetch_all(&mut *conn)
            .await
            .map_err(db_error)?;
        let forecast_days = if days.len() >= 14 {
            let mut holt = forecast::Holt::new(as_f64(days[0]), as_f64(days[1]));
            for used in &days[2..] {
                holt = holt.next(as_f64(*used));
            }
            holt.days_left(as_f64(i64::try_from(disk.capacity).unwrap_or(i64::MAX)))
        } else {
            None
        };
        let over =
            disk.capacity > 0 && u128::from(disk.used) * 100 > u128::from(disk.capacity) * 80;
        let filling = forecast_days.is_some_and(|days| days < 30.0);
        let detail = if disk.capacity == 0 {
            "Đĩa không có dung lượng (giới hạn 80%).".to_owned()
        } else if over {
            let percent = u128::from(disk.used) * 100 / u128::from(disk.capacity);
            format!("Đĩa đã đầy {percent}% (giới hạn 80%).")
        } else if let Some(days) = forecast_days {
            format!(
                "Đĩa dự kiến đầy 90% sau {} ngày (giới hạn 30 ngày).",
                days.floor()
            )
        } else {
            "Đĩa còn chỗ (giới hạn 80%).".to_owned()
        };
        Ok(Check {
            kind: "disk",
            firing: disk.capacity == 0 || over || filling,
            detail,
        })
    }
}

/// The host's two report files. Their content is never repeated.
fn host_checks(dir: &std::path::Path, now: OffsetDateTime) -> Vec<Check> {
    let mut checks = Vec::new();
    if let Some((backup_at, collected_at, waiting)) = backup_report(dir, now) {
        let age = (now - backup_at).whole_seconds();
        checks.push(Check {
            kind: "backup",
            firing: age > 26 * 3_600,
            detail: format!(
                "Bản sao lưu gần nhất cách đây {} giờ (giới hạn 26 giờ).",
                age / 3_600
            ),
        });
        let collected_age = collected_at.map(|at| (now - at).whole_seconds());
        checks.push(Check {
            kind: "collection",
            firing: collected_age.is_some_and(|age| age > 1_800),
            detail: format!(
                "Bản sao lưu được lấy về cách đây {} phút (giới hạn 30 phút).",
                collected_age.unwrap_or(0) / 60
            ),
        });
        checks.push(Check {
            kind: "wal",
            firing: waiting >= (1 << 30),
            detail: format!(
                "Nhật ký chưa lấy về: {} byte (giới hạn {} byte).",
                waiting,
                1_u64 << 30
            ),
        });
    } else {
        // Missing or damaged raises `backup` only.
        checks.push(Check {
            kind: "backup",
            firing: true,
            detail: "Không đọc được báo cáo sao lưu (giới hạn 26 giờ).".to_owned(),
        });
        for kind in ["collection", "wal"] {
            checks.push(Check {
                kind,
                firing: false,
                detail: String::new(),
            });
        }
    }
    match certificate_report(dir) {
        Some(expires_at) => {
            let left = (expires_at - now).whole_seconds();
            checks.push(Check {
                kind: "certificate",
                firing: left < 14 * 86_400,
                detail: format!(
                    "Chứng chỉ còn {} ngày (giới hạn 14 ngày).",
                    left.div_euclid(86_400)
                ),
            });
        }
        None => checks.push(Check {
            kind: "certificate",
            firing: true,
            detail: "Không đọc được báo cáo chứng chỉ (giới hạn 14 ngày).".to_owned(),
        }),
    }
    checks
}

fn report(dir: &std::path::Path, file: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(dir.join(file)).ok()?;
    serde_json::from_str(&text).ok()
}

fn moment(value: &serde_json::Value) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(
        value.as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()
}

/// `None`: missing or damaged. A moment more than 5 minutes in the future
/// is damaged; a field that is not there is not the same as `null`.
fn backup_report(
    dir: &std::path::Path,
    now: OffsetDateTime,
) -> Option<(OffsetDateTime, Option<OffsetDateTime>, u64)> {
    let value = report(dir, "backup.json")?;
    let backup_at = moment(value.get("backup_at")?)?;
    let collected = value.get("collected_at")?;
    let collected_at = if collected.is_null() {
        None
    } else {
        Some(moment(collected)?)
    };
    let waiting = value.get("waiting_bytes")?.as_u64()?;
    let future = |at: OffsetDateTime| (at - now).whole_seconds() > 300;
    if future(backup_at) || collected_at.is_some_and(future) {
        return None;
    }
    Some((backup_at, collected_at, waiting))
}

fn certificate_report(dir: &std::path::Path) -> Option<OffsetDateTime> {
    moment(report(dir, "certificate.json")?.get("expires_at")?)
}

async fn load_states(
    conn: &mut sqlx::PgConnection,
) -> Result<HashMap<String, AlertState>, AppError> {
    let rows: Vec<(String, bool, i64, Option<OffsetDateTime>)> = sqlx::query_as(
        "select kind, announced, suppressed, last_sent_at from platform.alert_state",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)?;
    Ok(rows
        .into_iter()
        .map(|(kind, announced, suppressed, last_sent_at)| {
            (
                kind,
                AlertState {
                    announced,
                    suppressed,
                    last_sent_at: last_sent_at.map(OffsetDateTime::unix_timestamp),
                },
            )
        })
        .collect())
}

async fn save_state(
    conn: &mut sqlx::PgConnection,
    kind: &str,
    firing: bool,
    state: &AlertState,
) -> Result<(), AppError> {
    sqlx::query(
        "insert into platform.alert_state (kind, firing, announced, suppressed, last_sent_at)
         values ($1, $2, $3, $4, $5)
         on conflict (kind) do update set
             firing = excluded.firing,
             announced = excluded.announced,
             suppressed = excluded.suppressed,
             last_sent_at = excluded.last_sent_at",
    )
    .bind(kind)
    .bind(firing)
    .bind(state.announced)
    .bind(state.suppressed)
    .bind(state.last_sent_at.map(at))
    .execute(&mut *conn)
    .await
    .map_err(db_error)?;
    Ok(())
}

/// What this round sends, and the state to store before sending: a round
/// with the alarm is counted as suppressed before its message is sent, so
/// a killed program loses no count.
fn decide(
    checks: &[Check],
    states: &HashMap<String, AlertState>,
    unix: i64,
) -> (Vec<Message>, Vec<(&'static str, bool, AlertState)>) {
    let mut messages = Vec::new();
    let mut updates = Vec::new();
    for check in checks {
        let mut state = states.get(check.kind).cloned().unwrap_or_default();
        if check.firing {
            let due = state.last_sent_at.is_none_or(|last| unix - last >= QUIET);
            if due {
                let head = if state.announced {
                    format!("VẪN CÒN [{}] +{}", check.kind, state.suppressed)
                } else if state.suppressed > 0 {
                    format!("BÁO ĐỘNG [{}] +{}", check.kind, state.suppressed)
                } else {
                    format!("BÁO ĐỘNG [{}]", check.kind)
                };
                messages.push(Message {
                    kind: check.kind,
                    text: format!("{head}\n{}", check.detail),
                    end: false,
                });
            }
            state.suppressed += 1;
        } else if state.announced {
            let text = if check.kind == "jobs_dead" {
                format!("ĐÃ HẾT [{}]\n{}", check.kind, check.detail)
            } else {
                format!("ĐÃ HẾT [{}]", check.kind)
            };
            messages.push(Message {
                kind: check.kind,
                text,
                end: true,
            });
        }
        updates.push((check.kind, check.firing, state));
    }
    (messages, updates)
}

/// The messages of a round are sent at the same time, each for at most
/// 10 s. A message counts only when the alerter has said `Ok`.
async fn send_all(alerter: &Arc<dyn Alerter>, messages: Vec<Message>) -> Vec<Message> {
    let answers = futures::future::join_all(messages.into_iter().map(|message| {
        let alerter = Arc::clone(alerter);
        async move {
            let alert = Alert {
                text: message.text.clone(),
            };
            let answer = tokio::time::timeout(Duration::from_secs(10), alerter.alert(alert)).await;
            let error = match answer {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(format!("{e}")),
                Err(_elapsed) => Some("no answer within 10 s".to_owned()),
            };
            if let Some(error) = &error {
                tracing::warn!(alert = message.kind, error = %error, "alert could not be sent");
            }
            (message, error.is_none())
        }
    }))
    .await;
    answers
        .into_iter()
        .filter_map(|(message, sent)| sent.then_some(message))
        .collect()
}
