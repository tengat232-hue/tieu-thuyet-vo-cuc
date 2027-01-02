//! `inbox` part: the comments on the stories of one author (CM-01).

use std::collections::HashMap;

use axum::extract::{Extension, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, Capability, ChapterId, RequestId, StoryId, UserId};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use uuid::Uuid;

use crate::api::dto::{
    CommentDto, PersonDto, StudioCommentDto, StudioCommentPageDto, StudioCommentStoryDto,
};
use crate::api::{CommentState, db_err};
use crate::comments::query::{Mark, Params, Reader, cut};
use crate::comments::{COLUMNS, Row, show};

const PRIVATE: &str = "private, no-store";

fn yes_or_no(text: &str) -> Option<bool> {
    match text {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn each_once(ids: impl Iterator<Item = Uuid>) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = ids.collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn page(
    state: &AppState,
    me: UserId,
    params: &Params,
) -> Result<StudioCommentPageDto, AppError> {
    let mut reader = Reader::new(params);
    let story = reader.value("storyId", |text| Uuid::parse_str(text).ok());
    let open = reader.value("unanswered", yes_or_no).unwrap_or(false);
    let limit = reader.limit();
    let cursor = reader.text("cursor");
    reader.done()?;
    let name = format!("inbox:{story:?}:{open}");
    let mark = Mark::from(cursor, &name)?;

    let mut conn = state.db.acquire().await?;
    // Answered: the author has said something later in the same thread.
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select {COLUMNS} from community.comments c \
         where story_author_id = $1 and user_id is distinct from $1 and state = 'visible' \
           and ($2::uuid is null or story_id = $2) and ($3::uuid is null or id < $3) \
           and not ($4 and exists (select 1 from community.comments a \
                where a.parent_id = coalesce(c.parent_id, c.id) and a.user_id = $1 \
                  and a.state = 'visible' and (a.created_at, a.id) > (c.created_at, c.id))) \
         order by id desc limit $5"
    ))
    .bind(me.as_uuid())
    .bind(story)
    .bind(mark.map(|mark| mark.id))
    .bind(open)
    .bind(i64::from(limit) + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let more = cut(&mut rows, limit);
    let next_cursor = rows.last().filter(|_| more).map(|last| {
        let mark = Mark {
            list: name,
            replies: 0,
            micros: 0,
            id: last.id,
        };
        mark.encode()
    });

    let stories = each_once(rows.iter().map(|row| row.story_id));
    let stories: Vec<StoryId> = stories.into_iter().map(StoryId::from_uuid).collect();
    let stories: HashMap<Uuid, StudioCommentStoryDto> =
        catalog::api::story_refs(&mut conn, &stories)
            .await?
            .into_iter()
            .map(|story| {
                let id = story.id.as_uuid();
                let (slug, title) = (story.slug, story.title);
                (id, StudioCommentStoryDto { id, slug, title })
            })
            .collect();
    let chapters = each_once(rows.iter().filter_map(|row| row.chapter_id));
    let chapters: Vec<ChapterId> = chapters.into_iter().map(ChapterId::from_uuid).collect();
    let numbers: HashMap<Uuid, Option<u32>> = catalog::api::chapter_refs(&mut conn, &chapters)
        .await?
        .into_iter()
        .map(|chapter| (chapter.id.as_uuid(), chapter.number))
        .collect();
    let names = show::names(&mut conn, rows.iter()).await?;
    let items = rows
        .into_iter()
        .filter_map(|row| {
            let story = stories.get(&row.story_id)?.clone();
            let number = row.chapter_id.and_then(|id| numbers.get(&id).copied());
            Some(StudioCommentDto {
                comment: show::dto(row, &names, number.flatten(), Vec::new()),
                story,
            })
        })
        .collect();
    Ok(StudioCommentPageDto { items, next_cursor })
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/comments",
    params(("storyId" = Option<Uuid>, Query, description = "storyId"), ("unanswered" = Option<bool>, Query, description = "unanswered"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments on the author's stories", body = StudioCommentPageDto))
)]
pub async fn studio_comments(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<{ Capability::StoryCreate as u8 }>,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    match page(&state, person.id, &params).await {
        Ok(body) => ([(header::CACHE_CONTROL, PRIVATE)], Json(body)).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(studio_comments),
    components(schemas(
        StudioCommentPageDto,
        StudioCommentDto,
        StudioCommentStoryDto,
        CommentDto,
        PersonDto,
        CommentState
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/studio/comments", get(studio_comments))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// Every route of this part stands in its document (CM-01 built them).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/studio/comments");
    }
}
