//! Who may call a route (PL-02, API section 1, SECURITY sections 4 and 5).
//!
//! A handler names what it needs as an argument: [`Session`], [`Verified`], [`Cap`],
//! [`FreshMfa`], [`IfMatch`]. The `Actor` comes from the extensions of the request, where only
//! code of this process can put one. **Without an `Actor` the caller is a guest**: a missing
//! middleware can only refuse, never allow.
//!
//! The refusals always come in this order: guest, capability, confirmed address, 2FA.

use std::future::{Ready, ready};
use std::hint::black_box;
use std::sync::Arc;

use axum::extract::{FromRef, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::middleware::{FromFnLayer, Next, from_fn_with_state};
use axum::response::Response;
use futures::future::BoxFuture;
use kernel::{Actor, AppError, Capability, Ctx, UserId};
use time::Duration;

use crate::http::{api_route, error_response, request_id};
use crate::state::AppState;

/// How long an accepted code counts as fresh.
const FRESH: Duration = Duration::minutes(10);
const CSRF_COOKIE: &[u8] = b"__Host-vc_csrf=";
/// Plain-http local origin (Release 0.9 demo): browsers refuse `__Host-`
/// cookies there, so identity sets this name instead. Https keeps `__Host-`.
const CSRF_COOKIE_LOCAL: &[u8] = b"vc_csrf=";
const CSRF_HEADER: &str = "x-csrf-token";
/// Beacons have no token, because `sendBeacon` cannot send a header. They check the origin
/// on their own.
const WITHOUT_CSRF: [&str; 2] = ["/reads", "/presence"];

/// A logged-in person, with everything that a use case needs.
#[derive(Clone, Debug)]
pub struct SessionActor {
    pub id: UserId,
    pub ctx: Ctx,
}

/// Anyone who is logged in.
#[derive(Clone, Debug)]
pub struct Session(pub SessionActor);

/// Logged in, with a confirmed e-mail address.
#[derive(Clone, Debug)]
pub struct Verified(pub SessionActor);

/// Has the capability `C`, written as `Cap<{ Capability::StoryCreate as u8 }>`. It also asks
/// for a confirmed address and for 2FA where the capability needs them.
#[derive(Clone, Debug)]
pub struct Cap<const C: u8>(pub SessionActor);

/// A code was accepted in this session in the last 10 minutes. It asks for no capability: a
/// route takes it together with [`Cap`], and `Cap` first.
#[derive(Clone, Debug)]
pub struct FreshMfa(pub SessionActor);

/// The version of the caller's copy, from `If-Match`. Take it after the access extractor, so
/// that a stranger learns nothing about versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IfMatch(pub i64);

/// The `ETag` of a version. [`IfMatch`] accepts exactly this form.
#[must_use]
pub fn etag(version: i64) -> HeaderValue {
    HeaderValue::from_str(&format!("\"{version}\"")).expect("a number is a valid header value")
}

fn refused(code: &'static str, status: u16) -> AppError {
    AppError {
        status,
        ..AppError::forbidden(code)
    }
}

fn mfa_required() -> AppError {
    AppError::forbidden("auth.mfa_required")
}

impl SessionActor {
    fn from_parts<S>(parts: &Parts, state: &S) -> Result<Self, AppError>
    where
        AppState: FromRef<S>,
    {
        match parts.extensions.get::<Actor>() {
            Some(actor @ Actor::User { id, .. }) => Ok(Self {
                id: *id,
                ctx: Ctx {
                    actor: actor.clone(),
                    request_id: request_id(&parts.extensions),
                    now: AppState::from_ref(state).clock.now(),
                },
            }),
            Some(Actor::Guest { .. }) | None => Err(refused("auth.required", 401)),
        }
    }

    fn require_verified(&self) -> Result<(), AppError> {
        match self.ctx.actor {
            Actor::User { verified: true, .. } => Ok(()),
            _ => Err(AppError::forbidden("auth.verify_email")),
        }
    }

    /// The time since the last accepted code of this session. A code from the future is no
    /// code.
    fn mfa_age(&self) -> Result<Duration, AppError> {
        let Actor::User {
            mfa_at: Some(at), ..
        } = &self.ctx.actor
        else {
            return Err(mfa_required());
        };
        let age = self.ctx.now.as_offset() - at.as_offset();
        if age.is_negative() {
            return Err(mfa_required());
        }
        Ok(age)
    }

    fn require_capability(&self, capability: Capability) -> Result<(), AppError> {
        self.ctx.actor.require(capability)?;
        if capability.needs_verified() {
            self.require_verified()?;
        }
        if capability.needs_mfa() {
            self.mfa_age()?;
        }
        Ok(())
    }

    fn require_fresh_mfa(&self) -> Result<(), AppError> {
        if self.mfa_age()? > FRESH {
            return Err(mfa_required());
        }
        Ok(())
    }
}

/// The logged-in person as `extractor`, if `rule` accepts them.
fn person_if<S, E>(
    parts: &Parts,
    state: &S,
    rule: impl FnOnce(&SessionActor) -> Result<(), AppError>,
    extractor: impl FnOnce(SessionActor) -> E,
) -> Ready<Result<E, Response>>
where
    AppState: FromRef<S>,
{
    ready(
        SessionActor::from_parts(parts, state)
            .and_then(|person| rule(&person).map(|()| extractor(person)))
            .map_err(|error| answer(&error, parts)),
    )
}

fn answer(error: &AppError, parts: &Parts) -> Response {
    error_response(error, &request_id(&parts.extensions))
}

impl<S: Send + Sync> FromRequestParts<S> for Session
where
    AppState: FromRef<S>,
{
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Response>> {
        person_if(parts, state, |_| Ok(()), Self)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Verified
where
    AppState: FromRef<S>,
{
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Response>> {
        person_if(parts, state, SessionActor::require_verified, Self)
    }
}

impl<const C: u8> Cap<C> {
    /// Looked up when the program is compiled: a number without a capability does not build.
    const CAPABILITY: Capability = Capability::ALL[C as usize];
}

impl<S: Send + Sync, const C: u8> FromRequestParts<S> for Cap<C>
where
    AppState: FromRef<S>,
{
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Response>> {
        let rule = |person: &SessionActor| person.require_capability(Self::CAPABILITY);
        person_if(parts, state, rule, Self)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for FreshMfa
where
    AppState: FromRef<S>,
{
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Response>> {
        person_if(parts, state, SessionActor::require_fresh_mfa, Self)
    }
}

/// The only item of `items`; nothing when there is none or more than one.
fn only<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

/// The version in a header that is exactly one of our own `ETag`s.
fn version_of(value: &HeaderValue) -> Option<i64> {
    let version = value.to_str().ok()?.trim_matches('"').parse().ok()?;
    (etag(version) == value).then_some(version)
}

impl<S: Send + Sync> FromRequestParts<S> for IfMatch {
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Response>> {
        let versions = parts.headers.get_all(header::IF_MATCH);
        let version = match only(versions.iter()).and_then(version_of) {
            Some(version) => Ok(Self(version)),
            None if parts.headers.contains_key(header::IF_MATCH) => {
                Err(refused("request.version_conflict", 412))
            }
            None => Err(refused("request.precondition_required", 428)),
        };
        ready(version.map_err(|error| answer(&error, parts)))
    }
}

type CsrfCheck = fn(State<Arc<str>>, Request, Next) -> BoxFuture<'static, Response>;

/// The layer that [`csrf_layer`] makes.
pub type CsrfLayer = FromFnLayer<CsrfCheck, Arc<str>, (State<Arc<str>>, Request)>;

/// Refuses every request that can change something, unless it comes from our own website:
/// the header `X-CSRF-Token` equals the cookie `__Host-vc_csrf`, and `Origin` is `origin`.
/// The answer is 403 `auth.csrf`, also for a path or a method that does not exist.
///
/// It must lie around the routes below `/api/v1`, inside the layer that finds the session.
pub fn csrf_layer(origin: &str) -> CsrfLayer {
    let origin: Arc<str> = origin.trim_end_matches('/').into();
    from_fn_with_state(origin, check_csrf as CsrfCheck)
}

fn check_csrf(
    State(origin): State<Arc<str>>,
    request: Request,
    next: Next,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        // Plain cookie name only on a plain-http origin; https accepts only
        // the `__Host-` name (a subdomain must not be able to plant it).
        let cookie = if origin.starts_with("https://") {
            CSRF_COOKIE
        } else {
            CSRF_COOKIE_LOCAL
        };
        if request.method().is_safe()
            || is_exempt(&request)
            || (is_from(request.headers(), &origin) && has_token_named(request.headers(), cookie))
        {
            return next.run(request).await;
        }
        let error = AppError::forbidden("auth.csrf");
        error_response(&error, &request_id(request.extensions()))
    })
}

fn is_exempt(request: &Request) -> bool {
    request.method() == Method::POST
        && api_route(request.extensions()).is_some_and(|route| WITHOUT_CSRF.contains(&route))
}

fn is_from(headers: &HeaderMap, origin: &str) -> bool {
    only(headers.get_all(header::ORIGIN).iter()).is_some_and(|value| value == origin)
}

/// Header and cookie have the same token, and it is not empty.
/// The strict `__Host-` name; [`check_csrf`] picks the name by origin scheme.
#[cfg(test)]
fn has_token(headers: &HeaderMap) -> bool {
    has_token_named(headers, CSRF_COOKIE)
}

fn has_token_named(headers: &HeaderMap, name: &[u8]) -> bool {
    let cookies = headers
        .get_all(header::COOKIE)
        .iter()
        .flat_map(|value| value.as_bytes().split(|byte| *byte == b';'))
        .filter_map(|pair| pair.trim_ascii().strip_prefix(name));
    match (only(cookies), only(headers.get_all(CSRF_HEADER).iter())) {
        (Some(cookie), Some(header)) => !cookie.is_empty() && same(cookie, header.as_bytes()),
        _ => false,
    }
}

/// Compares in a time that says nothing about where the difference is.
fn same(a: &[u8], b: &[u8]) -> bool {
    let differences = a.iter().zip(b).fold(0, |all, (x, y)| all | (x ^ y));
    a.len() == b.len() && black_box(differences) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    #[test]
    fn the_number_of_a_capability_is_its_place() {
        const FIRST: u8 = Capability::LibraryManage as u8;
        const LAST: u8 = Capability::OwnerTransfer as u8;
        for (place, capability) in Capability::ALL.iter().enumerate() {
            assert_eq!(*capability as usize, place, "{capability}");
        }
        assert_eq!(Cap::<FIRST>::CAPABILITY, Capability::LibraryManage);
        assert_eq!(Cap::<LAST>::CAPABILITY, Capability::OwnerTransfer);
    }

    #[test]
    fn same_finds_every_difference() {
        assert!(same(b"abc", b"abc"));
        for other in ["", "ab", "abcd", "abd", "bbc", "aBc", "bac", "cba"] {
            assert!(!same(b"abc", other.as_bytes()), "{other}");
        }
        // Two equal differences do not cancel each other out.
        assert!(!same(b"aa", b"bb"));
    }

    fn headers(all: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in all {
            headers.append(*name, HeaderValue::from_bytes(value.as_bytes()).unwrap());
        }
        headers
    }

    /// A header or cookie that is there twice is ambiguous, so it is refused.
    #[test]
    fn nothing_may_be_there_twice() {
        let ours = ("origin", "https://a.example");
        assert!(is_from(&headers(&[ours]), "https://a.example"));
        assert!(!is_from(&headers(&[ours, ours]), "https://a.example"));

        let token = ("x-csrf-token", "t1");
        let cookie = ("cookie", "ten=Lê; __Host-vc_csrf=t1");
        assert!(has_token(&headers(&[token, cookie])));
        // HTTP/2 may send each cookie in a header of its own.
        assert!(has_token(&headers(&[token, ("cookie", "a=1"), cookie])));
        assert!(!has_token(&headers(&[token, token, cookie])));
        assert!(!has_token(&headers(&[token, cookie, cookie])));
        let twice = ("cookie", "__Host-vc_csrf=t1; __Host-vc_csrf=t2");
        assert!(!has_token(&headers(&[token, twice])));
    }

    #[tokio::test]
    async fn two_versions_are_none() {
        for (values, expected) in [
            (&["\"7\""][..], Ok(7)),
            (&[], Err(428)),
            (&["\"7\"", "\"7\""], Err(412)),
        ] {
            let mut request = Request::new(Body::empty());
            for value in values {
                request
                    .headers_mut()
                    .append(header::IF_MATCH, HeaderValue::from_static(value));
            }
            let (mut parts, _) = request.into_parts();
            let got = IfMatch::from_request_parts(&mut parts, &()).await;
            let got = got.map(|v| v.0).map_err(|r| r.status().as_u16());
            assert_eq!(got, expected, "{values:?}");
        }
    }
}
