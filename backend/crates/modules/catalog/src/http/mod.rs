//! HTTP handlers and `OpenAPI` document for `catalog` (M0-08 verify stub, DO NOT MERGE).

pub mod stories;

use axum::Router;
use axum::routing::get;
use platform::AppState;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/stories/{slug}", get(stories::get_story))
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    let raw = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "", "version": "" },
        "paths": {
            "/api/v1/stories/{slug}": {
                "get": {
                    "parameters": [
                        {
                            "name": "slug",
                            "in": "path",
                            "required": true,
                            "schema": { "type": "string" }
                        }
                    ],
                    "responses": {
                        "200": { "description": "Visible story" },
                        "404": { "description": "Story not found" },
                        "422": { "description": "Invalid slug" }
                    }
                }
            }
        }
    });
    serde_json::from_value(raw).expect("valid catalog openapi stub")
}
