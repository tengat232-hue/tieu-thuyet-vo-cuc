//! Media facades (CN-01): attach, detach, variants, blocked content.
//!
//! The routes of this crate are declared by its parts and answer
//! `server.not_built` until MD-01 builds them.

use std::collections::HashMap;

use kernel::{AppError, MediaId, UserId};
use platform::ModuleDef;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

pub mod dto;
#[cfg(feature = "testing")]
pub mod testing;

pub use crate::parts::serve::files;

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn unprocessable(code: &'static str) -> AppError {
    refusal(422, code)
}

pub(crate) fn refusal(status: u16, code: &'static str) -> AppError {
    AppError {
        code,
        status,
        fields: None,
        details: None,
        source: None,
        details: None,
    }
}

/// What a picture is for. Stored as `cover`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaPurpose {
    Cover,
}

impl MediaPurpose {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Cover => "cover",
        }
    }
}

/// What uses a picture. Stored as `story`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerKind {
    Story,
}

impl OwnerKind {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Story => "story",
        }
    }
}

/// One user of a picture.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OwnerRef {
    pub kind: OwnerKind,
    pub id: Uuid,
}

/// A picture attached to its user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRef {
    pub media_id: MediaId,
    pub owner: OwnerRef,
    pub purpose: MediaPurpose,
}

/// The sizes of one picture and its dominant colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaVariants {
    pub id: MediaId,
    pub s: Option<String>,
    pub m: Option<String>,
    pub l: Option<String>,
    pub og: Option<String>,
    pub dominant_color: Option<String>,
}

struct Picture {
    owner_id: Uuid,
    purpose: String,
    state: String,
    sha256: Vec<u8>,
}

async fn picture(conn: &mut PgConnection, media: MediaId) -> Result<Option<Picture>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        owner_id: Uuid,
        purpose: String,
        state: String,
        sha256: Vec<u8>,
    }
    let row: Option<Row> =
        sqlx::query_as("select owner_id, purpose, state, sha256 from media.media where id = $1")
            .bind(media.as_uuid())
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    Ok(row.map(|r| Picture {
        owner_id: r.owner_id,
        purpose: r.purpose,
        state: r.state,
        sha256: r.sha256,
    }))
}

