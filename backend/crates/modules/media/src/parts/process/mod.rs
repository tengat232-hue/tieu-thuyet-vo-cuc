//! `process` part (MD-01): the state route and the `media.process` job.
//!
//! A cover is judged from its header before anything is decoded: more
//! than 24 megapixels is `too_large`, less than 600 × 900 after the
//! EXIF turn is `too_small`. What is decoded is turned, cropped to
//! 2:3, made into the sizes the pages need as plain lossy WebP, and
//! nothing of the original's metadata survives the re-encode.

use std::future::Future;
use std::io::Cursor;
use std::pin::Pin;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage};
#[cfg(test)]
use kernel::RequestId;
use kernel::{AppError, MediaId, UserId};
use platform::access::Session;
use platform::http::{error_response, request_id};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::ObjectKey;
use platform::{AppState, ModuleDef};
use serde_json::Value;
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::api::dto::{MediaDto, MediaVariantsDto};
use crate::api::events::MediaProcessedV1;
use crate::api::{SIZES, acquire_failed, app_error, db_err, hex, lock_hash};

/// The time one picture may take; the job itself may take longer, so
/// the picture gets its reason instead of a dead job.
const PICTURE_LIMIT: Duration = Duration::from_secs(20);
const MOST_PIXELS: u64 = 24_000_000;

/// The largest 2:3 part of a picture: `x, y, width, height`. Too wide
/// is centred; of what is too high, 30% is cut at the top. Rounded
/// down everywhere.
#[must_use]
pub fn crop(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let cropped_width = width.min(height * 2 / 3);
    let cropped_height = height.min(width * 3 / 2);
    (
        (width - cropped_width) / 2,
        (height - cropped_height) * 3 / 10,
        cropped_width,
        cropped_height,
    )
}

