//! PL-02, the coder's own test: every line of the table of `rate_class`.

use axum::http::Method;
use platform::rate_limit::RateClass::{Auth, Beacon, Read, Staff, Studio, Upload, Write};
use platform::rate_limit::rate_class;

#[test]
fn every_line_of_the_table() {
    for (method, route, class) in [
        ("POST", "/media", Upload),
        ("GET", "/media", Read),
        ("POST", "/reads", Beacon),
        ("POST", "/presence", Beacon),
        ("PUT", "/me/progress/{storyId}", Beacon),
        ("GET", "/me/progress/{storyId}", Read),
        ("POST", "/auth/login", Auth),
        ("POST", "/auth/logout", Write),
        ("GET", "/auth/session", Read),
        ("POST", "/me/password", Auth),
        ("POST", "/me/2fa/confirm", Auth),
        ("GET", "/me/2fa/status", Read),
        ("DELETE", "/me", Auth),
        ("PATCH", "/me", Write),
        ("POST", "/takedown-requests", Auth),
        ("GET", "/studio/stories", Studio),
        ("POST", "/studio/stories/{id}/import", Studio),
        ("GET", "/mod/queue", Staff),
        ("PUT", "/admin/flags/{key}", Staff),
        ("GET", "/stories", Read),
        ("HEAD", "/stories", Read),
        ("POST", "/stories/{id}/comments", Write),
        ("DELETE", "/comments/{id}", Write),
    ] {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        assert_eq!(rate_class(&method, route), class, "{method} {route}");
    }
}