/// One at a time for each content: whoever stores, uses, blocks or deletes it.
pub(crate) async fn lock(conn: &mut PgConnection, sha256: &[u8]) -> Result<(), sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('media ' || encode($1, 'hex'), 0))")
        .bind(sha256)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn is_blocked(conn: &mut PgConnection, sha256: &[u8]) -> Result<bool, AppError> {
    sqlx::query_scalar("select exists (select 1 from media.blocked_hashes where sha256 = $1)")
        .bind(sha256)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

/// Use this picture there. Somebody else's picture looks exactly like one
/// that does not exist; then blocked content; then the state. Twice is once.
pub async fn attach(
    conn: &mut PgConnection,
    media: MediaId,
    owner: UserId,
    purpose: MediaPurpose,
    to: OwnerRef,
) -> Result<MediaRef, AppError> {
    let Some(picture) = picture(conn, media).await? else {
        return Err(AppError::not_found("media.not_found"));
    };
    if picture.owner_id != owner.as_uuid() {
        return Err(AppError::not_found("media.not_found"));
    }
    lock(conn, &picture.sha256).await.map_err(db_err)?;
    if is_blocked(conn, &picture.sha256).await? {
        return Err(unprocessable("media.blocked"));
    }
    if picture.purpose != purpose.as_str()
        || !matches!(picture.state.as_str(), "ready" | "processing")
    {
        return Err(unprocessable("media.not_ready"));
    }
    // Renews the age. The clean-up may have taken the picture while this waited.
    let renewed = sqlx::query("update media.media set updated_at = now() where id = $1")
        .bind(media.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if renewed.rows_affected() == 0 {
        return Err(AppError::not_found("media.not_found"));
    }
    sqlx::query(
        "insert into media.media_refs (media_id, owner_kind, owner_id) values ($1, $2, $3)
         on conflict do nothing",
    )
    .bind(media.as_uuid())
    .bind(to.kind.as_str())
    .bind(to.id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(MediaRef {
        media_id: media,
        owner: to,
        purpose,
    })
}

/// Stop using this picture there. Twice is once.
pub async fn detach(conn: &mut PgConnection, media: MediaId, to: OwnerRef) -> Result<(), AppError> {
    sqlx::query(
        "delete from media.media_refs where media_id = $1 and owner_kind = $2 and owner_id = $3",
    )
    .bind(media.as_uuid())
    .bind(to.kind.as_str())
    .bind(to.id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn variant_url(variants: &Value, sha256: &[u8], name: &str, ready: bool) -> Option<String> {
    match variants.get(name) {
        Some(Value::String(url)) => Some(url.clone()),
        Some(Value::Object(map)) => map
            .get("key")
            .and_then(Value::as_str)
            .map(|key| format!("/media/v/{}/{key}", hex(sha256))),
        _ if ready => Some(format!("/media/v/{}/{name}.webp", hex(sha256))),
        _ => None,
    }
}

/// Sizes and dominant colour for these ids, in the order asked, one query.
pub async fn variants(
    conn: &mut PgConnection,
    ids: &[MediaId],
) -> Result<Vec<MediaVariants>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        state: String,
        sha256: Vec<u8>,
        variants: Value,
        dominant_rgb: Option<Vec<u8>>,
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(MediaId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "select id, state, sha256, variants, dominant_rgb from media.media where id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut by_id: HashMap<Uuid, MediaVariants> = rows
        .into_iter()
        .map(|r| {
            let ready = r.state == "ready";
            let variants = MediaVariants {
                id: MediaId::from_uuid(r.id),
                s: variant_url(&r.variants, &r.sha256, "s", ready),
                m: variant_url(&r.variants, &r.sha256, "m", ready),
                l: variant_url(&r.variants, &r.sha256, "l", ready),
                og: variant_url(&r.variants, &r.sha256, "og", ready),
                dominant_color: r
                    .dominant_rgb
                    .as_ref()
                    .filter(|rgb| rgb.len() == 3)
                    .map(|rgb| format!("#{}", hex(rgb))),
            };
            (r.id, variants)
        })
        .collect();
    Ok(ids
        .iter()
        .filter_map(|id| by_id.remove(&id.as_uuid()))
        .collect())
}

/// Block this content everywhere (#304). Answers with everybody who uses the
/// same picture, also from another account. Twice changes nothing.
pub async fn block(conn: &mut PgConnection, media: MediaId) -> Result<Vec<OwnerRef>, AppError> {
    let Some(picture) = picture(conn, media).await? else {
        return Err(AppError::not_found("media.not_found"));
    };
    lock(conn, &picture.sha256).await.map_err(db_err)?;
    let new =
        sqlx::query("insert into media.blocked_hashes (sha256) values ($1) on conflict do nothing")
            .bind(&picture.sha256)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    if new.rows_affected() > 0 {
        crate::parts::process::queue_hide(conn, media).await?;
    }
    let rows: Vec<(String, Uuid)> = sqlx::query_as(
        "select distinct r.owner_kind, r.owner_id
         from media.media_refs r join media.media m on m.id = r.media_id
         where m.sha256 = $1 order by r.owner_kind, r.owner_id",
    )
    .bind(&picture.sha256)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .filter_map(|(kind, id)| {
            (kind == OwnerKind::Story.as_str()).then_some(OwnerRef {
                kind: OwnerKind::Story,
                id,
            })
        })
        .collect())
}

/// Let this content be used again. Twice changes nothing.
pub async fn unblock(conn: &mut PgConnection, media: MediaId) -> Result<(), AppError> {
    let Some(picture) = picture(conn, media).await? else {
        return Err(AppError::not_found("media.not_found"));
    };
    lock(conn, &picture.sha256).await.map_err(db_err)?;
    let gone = sqlx::query("delete from media.blocked_hashes where sha256 = $1")
        .bind(&picture.sha256)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if gone.rows_affected() > 0 {
        let same: Vec<Uuid> = sqlx::query_scalar("select id from media.media where sha256 = $1")
            .bind(&picture.sha256)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
        for id in same {
            crate::parts::process::queue(conn, id, true).await?;
        }
    }
    Ok(())
}

/// What an import file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    Text,
    Book,
}

/// One imported chapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedChapter {
    pub title: String,
    pub text: String,
}

/// The text of an imported file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedText {
    pub title: Option<String>,
    pub chapters: Vec<ImportedChapter>,
}

/// Declared here, built by MD-02.
pub fn parse_import(kind: ImportKind, _bytes: &[u8]) -> Result<ImportedText, AppError> {
    Err(platform::not_built(match kind {
        ImportKind::Text => "media.import_text",
        ImportKind::Book => "media.import_book",
    }))
}

/// Event types of this crate.
pub mod events {
    use kernel::{Event, MediaId, UserId};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct MediaProcessedV1 {
        pub media_id: MediaId,
        pub owner_id: UserId,
        pub state: String,
    }

    impl Event for MediaProcessedV1 {
        const KIND: &'static str = "media.processed.v1";
    }
}

/// One definition per part.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::upload::def(),
    crate::parts::process::def(),
    crate::parts::serve::def(),
    crate::parts::import_text::def(),
    crate::parts::import_book::def(),
];

/// What belongs to no part: the error codes of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[
            "media.not_found",
            "media.blocked",
            "media.not_ready",
            "media.too_large",
            "media.bad_type",
            "media.upload_invalid",
            "media.purpose_invalid",
        ],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{ImportKind, MediaPurpose, OwnerKind, hex, parse_import, variant_url};
    use serde_json::json;

    #[test]
    fn variant_urls() {
        let sha = [0xab_u8; 32];
        assert_eq!(hex(&sha[..2]), "abab");
        assert_eq!(
            variant_url(&json!({"s": "/x/s.webp"}), &sha, "s", true).as_deref(),
            Some("/x/s.webp")
        );
        assert!(
            variant_url(&json!({}), &sha, "m", true)
                .unwrap()
                .ends_with("/m.webp")
        );
        assert_eq!(variant_url(&json!({}), &sha, "m", false), None);
        assert_eq!(
            variant_url(&json!({"s": {"key": "stored-abc.webp"}}), &sha, "s", true).as_deref(),
            Some(format!("/media/v/{}/stored-abc.webp", hex(&sha)).as_str())
        );
        assert_eq!(OwnerKind::Story.as_str(), "story");
        assert_eq!(MediaPurpose::Cover.as_str(), "cover");
    }
    /// Declared here, built by MD-02. A later module replaces only its own
    /// lines here.
    #[test]
    fn declared_facades_answer_not_built() {
        let error = parse_import(ImportKind::Text, b"hello").unwrap_err();
        assert_eq!((error.status, error.code), (501, "server.not_built"));
        let error = parse_import(ImportKind::Book, b"hello").unwrap_err();
        assert_eq!((error.status, error.code), (501, "server.not_built"));
    }
}