pub(crate) struct Made {
    files: Vec<(&'static str, Bytes)>,
    dominant: [u8; 3],
    width: u32,
    height: u32,
}

enum Outcome {
    Ready(Made),
    Failed(&'static str),
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if matches!(
        bytes,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..
        ]
    ) {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

/// A JPEG is whole only with its end mark behind the last scan: the
/// decoder would fill a cut one with grey, and the end mark of a small
/// picture in the EXIF data proves nothing.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    let scan = bytes.windows(2).rposition(|mark| mark == [0xFF, 0xDA]);
    scan.is_some_and(|scan| bytes[scan..].windows(2).any(|mark| mark == [0xFF, 0xD9]))
}

/// Transparent parts lie on white, half transparent ones are mixed
/// with it. The buffer is compacted where it lies.
fn flatten(image: image::RgbaImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let mut raw = image.into_raw();
    for at in 0..(width as usize * height as usize) {
        let alpha = u16::from(raw[at * 4 + 3]);
        for channel in 0..3 {
            let colour = u16::from(raw[at * 4 + channel]);
            raw[at * 3 + channel] = u8::try_from(colour * alpha / 255 + (255 - alpha))
                .expect("a mixed colour fits in a byte");
        }
    }
    raw.truncate(width as usize * height as usize * 3);
    RgbImage::from_raw(width, height, raw).expect("the compacted buffer is the picture")
}

/// The fullest cell of 16 × 16 × 16 colours that is neither nearly
/// white nor nearly black, and the mean of its pixels, rounded half a
/// step up. Counted on the crop, before it is made smaller.
fn dominant(image: &RgbImage) -> [u8; 3] {
    let mut counts = [0_u32; 4096];
    let mut sums = vec![[0_u64; 3]; 4096];
    for pixel in image.pixels() {
        let [red, green, blue] = pixel.0;
        let cell =
            usize::from(red / 16) * 256 + usize::from(green / 16) * 16 + usize::from(blue / 16);
        counts[cell] += 1;
        for (sum, colour) in sums[cell].iter_mut().zip(pixel.0) {
            *sum += u64::from(colour);
        }
    }
    // The fullest cell that is neither nearly white nor nearly black;
    // if every pixel is one of those, the fullest of the two.
    let cell = (0..4096)
        .max_by_key(|cell| {
            let eligible = *cell != 0 && *cell != 4095 && counts[*cell] > 0;
            (eligible, counts[*cell])
        })
        .expect("there are cells");
    let count = u64::from(counts[cell]);
    let mean = |channel: usize| {
        u8::try_from((sums[cell][channel] + count / 2) / count).expect("a mean fits in a byte")
    };
    [mean(0), mean(1), mean(2)]
}

fn encode(image: &RgbImage) -> Bytes {
    let (width, height) = image.dimensions();
    let made = webp::Encoder::from_rgb(image, width, height).encode(75.0);
    Bytes::copy_from_slice(&made)
}

fn resized(image: &RgbImage, width: u32, height: u32) -> RgbImage {
    image::imageops::resize(image, width, height, FilterType::Lanczos3)
}

/// One original into its sizes, or the reason it cannot be a cover.
/// Pure work on bytes: it may run on a blocking thread and be given
/// up on, and nothing is stored from here.
pub(crate) fn make_variants(bytes: Bytes) -> Result<Made, &'static str> {
    let Some(format) = format_of(&bytes) else {
        return Err("unreadable");
    };
    if format == ImageFormat::Jpeg && !jpeg_is_whole(&bytes) {
        return Err("unreadable");
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    reader.limits(image::Limits::no_limits());
    let mut decoder = reader.into_decoder().map_err(|_| "unreadable")?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err("too_large");
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let turned = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let (shown_width, shown_height) = if turned {
        (height, width)
    } else {
        (width, height)
    };
    if shown_width < 600 || shown_height < 900 {
        return Err("too_small");
    }
    let picture = DynamicImage::from_decoder(decoder).map_err(|_| "unreadable")?;
    drop(bytes);
    let flat = match picture {
        DynamicImage::ImageRgb8(image) => image,
        DynamicImage::ImageRgba8(image) => flatten(image),
        other => flatten(other.to_rgba8()),
    };
    let mut upright = DynamicImage::ImageRgb8(flat);
    upright.apply_orientation(orientation);
    let upright = upright.into_rgb8();
    let (x, y, width, height) = crop(upright.width(), upright.height());
    let cropped = if (x, y, width, height) == (0, 0, upright.width(), upright.height()) {
        upright
    } else {
        image::imageops::crop_imm(&upright, x, y, width, height).to_image()
    };
    let dominant = dominant(&cropped);
    let large = if width < 640 {
        encode(&cropped)
    } else {
        encode(&resized(&cropped, 640, 960))
    };
    let mut og = RgbImage::from_pixel(1200, 630, Rgb(dominant));
    image::imageops::overlay(&mut og, &resized(&cropped, 420, 630), 390, 0);
    let files = vec![
        ("s", encode(&resized(&cropped, 160, 240))),
        ("m", encode(&resized(&cropped, 320, 480))),
        ("l", large),
        ("og", encode(&og)),
    ];
    Ok(Made {
        files,
        dominant,
        width,
        height,
    })
}

struct Row {
    id: Uuid,
    owner: UserId,
    state: String,
    sha256: Vec<u8>,
    failure: Option<String>,
}

async fn row_of(conn: &mut PgConnection, id: Uuid) -> Result<Option<Row>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Found {
        owner_id: Uuid,
        state: String,
        sha256: Vec<u8>,
        failure: Option<String>,
    }
    let found: Option<Found> =
        sqlx::query_as("select owner_id, state, sha256, failure from media.media where id = $1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    Ok(found.map(|found| Row {
        id,
        owner: UserId::from_uuid(found.owner_id),
        state: found.state,
        sha256: found.sha256,
        failure: found.failure,
    }))
}

async fn rows_of_hash(conn: &mut PgConnection, sha256: &[u8]) -> Result<Vec<Row>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Found {
        id: Uuid,
        owner_id: Uuid,
        state: String,
    }
    let found: Vec<Found> =
        sqlx::query_as("select id, owner_id, state from media.media where sha256 = $1 order by id")
            .bind(sha256)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    Ok(found
        .into_iter()
        .map(|found| Row {
            id: found.id,
            owner: UserId::from_uuid(found.owner_id),
            state: found.state,
            sha256: sha256.to_vec(),
            failure: None,
        })
        .collect())
}

async fn is_blocked(conn: &mut PgConnection, sha256: &[u8]) -> Result<bool, AppError> {
    sqlx::query_scalar("select exists (select 1 from media.blocked_hashes where sha256 = $1)")
        .bind(sha256)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

fn retry(error: AppError) -> JobError {
    JobError::from(error)
}

fn store_retry(error: platform::ports::PortError) -> JobError {
    JobError::Retry(anyhow::Error::from(error))
}

async fn original(job: &JobContext, sha256: &[u8]) -> Result<Bytes, JobError> {
    let key = ObjectKey::parse(&format!("orig/{}", hex(sha256)))
        .map_err(|e| JobError::Permanent(anyhow::Error::from(e)))?;
    match job.ports.store.get(&key).await {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(JobError::Retry(anyhow::anyhow!(
            "the original of a picture is not in the store"
        ))),
        Err(error) => Err(store_retry(error)),
    }
}

async fn compute(bytes: Bytes, limit: Duration) -> Outcome {
    let work = tokio::task::spawn_blocking(move || make_variants(bytes));
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(Ok(made))) => Outcome::Ready(made),
        Ok(Ok(Err(reason))) => Outcome::Failed(reason),
        // A decoder that crashes is a picture that cannot be read.
        Ok(Err(_crashed)) => Outcome::Failed("unreadable"),
        Err(_too_slow) => Outcome::Failed("timeout"),
    }
}

