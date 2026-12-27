//! Acceptance tests for CN-03 (declared routes of community, stats, discovery,
//! notify, moderation and console, and the personal state of one story).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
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

/// The words of `ReasonCode`, in the order of the spec.
macro_rules! reasons {
    () => {
        "spam|harassment|hate|violence|sexual|minors|copyright|not_ready|wrong_info|other"
    };
}

/// Shapes with a name. How a shape is written:
/// - `{a b# c% d! e:[X] f=x|y}`: an object with exactly these fields. A field is a text,
///   unless it ends with `#` (whole number), `%` (number) or `!` (yes or no), may only be one
///   of the words after `=`, or has a shape after `:`.
/// - `[X]`: a list of X; `[]` a list of texts, `[=x|y]` of these words, `<#>` a whole number
///   for each key.
/// - `^X`: the named shape X once more, inside itself.
/// - `...X`: the fields of the named shape X stand here as well.
/// - `?`: may be null; in a request: may be left out.
/// - `+`: M0 does not answer it yet, so it is not `required` before CT-01 builds it.
#[rustfmt::skip]
const SHAPES: &[(&str, &str)] = &[
    ("Cover", "{s m l color}"),
    ("Author", "{userId penName handle?+}"),
    ("Card", "{id slug title author:Author progress publishedChapterCount# lastChapterAt
               cover?+:Cover totalReads#+ ratingAvg?%+ ratingCount#+}"),
    ("Person", "{id handle displayName}"),
    ("Comment", "{id state=visible|hidden|deleted author?:Person isAuthorReply! body? createdAt
                  edited! paragraphId? chapterNumber?# replyCount# replies:[^Comment]}"),
    ("Comments", "{items:[Comment] nextCursor?}"),
    ("Numbers", "{reads# follows# comments# ratings#}"),
    ("Notice", "{id kind=new_chapters|decision|system at read! title? path? first?# last?#
                 action? text?}"),
    ("Case", concat!("{id kind=story_review|content_report|user_report|copyright
               state=open|in_review|resolved|dismissed targetType=story|chapter|comment|user
               title reasons:[=", reasons!(), "] reportCount# createdAt dueAt
               claimedBy?:{displayName until}}")),
];

struct Route {
    /// The module that builds it.
    owner: &'static str,
    method: &'static str,
    path: &'static str,
    /// Query and header parameters that the document names, with `=` and their words.
    params: &'static str,
    /// Shape of the body of the request. `-` = no body.
    request: &'static str,
    /// Good answers: `<status> <shape>`, more than one with ` | ` between them.
    /// `-` = no body.
    answer: &'static str,
    /// A request that is right.
    example: &'static str,
}

#[rustfmt::skip]
const ROUTES: &[Route] = &[
    // community
    r("CM-01", "get", "/stories/{slug}/comments", "sort=top|new cursor", "-", "200 Comments", ""),
    r("CM-01", "get", "/chapters/{id}/comments", "paragraphId sort=top|new cursor", "-",
      "200 Comments", ""),
    r("CM-01", "get", "/comments/{id}/replies", "cursor", "-", "200 Comments", ""),
    r("CM-01", "get", "/chapters/{id}/comment-counts", "", "-", "200 {total# paragraphs:<#>}", ""),
    r("CM-01", "post", "/comments", "", "{storyId chapterId? paragraphId? parentId? body}",
      "201 Comment", r#"{"storyId":"0197a000-0000-7000-8000-000000000001","body":"Hay quá"}"#),
    r("CM-01", "patch", "/comments/{id}", "", "{body}", "200 Comment", r#"{"body":"Hay quá"}"#),
    r("CM-01", "delete", "/comments/{id}", "", "-", "204 -", ""),
    r("CM-01", "post", "/comments/{id}/hide", "", concat!("{reason?=", reasons!(), "}"), "204 -",
      r#"{"reason":"spam"}"#),
    r("CM-01", "post", "/comments/{id}/restore", "", concat!("{reason?=", reasons!(), "}"),
      "204 -", r#"{"reason":"other"}"#),
    r("CM-01", "get", "/studio/comments", "storyId unanswered cursor", "-",
      "200 {items:[{...Comment story:{id slug title}}] nextCursor?}", ""),
    r("CM-02", "put", "/stories/{id}/rating", "", "{score#}", "204 -", r#"{"score":5}"#),
    r("CM-02", "delete", "/stories/{id}/rating", "", "-", "204 -", ""),
    r("CM-02", "put", "/stories/{id}/follow", "", "-", "204 -", ""),
    r("CM-02", "delete", "/stories/{id}/follow", "", "-", "204 -", ""),
    r("CM-02", "put", "/authors/{id}/follow", "", "-", "204 -", ""),
    r("CM-02", "delete", "/authors/{id}/follow", "", "-", "204 -", ""),
    r("CM-02", "get", "/authors/{id}/follow", "", "-", "200 {following!}", ""),
    // server, because it joins library and community
    r("LB-01", "get", "/me/story-state/{storyId}", "", "-",
      "200 {inReading! isFavorite! following! followingAuthor! myRating?# chapterNumber?#
            paragraphId? readBitmap}", ""),
    // stats
    r("ST-02", "post", "/presence", "", "{}", "204 -", "{}"),
    r("ST-02", "get", "/studio/stats", "storyId range=7d|30d|90d", "-",
      "200 {series:[{day reads# follows# comments# ratings# complete!}] totals:Numbers
            change:{reads?% follows?% comments?% ratings?%}
            heat:[{number# title reads# rereads# level#}]}", ""),
    // discovery
    r("ST-01", "get", "/rankings/{kind}", "", "-",
      "200 {kind=hot|weekly|monthly|all_time|new computedAt comparedWith?
            items:[{rank# movement?# value% story:Card}]}", ""),
    r("CT-05", "get", "/search", "q genre progress sort cursor", "-",
      "200 {items:[{story:Card marks:[{start# length#}]}] didYouMean? nextCursor?}", ""),
    r("CT-05", "get", "/search/suggest", "q", "-",
      "200 {items:[{slug title penName cover?:Cover}]}", ""),
    // notify
    r("NT-01", "get", "/me/notifications", "cursor", "-", "200 {items:[Notice] nextCursor?}", ""),
    r("NT-01", "get", "/me/notifications/unread-count", "", "-", "200 {count#}", ""),
    r("NT-01", "post", "/me/notifications/read", "", "{ids?:[] upTo?}", "204 -",
      r#"{"upTo":"0197a000-0000-7000-8000-000000000001"}"#),
    // moderation
    r("MO-01", "post", "/reports", "",
      concat!("{targetType=story|chapter|comment|user targetId reason=", reasons!(), " details?}"),
      "202 -", r#"{"targetType":"story","targetId":"0197a000-0000-7000-8000-000000000001",
                   "reason":"spam"}"#),
    r("MO-01", "post", "/takedown-requests", "",
      "{claimantName claimantEmail workTitle urls:[] statement captcha}", "202 -",
      r#"{"claimantName":"Du","claimantEmail":"du@example.com","workTitle":"Truyện Kiều",
          "urls":["https://thuvienvocuc.example/truyen/a"],"statement":"Của tôi","captcha":"x"}"#),
    r("MO-01", "get", "/mod/cases", "kind=story_review|content_report|user_report|copyright
      state=open|in_review|resolved|dismissed cursor", "-",
      "200 {items:[Case] nextCursor? openCount#}", ""),
    r("MO-01", "get", "/mod/cases/{id}", "", "-",
      concat!("200 {...Case content contentVersion author?:Person
            reports:[{reason=", reasons!(), " details? at}]
            history:[{action reason?=", reasons!(), " at}]
            actions:[=approve|reject|hide|restore|dismiss]}"), ""),
    r("MO-01", "post", "/mod/cases/{id}/claim", "", "{token?}", "200 {token until}", "{}"),
    r("MO-01", "post", "/mod/cases/{id}/release", "", "{token}", "204 -",
      r#"{"token":"0197a000-0000-7000-8000-000000000001"}"#),
    r("MO-01", "post", "/mod/cases/{id}/decide", "",
      concat!("{token contentVersion action=approve|reject|hide|restore|dismiss reason?=",
              reasons!(), " note?}"),
      "204 -", r#"{"token":"0197a000-0000-7000-8000-000000000001","contentVersion":"1",
                   "action":"approve"}"#),
    r("MO-01", "post", "/admin/takedowns", "",
      "{caseId targetType=story|chapter|comment|user targetId legalReason}", "204 -",
      r#"{"caseId":"0197a000-0000-7000-8000-000000000001","targetType":"story",
          "targetId":"0197a000-0000-7000-8000-000000000001","legalReason":"Điều 28"}"#),
    r("MO-01", "get", "/admin/users/{id}/sanctions", "", "-",
      "200 {items:[{id kind=suspend|ban reason startsAt endsAt? revokedAt? by}]}", ""),
    r("MO-01", "post", "/admin/users/{id}/sanctions", "", "{kind=suspend|ban until? reason}",
      "201 {id}", r#"{"kind":"ban","reason":"Quảng cáo nhiều lần"}"#),
    r("MO-01", "delete", "/admin/sanctions/{id}", "", "{reason}", "204 -",
      r#"{"reason":"Nhầm người"}"#),
    // console
    r("ST-02", "get", "/admin/kpis", "", "-",
      "200 {at readersOnline?# readsToday?# newChaptersToday?# openCases?# overdueCases?#}", ""),
    r("ST-02", "get", "/admin/reads-24h", "", "-", "200 {points:[{at value?#}]}", ""),
    r("ST-02", "get", "/admin/unusual", "day", "-",
      "200 {items:[{storyId title day test=burst|diversity|jump reads# ratio?%}]}", ""),
    r("ST-02", "get", "/admin/activity", "after", "-",
      "200 {items:[{source=decision|audit|chapter|account id at actor? action title?}]
            nextCursor?}", ""),
];

/// The crates of this module, which declare nothing else. `POST /reads` is from M0.
const CRATES: [&str; 6] = [
    "community",
    "stats",
    "discovery",
    "notify",
    "moderation",
    "console",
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
    /// One of these words.
    Words(BTreeSet<String>),
    /// A whole number for each key.
    Counts,
    /// A named shape inside itself.
    Again(String),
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
    shape: Shape,
}

/// Reads one shape and leaves what stands behind it.
fn shape(text: &mut &str) -> Shape {
    *text = text.trim_start();
    if let Some(rest) = text.strip_prefix("<#>") {
        *text = rest;
        return Shape::Counts;
    }
    if let Some(rest) = text.strip_prefix('^') {
        *text = rest;
        return Shape::Again(word(text));
    }
    if let Some(rest) = text.strip_prefix('=') {
        *text = rest;
        return Shape::Words(choice(text));
    }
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
            if let Some(rest) = text.strip_prefix("...") {
                *text = rest;
                let Shape::Object(more) = shape(text) else {
                    panic!("an object before {text:?}");
                };
                fields.extend(more);
                continue;
            }
            let name = word(text);
            let marks: String = text
                .chars()
                .take_while(|mark| "?+#%!".contains(*mark))
                .collect();
            *text = &text[marks.len()..];
            let shape = if let Some(rest) = text.strip_prefix(':') {
                *text = rest;
                shape(text)
            } else if text.starts_with('=') {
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
                shape,
            });
        }
    }
    let name = word(text);
    let named = SHAPES.iter().find(|(known, _)| *known == name);
    whole(named.unwrap_or_else(|| panic!("no shape {name:?}")).1)
}

/// Words with `|` between them.
fn choice(text: &mut &str) -> BTreeSet<String> {
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '|')
        .unwrap_or(text.len());
    let (words, rest) = text.split_at(end);
    *text = rest;
    words.split('|').map(str::to_owned).collect()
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

/// Follows `$ref`, and the wrappers that say "or null"; the parts of one object that stand
/// in an `allOf` become one object. Also says whether null is allowed.
fn resolve(doc: &Value, schema: &Value) -> (Value, bool) {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name
            .strip_prefix("#/components/schemas/")
            .expect("a schema");
        let named = &doc["components"]["schemas"][name];
        assert!(named.is_object(), "schema {name} is missing");
        return resolve(doc, named);
    }
    if let Some(all) = schema["allOf"].as_array().filter(|all| all.len() > 1) {
        let (mut fields, mut required) = (serde_json::Map::new(), Vec::new());
        for part in all {
            let (part, _) = resolve(doc, part);
            for (name, field) in part["properties"].as_object().expect("an object") {
                assert!(
                    fields.insert(name.clone(), field.clone()).is_none(),
                    "{name}"
                );
            }
            required.extend(names(&part["required"]));
        }
        let one = json!({"type": "object", "properties": fields, "required": required});
        return (one, false);
    }
    if let Some(choice) = ["allOf", "oneOf", "anyOf"]
        .iter()
        .find_map(|k| schema[*k].as_array())
    {
        let real: Vec<&Value> = choice.iter().filter(|s| s["type"] != "null").collect();
        assert_eq!(real.len(), 1, "one shape, not several: {schema}");
        let (one, nullable) = resolve(doc, real[0]);
        return (one, nullable || real.len() < choice.len());
    }
    let nullable = names_of_type(schema).contains("null");
    (schema.clone(), nullable)
}

fn names_of_type(schema: &Value) -> BTreeSet<String> {
    match &schema["type"] {
        Value::String(one) => BTreeSet::from([one.clone()]),
        several => names(several),
    }
}

fn field_names(schema: &Value, place: &str) -> BTreeSet<String> {
    // An object without fields may leave the list out.
    if schema["properties"].is_null() && schema["additionalProperties"] == false {
        return BTreeSet::new();
    }
    let fields = schema["properties"].as_object();
    let fields = fields.unwrap_or_else(|| panic!("{place}: named fields, not {schema}"));
    fields.keys().cloned().collect()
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
        let mut kind = names_of_type(&schema);
        kind.remove("null");
        let expected = match wanted {
            Shape::Text | Shape::Words(_) => "string",
            Shape::Whole => "integer",
            Shape::Number => "number",
            Shape::YesNo => "boolean",
            Shape::List(_) => "array",
            Shape::Object(_) | Shape::Counts | Shape::Again(_) => "object",
        };
        assert_eq!(kind, words(expected), "{place}: {schema}");
        match wanted {
            Shape::List(item) => self.compare(&schema["items"], item, &format!("{place}[]")),
            Shape::Object(fields) => self.fields(&schema, fields, place),
            Shape::Words(words) => {
                let listed = schema["enum"].as_array().into_iter().flatten();
                let listed: Vec<&str> = listed.filter_map(Value::as_str).collect();
                let listed: BTreeSet<String> = listed.iter().map(|w| (*w).to_owned()).collect();
                assert_eq!(listed, *words, "{place}: the words that are allowed");
            }
            Shape::Counts => {
                let count = &schema["additionalProperties"];
                self.compare(count, &Shape::Whole, &format!("{place}.*"));
            }
            Shape::Again(name) => {
                let Shape::Object(fields) = whole(name) else {
                    panic!("{name} is an object");
                };
                let wanted: BTreeSet<String> = fields.into_iter().map(|f| f.name).collect();
                assert_eq!(field_names(&schema, place), wanted, "{place}: fields");
            }
            _ => {}
        }
    }

    fn fields(&self, schema: &Value, fields: &[Field], place: &str) {
        let listed: BTreeSet<String> = fields.iter().map(|f| f.name.clone()).collect();
        assert_eq!(field_names(schema, place), listed, "{place}: fields");
        if self.request {
            // A field that nobody knows is refused, not ignored.
            assert_eq!(
                schema["additionalProperties"], false,
                "{place}: other fields"
            );
        }
        let required = names(&schema["required"]);
        for field in fields {
            let place = format!("{place}.{}", field.name);
            let property = &schema["properties"][&field.name];
            let must = if self.request {
                Some(!field.optional)
            } else if field.later && !self.before_ct01 {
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

    let mut params: BTreeMap<String, &Value> = operation["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["in"] != "path")
        .map(|p| (p["name"].as_str().expect("a name").to_owned(), &p["schema"]))
        .collect();
    params.remove("limit"); // allowed on every list
    let wanted: BTreeMap<&str, Option<&str>> = route
        .params
        .split_whitespace()
        .map(|param| match param.split_once('=') {
            Some((param, words)) => (param, Some(words)),
            None => (param, None),
        })
        .collect();
    let declared: Vec<&str> = params.keys().map(String::as_str).collect();
    let listed: Vec<&str> = wanted.keys().copied().collect();
    assert_eq!(declared, listed, "{name}: parameters");
    for (param, words) in wanted {
        if let Some(mut words) = words {
            let words = Shape::Words(choice(&mut words));
            check.compare(params[param], &words, &format!("{name}: {param}"));
        }
    }

    let body = &operation["requestBody"]["content"];
    if route.request == "-" {
        assert!(body.is_null(), "{name} has no body: {body}");
    } else {
        let kinds: Vec<&String> = body
            .as_object()
            .into_iter()
            .flat_map(|k| k.keys())
            .collect();
        assert_eq!(kinds, ["application/json"], "{name}: the body");
        let schema = &body["application/json"]["schema"];
        check.compare(schema, &whole(route.request), &format!("{name}: request"));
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
            _ => check.compare(answer, &whole(wanted), &format!("{name}: {status}")),
        }
    }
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

/// The access table of PL-02 has exactly the routes of this module, sorted.
fn check_access() {
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    );
    let file = root.join("testdata/access/CN-03.json");
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("access table: {e}"));
    let rows: Vec<Value> = serde_json::from_str(&text).expect("JSON");
    let listed: Vec<String> = rows
        .iter()
        .map(|row| row["route"].as_str().expect("a route").to_owned())
        .collect();
    let routes: BTreeSet<String> = ROUTES
        .iter()
        .map(|route| format!("{} {}", route.method.to_uppercase(), route.path))
        .collect();
    assert_eq!(listed, routes.into_iter().collect::<Vec<_>>());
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
        check_access();

        let modules = server::modules::modules();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for part in modules.iter().filter(|m| CRATES.contains(&m.name)) {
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
        let mut expected = BTreeMap::from([("/api/v1/reads".to_owned(), words("post"))]);
        for route in ROUTES
            .iter()
            .filter(|r| r.path != "/me/story-state/{storyId}")
        {
            expected
                .entry(format!("/api/v1{}", route.path))
                .or_default()
                .insert(route.method.to_owned());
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
            for id in ["{id}", "{storyId}"] {
                uri = uri.replace(id, ID);
            }
            uri = uri
                .replace("{slug}", "khong-co-truyen-nay")
                .replace("{kind}", "hot");
            uri += match route.path {
                "/search" | "/search/suggest" => "?q=kiem",
                "/studio/stats" => "?range=7d",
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
            if begun(route.owner) {
                assert_ne!(code, "server.not_found", "{name}");
                assert_ne!(code, "server.method_not_allowed", "{name}");
            } else {
                assert_eq!((status, code), (501, "server.not_built"), "{name}: {body}");
            }
        }

        // The question above can be answered with no: a wrong path and a wrong method.
        for (method, path, status) in [
            ("GET", "/api/v1/me/notification-prefs", 404),
            ("PUT", "/api/v1/reports", 405),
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
