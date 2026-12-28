//! `bootstrap` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use platform::{AppState, ModuleDef};

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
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
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::routing::get;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// This part declares no route yet: it must keep the routes already
    /// registered and declare none in `OpenAPI`. A later module replaces
    /// only its own lines here.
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
        let app = routes(Router::new().route("/probe", get(|| async { StatusCode::OK })))
            .with_state(state);
        let request = Request::builder()
            .uri("/probe")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        let document = serde_json::to_value(openapi()).unwrap();
        assert!(
            document["paths"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
    }
}