/// Store the sizes and settle the rows that still wait, under the lock
/// of the hash: blocked content is left alone, a row that is already
/// settled is left alone, and the event comes once for each row that
/// settles here. `only` is the one row of `media.process`; without it,
/// every waiting row of the hash settles (the file job of `unblock`),
/// and the sizes of a ready row are made again.
async fn settle(
    job: &JobContext,
    sha256: &[u8],
    only: Option<Uuid>,
    outcome: Outcome,
) -> Result<(), JobError> {
    let mut conn = job.db.acquire().await.map_err(retry)?;
    let mut tx = conn.begin().await.map_err(|e| retry(db_err(e)))?;
    lock_hash(&mut tx, sha256).await.map_err(retry)?;
    if is_blocked(&mut tx, sha256).await.map_err(retry)? {
        return Ok(());
    }
    let rows = rows_of_hash(&mut tx, sha256).await.map_err(retry)?;
    let waiting: Vec<&Row> = rows
        .iter()
        .filter(|row| matches!(row.state.as_str(), "uploaded" | "processing"))
        .filter(|row| only.is_none_or(|id| id == row.id))
        .collect();
    let now = job.clock.now().as_offset();
    let state = match &outcome {
        Outcome::Ready(made) => {
            for (name, bytes) in &made.files {
                let key = ObjectKey::parse(&format!("v/{}/{name}.webp", hex(sha256)))
                    .map_err(|e| JobError::Permanent(anyhow::Error::from(e)))?;
                job.ports
                    .store
                    .put(&key, bytes.clone())
                    .await
                    .map_err(store_retry)?;
            }
            let variants: serde_json::Map<String, Value> = SIZES
                .iter()
                .map(|name| {
                    (
                        (*name).to_owned(),
                        Value::String(format!("/media/v/{}/{name}.webp", hex(sha256))),
                    )
                })
                .collect();
            let ids: Vec<Uuid> = waiting.iter().map(|row| row.id).collect();
            sqlx::query(
                "update media.media
                 set state = 'ready', failure = null, variants = $2, dominant_rgb = $3,
                     width = $4, height = $5, updated_at = $6
                 where id = any($1)",
            )
            .bind(&ids)
            .bind(Value::Object(variants))
            .bind(made.dominant.as_slice())
            .bind(i32::try_from(made.width).unwrap_or(i32::MAX))
            .bind(i32::try_from(made.height).unwrap_or(i32::MAX))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|e| retry(db_err(e)))?;
            "ready"
        }
        Outcome::Failed(reason) => {
            let ids: Vec<Uuid> = waiting.iter().map(|row| row.id).collect();
            sqlx::query(
                "update media.media
                 set state = 'failed', failure = $2, updated_at = $3
                 where id = any($1)",
            )
            .bind(&ids)
            .bind(reason)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|e| retry(db_err(e)))?;
            "failed"
        }
    };
    for row in waiting {
        let event = MediaProcessedV1 {
            media_id: MediaId::from_uuid(row.id),
            owner_id: row.owner,
            state: state.to_owned(),
        };
        platform::emit(&mut tx, &job.registry, &*job.clock, &event)
            .await
            .map_err(JobError::Retry)?;
    }
    tx.commit().await.map_err(|e| retry(db_err(e)))
}

/// `media.process` with another limit than 20 s, for the tests. A bad
/// picture is a finished job; a store or database that fails is tried
/// again and the picture is not `failed`.
pub async fn process_within(
    job: JobContext,
    payload: Value,
    limit: Duration,
) -> Result<(), JobError> {
    let Some(id) = payload
        .get("mediaId")
        .and_then(Value::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())
    else {
        return Err(JobError::Permanent(anyhow::anyhow!(
            "media.process without a mediaId"
        )));
    };
    let row = {
        let mut conn = job.db.acquire().await.map_err(retry)?;
        let Some(row) = row_of(&mut conn, id).await.map_err(retry)? else {
            return Ok(());
        };
        if !matches!(row.state.as_str(), "uploaded" | "processing") {
            return Ok(());
        }
        if is_blocked(&mut conn, &row.sha256).await.map_err(retry)? {
            return Ok(());
        }
        row
    };
    let bytes = original(&job, &row.sha256).await?;
    let outcome = compute(bytes, limit).await;
    settle(&job, &row.sha256, Some(id), outcome).await
}

