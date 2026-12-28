//! Acceptance tests for CN-02 (declared routes of catalog and library).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::{Actor, Capability, Clock, RoleKey, SystemClock, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use tower::ServiceExt;

const ORIGIN: &str = "https://thuvienvocuc.example";
const ID: &str = "0197a000-0000-7000-8000-000000000001";

/// Shapes with a name. How a shape is written:
/// - `{a b# c% d! e:[X]}`: an object with exactly these fields. A field is a text, unless it
///   ends with `#` (whole number), `%` (number) or `!` (yes or no), or has a shape after `:`.
/// - `[X]`: a list of X; `[]` a list of texts, `[#]` of whole numbers.
/// - `?`: may be null; in a request: may be left out.
/// - `+`: M0 does not answer it yet, so it is not `required` before CT-01 builds it.
/// - `~`: it is free whether it is `required`.
#[rustfmt::skip]
const SHAPES: &[(&str, &str)] = &[
    ("Cover", "{s m l color}"),
    ("Author", "{userId penName handle?+}"),
    ("Name", "{slug name}"),
    ("Card", "{id slug title author:Author progress publishedChapterCount# lastChapterAt
               cover?+:Cover totalReads#+ ratingAvg?%+ ratingCount#+}"),
    ("Cards", "{items:[Card] nextCursor?}"),
    ("ListedCards", "{items:[Card] nextCursor?+}"),
    ("Story", "{id slug title synopsis author:Author progress publishedChapterCount# wordCount#
                lastChapterAt chapters:[{number# title publishedAt}]
                cover?+:Cover genres+:[Name] tags+:[Name] firstPublishedAt+ totalReads#+
                followerCount#+ commentCount#+ ratingAvg?%+ ratingCount#+ redirect?+}"),
    ("ChapterRow", "{id number# title publishedAt wordCount#}"),
    ("Mark", "{mark start# end#}"),
    ("Block", "{id type text marks:[Mark]}"),
    ("Document", "{version# blocks:[Block]}"),
    ("Chapter", "{id storyId storySlug storyTitle number# title publishedAt wordCount#
                  content:Document prev?~# next?~#}"),
    ("StudioStory", "{id slug title synopsis cover?:Cover progress reviewState reviewReason?
                      genreIds:[#] tags:[] milestones:[{chapterId number# title}]
                      publishedChapterCount# draftCount# wordCount# followerCount#
                      authorFollowerCount# updatedAt version#}"),
    ("StudioChapter", "{id storyId number?# title state content:Document wordCount# hasDraft!
                        version#}"),
    ("StudioChapterRow", "{id storyId number?# title state wordCount# hasDraft! version#}"),
    ("Profile", "{handle penName bio}"),
    ("ShelfItem", "{storyId title story?:Card inReading! isFavorite! lastReadAt? chapterNumber?#
                    paragraphId? readCount# newChapters#}"),
    ("Bookmark", "{id story:{id slug? title} chapterNumber# chapterTitle paragraphId? note?
                   createdAt}"),
];

struct Route {
    /// The module that builds it. `M0`: it works already.
    owner: &'static str,
    method: &'static str,
    path: &'static str,
    /// Query and header parameters that the document names.
    params: &'static str,
    /// Shape of the body of the request. `-` = no body, `* X` = raw bytes, or X.
    request: &'static str,
    /// Good answers: `<status> <shape>`, more than one with ` | ` between them.
    /// `-` = no body, `*` = a file.
    answer: &'static str,
    /// A request that is right.
    example: &'static str,
}

#[rustfmt::skip]
const ROUTES: &[Route] = &[
    // catalog, public
    r("M0", "get", "/stories", "genre tag progress length sort cursor", "-", "200 ListedCards", ""),
    r("M0", "get", "/stories/{slug}", "", "-", "200 Story", ""),
    r("CT-01", "get", "/stories/{slug}/chapters", "cursor", "-",
      "200 {items:[ChapterRow] nextCursor?}", ""),
    r("M0", "get", "/stories/{slug}/chapters/{number}", "", "-", "200 Chapter", ""),
    r("CT-01", "get", "/stories/{slug}/thread", "", "-",
      "200 {chapterCount# milestones:[{number# title}]}", ""),
    r("CT-01", "get", "/genres", "", "-",
      "200 {items:[{id# slug name storyCount# children:[{id# slug name storyCount#}]}]}", ""),
    r("CT-01", "get", "/tags/popular", "", "-", "200 {items:[{slug name storyCount#}]}", ""),
    r("CT-02", "get", "/authors/{handle}", "cursor", "-",
      "200 {userId handle penName bio totalReads# followerCount# stories:Cards}", ""),
    // catalog, Studio
    r("CT-02", "post", "/studio/author-profile", "", "{penName bio?}", "200 Profile | 201 Profile",
      r#"{"penName":"Mộc Lan"}"#),
    r("CT-02", "get", "/studio/stories", "cursor", "-",
      "200 {items:[StudioStory] nextCursor?}", ""),
    r("CT-02", "post", "/studio/stories", "", "{title}", "201 StudioStory",
      r#"{"title":"Kiếm Tôn Vô Cực"}"#),
    r("CT-02", "get", "/studio/stories/{id}", "", "-", "200 StudioStory", ""),
    r("CT-02", "patch", "/studio/stories/{id}", "If-Match",
      "{title? synopsis? progress? coverMediaId? genreIds?:[#] tags?:[]}", "200 StudioStory",
      r#"{"title":"Kiếm Tôn Vô Cực"}"#),
    r("CT-02", "delete", "/studio/stories/{id}", "", "-", "204 -", ""),
    r("CT-02", "post", "/studio/stories/{id}/submit", "", "-", "200 {reviewState}", ""),
    r("CT-02", "put", "/studio/stories/{id}/milestones", "", "[{chapterId title}]", "204 -",
      r#"[{"chapterId":"0197a000-0000-7000-8000-000000000001","title":"Khởi đầu"}]"#),
    r("CT-03", "get", "/studio/stories/{id}/chapters", "state cursor", "-",
      "200 {items:[StudioChapterRow] nextCursor?}", ""),
    r("CT-03", "post", "/studio/stories/{id}/chapters", "", "{title?}", "201 StudioChapter",
      r#"{"title":"Hồi 1"}"#),
    r("CT-03", "put", "/studio/stories/{id}/chapters/order", "", "{chapterId after?}", "204 -",
      r#"{"chapterId":"0197a000-0000-7000-8000-000000000001","after":null}"#),
    r("CT-03", "get", "/studio/chapters/{id}", "", "-", "200 StudioChapter", ""),
    r("CT-03", "patch", "/studio/chapters/{id}", "If-Match", "{title? content?:Document}",
      "200 {version# wordCount# newIds:[{block# id}]}", r#"{"title":"Hồi 1"}"#),
    r("CT-03", "delete", "/studio/chapters/{id}", "", "-", "204 -", ""),
    r("CT-03", "post", "/studio/chapters/{id}/publish", "If-Match", "-",
      "200 {number# visible! path?}", ""),
    r("MD-02", "post", "/studio/stories/{id}/import", "preview confirm",
      "* {importId encoding chapters:[#]}", "201 {created#} | 202 {importId}",
      r#"{"importId":"0197a000-0000-7000-8000-000000000001","encoding":"utf-8","chapters":[0]}"#),
    r("MD-02", "get", "/studio/imports/{importId}", "", "-",
      "200 {state failure? sure! skippedImages#
            previews:[{encoding chapters:[{title wordCount# start}]}]}", ""),
    r("MD-02", "get", "/studio/stories/{id}/export", "format", "-", "200 *", ""),
    // library
    r("LB-01", "get", "/me/library", "shelf q sort cursor", "-",
      "200 {items:[ShelfItem] nextCursor?}", ""),
    r("LB-01", "get", "/me/library/recent", "", "-", "200 {items:[ShelfItem]}", ""),
    r("LB-01", "put", "/me/library/{storyId}", "", "{inReading?! isFavorite?!}", "204 -",
      r#"{"inReading":true}"#),
    r("LB-01", "delete", "/me/library/{storyId}", "", "-", "204 -", ""),
    r("LB-01", "put", "/me/progress/{storyId}", "", "{chapterNumber# paragraphId? at}", "204 -",
      r#"{"chapterNumber":1,"at":"2027-01-15T10:00:00Z"}"#),
    r("LB-01", "post", "/me/progress/merge", "",
      "{items:[{storyId chapterNumber# paragraphId? at}]}", "200 {skipped:[]}", r#"{"items":[]}"#),
    r("LB-01", "get", "/me/bookmarks", "cursor", "-", "200 {items:[Bookmark] nextCursor?}", ""),
    r("LB-01", "post", "/me/bookmarks", "", "{chapterId paragraphId? note?}", "200 {id}",
      r#"{"chapterId":"0197a000-0000-7000-8000-000000000001"}"#),
    r("LB-01", "delete", "/me/bookmarks/{id}", "", "-", "204 -", ""),
];

const fn r(
    owner: &'static str,
    method: &'static str,
    path: &'static str,
    params: &'static str,
    request: &'static str,
    answer: &'static str,
    example: &'static str,
) -> Route {
    Route {
        owner,
        method,
        path,
        params,
        request,
        answer,
        example,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Text,
    Whole,
    Number,
    YesNo,
    List(Box<Shape>),
    Object(Vec<Field>),
}

#[derive(Debug, Clone, PartialEq)]
struct Field {
    name: String,
    /// `?`
    optional: bool,
    /// `+`
    later: bool,
    /// `~`
    free: bool,
    shape: Shape,
}

/// Reads one shape and leaves what stands behind it.
fn shape(text: &mut &str) -> Shape {
    *text = text.trim_start();
    if let Some(rest) = text.strip_prefix('[') {
        *text = rest.trim_start();
        let item = match text.chars().next() {
            Some(']') => Shape::Text,
            Some('#') => {
                *text = &text[1..];
                Shape::Whole
            }
            _ => shape(text),
        };
        *text = text.trim_start().strip_prefix(']').expect("a ]");
        return Shape::List(Box::new(item));
    }
    if let Some(rest) = text.strip_prefix('{') {
        *text = rest;
        let mut fields = Vec::new();
        loop {
            *text = text.trim_start();
            if let Some(rest) = text.strip_prefix('}') {
                *text = rest;
                return Shape::Object(fields);
            }
            let name = word(text);
            let marks: String = text
                .chars()
                .take_while(|mark| "?+~#%!".contains(*mark))
                .collect();
            *text = &text[marks.len()..];
            let shape = if let Some(rest) = text.strip_prefix(':') {
                *text = rest;
                shape(text)
            } else if marks.contains('#') {
                Shape::Whole
            } else if marks.contains('%') {
                Shape::Number
            } else if marks.contains('!') {
                Shape::YesNo
            } else {
                Shape::Text
            };
            fields.push(Field {
                name,
                optional: marks.contains('?'),
                later: marks.contains('+'),
                free: marks.contains('~'),
                shape,
            });
        }
    }
    let name = word(text);
    let named = SHAPES.iter().find(|(known, _)| *known == name);
    whole(named.unwrap_or_else(|| panic!("no shape {name:?}")).1)
}

fn word(text: &mut &str) -> String {
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    assert!(!name.is_empty(), "a name before {rest:?}");
    *text = rest;
    name.to_owned()
}

fn whole(text: &str) -> Shape {
    let mut rest = text;
    let shape = shape(&mut rest);
    assert_eq!(rest.trim(), "", "after the shape in {text:?}");
    shape
}

fn words(text: &str) -> BTreeSet<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn names(list: &Value) -> BTreeSet<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|name| name.as_str().expect("a name").to_owned())
        .collect()
}

/// Follows `$ref`, and the wrappers that say "or null". Also says whether null is allowed.
fn resolve<'a>(doc: &'a Value, mut schema: &'a Value) -> (&'a Value, bool) {
    let mut nullable = false;
    for _ in 0..10 {
        if let Some(name) = schema["$ref"].as_str() {
            let name = name
                .strip_prefix("#/components/schemas/")
                .expect("a schema");
            schema = &doc["components"]["schemas"][name];
            assert!(schema.is_object(), "schema {name} is missing");
        } else if let Some(choice) = ["allOf", "oneOf", "anyOf"]
            .iter()
            .find_map(|k| schema[*k].as_array())
        {
            let real: Vec<&Value> = choice.iter().filter(|s| s["type"] != "null").collect();
            assert_eq!(real.len(), 1, "one shape, not several: {schema}");
            nullable |= real.len() < choice.len();
            schema = real[0];
        } else {
            nullable |= names_of_type(schema).contains("null");
            return (schema, nullable);
        }
    }
    panic!("the schema refers to itself: {schema}");
}

fn names_of_type(schema: &Value) -> BTreeSet<String> {
    match &schema["type"] {
        Value::String(one) => BTreeSet::from([one.clone()]),
        several => names(several),
    }
}

struct Check<'a> {
    doc: &'a Value,
    /// CT-01 has not begun, so the routes of M0 still answer as M0.
    before_ct01: bool,
    request: bool,
}

impl Check<'_> {
    fn compare(&self, schema: &Value, wanted: &Shape, place: &str) {
        let (schema, _) = resolve(self.doc, schema);
        let mut kind = names_of_type(schema);
        kind.remove("null");
        let expected = match wanted {
            Shape::Text => "string",
            Shape::Whole => "integer",
            Shape::Number => "number",
            Shape::YesNo => "boolean",
            Shape::List(_) => "array",
            Shape::Object(_) => "object",
        };
        assert_eq!(kind, words(expected), "{place}: {schema}");
        match wanted {
            Shape::List(item) => self.compare(&schema["items"], item, &format!("{place}[]")),
            Shape::Object(fields) => self.fields(schema, fields, place),
            _ => {}
        }
    }

    fn fields(&self, schema: &Value, fields: &[Field], place: &str) {
        let declared: BTreeSet<String> = schema["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{place}: named fields, not {schema}"))
            .keys()
            .cloned()
            .collect();
        let listed: BTreeSet<String> = fields.iter().map(|f| f.name.clone()).collect();
        assert_eq!(declared, listed, "{place}: fields");
        let required = names(&schema["required"]);
        for field in fields {
            let place = format!("{place}.{}", field.name);
            let property = &schema["properties"][&field.name];
            let must = if self.request {
                Some(!field.optional)
            } else if field.free || (field.later && !self.before_ct01) {
                None
            } else {
                Some(!field.later)
            };
            if let Some(must) = must {
                assert_eq!(required.contains(&field.name), must, "{place}: required");
            }
            if !self.request {
                let (_, nullable) = resolve(self.doc, property);
                assert_eq!(nullable, field.optional, "{place}: may be null");
            }
            self.compare(property, &field.shape, &place);
        }
    }
}

fn check_document(doc: &Value, route: &Route) {
    let name = format!("{} {}", route.method, route.path);
    let operation = &doc["paths"][format!("/api/v1{}", route.path)][route.method];
    assert!(operation.is_object(), "{name} is not declared");
    let mut check = Check {
        doc,
        before_ct01: !begun("CT-01"),
        request: true,
    };

    let mut params: BTreeSet<String> = operation["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["in"] != "path")
        .map(|p| p["name"].as_str().expect("a name").to_owned())
        .collect();
    params.remove("limit"); // allowed on every list
    assert_eq!(params, words(route.params), "{name}: parameters");

    let body = &operation["requestBody"]["content"];
    let (bytes, wanted) = match route.request.strip_prefix("* ") {
        Some(rest) => (true, rest),
        None => (false, route.request),
    };
    if wanted == "-" {
        assert!(body.is_null(), "{name} has no body: {body}");
    } else {
        let kinds = body
            .as_object()
            .unwrap_or_else(|| panic!("{name}: a body, not {body}"));
        let other = kinds.keys().any(|kind| kind != "application/json");
        assert_eq!(other, bytes, "{name}: raw bytes as well");
        let schema = &body["application/json"]["schema"];
        check.compare(schema, &whole(wanted), &format!("{name}: request"));
    }

    check.request = false;
    let answers: BTreeMap<&str, &str> = route
        .answer
        .split(" | ")
        .map(|answer| answer.split_once(' ').expect("status and shape"))
        .collect();
    let good: Vec<&str> = operation["responses"]
        .as_object()
        .expect("answers")
        .keys()
        .map(String::as_str)
        .filter(|status| status.starts_with('2'))
        .collect();
    let expected: Vec<&str> = answers.keys().copied().collect();
    assert_eq!(good, expected, "{name}: status");
    for (status, wanted) in answers {
        let content = &operation["responses"][status]["content"];
        let answer = &content["application/json"]["schema"];
        match wanted {
            "-" => assert!(content.is_null(), "{name}: no body, not {content}"),
            "*" => assert!(content.is_object() && answer.is_null(), "{name}: a file"),
            _ => check.compare(answer, &whole(wanted), &format!("{name}: {status}")),
        }
    }
}

/// The words that a block and a mark may use (#247).
fn check_block_words(doc: &Value) {
    let path = "/api/v1/stories/{slug}/chapters/{number}";
    let answer = &doc["paths"][path]["get"]["responses"]["200"]["content"]["application/json"];
    let (chapter, _) = resolve(doc, &answer["schema"]);
    let (document, _) = resolve(doc, &chapter["properties"]["content"]);
    assert_eq!(document, &doc["components"]["schemas"]["BlockDocument"]);
    let (block, _) = resolve(doc, &document["properties"]["blocks"]["items"]);
    let (kind, _) = resolve(doc, &block["properties"]["type"]);
    let kinds = words("paragraph heading quote scene_break");
    assert_eq!(names(&kind["enum"]), kinds);
    let (span, _) = resolve(doc, &block["properties"]["marks"]["items"]);
    let (mark, _) = resolve(doc, &span["properties"]["mark"]);
    assert_eq!(names(&mark["enum"]), words("bold italic"));
}

/// A later module has begun to build its routes: its pack is installed, or it is done.
fn begun(owner: &str) -> bool {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let file = format!("acceptance_{}", owner.to_lowercase().replace('-', "_"));
    let mut folders = vec![crates.join("server/tests"), crates.join("platform/tests")];
    for entry in std::fs::read_dir(crates.join("modules")).expect("modules") {
        folders.push(entry.expect("a module").path().join("tests"));
    }
    folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .any(|entry| {
            let name = entry.expect("a file").file_name();
            name.to_string_lossy().starts_with(&file)
        })
}

/// `an`: the owner, with every right and a fresh second factor.
fn an(clock: &SystemClock) -> Actor {
    Actor::User {
        id: UserId::new(),
        roles: vec![RoleKey("admin".to_owned())],
        capabilities: Capability::ALL.iter().copied().collect(),
        verified: true,
        mfa_at: Some(clock.now()),
        is_owner: true,
    }
}

mod openapi {
    use super::*;

    #[tokio::test]
    async fn all_routes_declared() {
        let printed = Command::new(env!("CARGO_BIN_EXE_vocuc"))
            .arg("openapi")
            .output()
            .expect("run vocuc openapi");
        assert!(printed.status.success());
        let doc: Value = serde_json::from_slice(&printed.stdout).expect("JSON");
        for route in ROUTES {
            check_document(&doc, route);
        }
        check_block_words(&doc);

        // These two crates declare nothing else. `GET /me/story-state/…` comes with CN-03.
        let modules = server::modules::modules();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for part in modules
            .iter()
            .filter(|m| ["catalog", "library"].contains(&m.name))
        {
            let document = serde_json::to_value((part.openapi)()).unwrap();
            for (path, item) in document["paths"].as_object().into_iter().flatten() {
                let methods = [
                    "get", "put", "post", "delete", "patch", "head", "options", "trace",
                ];
                let own = methods.iter().filter(|m| item[**m].is_object());
                declared
                    .entry(path.clone())
                    .or_default()
                    .extend(own.map(|m| (*m).to_owned()));
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for route in ROUTES {
            expected
                .entry(format!("/api/v1{}", route.path))
                .or_default()
                .insert(route.method.to_owned());
        }
        if begun("CN-03") {
            declared.remove("/api/v1/me/story-state/{storyId}");
        }
        assert_eq!(declared, expected);

        // Each route really exists, and does not pretend to work.
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(SystemClock),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let app = server::http::build_router(state, &modules, axum::Router::new());
        for (number, route) in ROUTES.iter().enumerate() {
            let name = format!("{} {}", route.method, route.path);
            let mut uri = format!("/api/v1{}", route.path);
            for id in ["{id}", "{storyId}", "{importId}"] {
                uri = uri.replace(id, ID);
            }
            uri = uri
                .replace("{slug}", "khong-co-truyen-nay")
                .replace("{number}", "1")
                .replace("{handle}", "chi");
            uri += match route.path {
                "/studio/stories/{id}/import" => "?confirm",
                "/studio/stories/{id}/export" => "?format=txt",
                "/me/library" => "?shelf=reading",
                _ => "",
            };
            // An address for each request, so that no limit counts them together.
            let address = SocketAddr::from(([203, 0, 113, u8::try_from(number).unwrap()], 9));
            let request = Request::builder()
                .method(route.method.to_uppercase().as_str())
                .uri(&uri)
                .header("content-type", "application/json")
                .header("content-length", route.example.len())
                .header("if-match", "\"1\"")
                .header("origin", ORIGIN)
                .header("cookie", "__Host-vc_csrf=acc-token")
                .header("x-csrf-token", "acc-token")
                .extension(ConnectInfo(address))
                .extension(an(&SystemClock))
                .body(Body::from(route.example))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let code = body["error"]["code"].as_str().unwrap_or_default();
            if route.owner == "M0" && !begun("CT-01") {
                // No story is there yet. These three keep the answers of M0.
                if route.path == "/stories" {
                    assert_eq!((status, &body), (200, &json!({"items": []})), "{name}");
                } else {
                    let missing = (404, "catalog.story_not_found");
                    assert_eq!((status, code), missing, "{name}: {body}");
                }
            } else if route.owner == "M0" || begun(route.owner) {
                assert_ne!(code, "server.not_found", "{name}");
                assert_ne!(code, "server.method_not_allowed", "{name}");
            } else {
                assert_eq!((status, code), (501, "server.not_built"), "{name}: {body}");
            }
        }

        // The question above can be answered with no: a wrong path and a wrong method.
        for (method, path, status) in [
            ("GET", "/api/v1/studio/volumes", 404),
            ("PUT", "/api/v1/genres", 405),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("origin", ORIGIN)
                .header("cookie", "__Host-vc_csrf=acc-token")
                .header("x-csrf-token", "acc-token")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{method} {path}");
        }
    }
}