fn process_job(
    job: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(process_within(job, payload, PICTURE_LIMIT))
}

/// The work on the files that `block` and `unblock` queue: make the
/// files match whether the hash is blocked now. Blocked: the sizes go,
/// the original stays. Let go again: the sizes are made again, byte by
/// byte, and a picture that still waited goes on.
pub(crate) async fn reconcile_files(job: JobContext, payload: Value) -> Result<(), JobError> {
    let Some(sha256) = payload
        .get("sha256")
        .and_then(|value| serde_json::from_value::<Vec<u8>>(value.clone()).ok())
        .filter(|sha256| sha256.len() == 32)
    else {
        return Err(JobError::Permanent(anyhow::anyhow!(
            "the file job without a hash"
        )));
    };
    let (blocked, rows) = {
        let mut conn = job.db.acquire().await.map_err(retry)?;
        let blocked = is_blocked(&mut conn, &sha256).await.map_err(retry)?;
        let rows = rows_of_hash(&mut conn, &sha256).await.map_err(retry)?;
        (blocked, rows)
    };
    if blocked {
        let mut conn = job.db.acquire().await.map_err(retry)?;
        let mut tx = conn.begin().await.map_err(|e| retry(db_err(e)))?;
        lock_hash(&mut tx, &sha256).await.map_err(retry)?;
        if !is_blocked(&mut tx, &sha256).await.map_err(retry)? {
            // Let go again meanwhile; that change queued its own job.
            return Ok(());
        }
        for name in SIZES {
            let key = ObjectKey::parse(&format!("v/{}/{name}.webp", hex(&sha256)))
                .map_err(|e| JobError::Permanent(anyhow::Error::from(e)))?;
            job.ports.store.delete(&key).await.map_err(store_retry)?;
        }
        return tx.commit().await.map_err(|e| retry(db_err(e)));
    }
    let wanted = rows
        .iter()
        .any(|row| matches!(row.state.as_str(), "ready" | "uploaded" | "processing"));
    if !wanted {
        return Ok(());
    }
    let bytes = original(&job, &sha256).await?;
    let outcome = compute(bytes, PICTURE_LIMIT).await;
    settle(&job, &sha256, None, outcome).await
}

#[utoipa::path(
    get,
    path = "/api/v1/media/{id}",
    params(("id" = String, Path, description = "Media id")),
    responses((status = 200, description = "State of the picture", body = MediaDto))
)]
pub async fn get_media(
    State(state): State<AppState>,
    Session(person): Session,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let request_id = request_id(request.extensions());
    let fail = |error: AppError| error_response(&error, &request_id);
    let Ok(id) = Uuid::parse_str(&id) else {
        return fail(app_error("media.not_found", 404));
    };
    let mut conn = match state.db.acquire().await {
        Ok(conn) => conn,
        Err(error) => return fail(acquire_failed(&error)),
    };
    let row = match row_of(&mut conn, id).await {
        Ok(row) => row,
        Err(error) => return fail(error),
    };
    let Some(row) = row.filter(|row| row.owner == person.id) else {
        return fail(app_error("media.not_found", 404));
    };
    let failure = if row.state == "failed" {
        row.failure.clone()
    } else {
        None
    };
    let variants = if row.state == "ready" {
        match crate::api::variants(&mut conn, &[MediaId::from_uuid(id)]).await {
            Ok(found) => found.into_iter().next().map(|found| MediaVariantsDto {
                s: found.s,
                m: found.m,
                l: found.l,
                og: found.og,
                dominant_color: found.dominant_color,
            }),
            Err(error) => return fail(error),
        }
    } else {
        None
    };
    Json(MediaDto {
        id,
        state: row.state,
        failure,
        variants,
    })
    .into_response()
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_media), components(schemas(MediaDto, MediaVariantsDto)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/media/{id}", get(get_media))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: crate::api::PROCESS_JOB,
    handler: process_job,
    timeout: Duration::from_secs(30),
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        assert_ne!(
            status(&app, "GET", "/media/{id}").await,
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/media/{{id}}"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/media/{id}".to_owned())
            .or_default()
            .insert("get".to_owned());
        assert_eq!(declared, expected);
    }
}
