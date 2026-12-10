//! The local provider proxy is used by native CLI clients, which send no Origin.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::sync::LazyLock;
use subtle::ConstantTimeEq;

pub(crate) const HOST: &str = "127.0.0.1";
const TOKEN_PREFIX: &str = "ofox-local-";

/// Rotate at application startup. Keep the credential across an in-process
/// listener restart so the three native clients can reload their configuration.
pub(crate) fn token() -> &'static str {
    static TOKEN: LazyLock<String> = LazyLock::new(|| {
        format!(
            "{TOKEN_PREFIX}{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    });
    TOKEN.as_str()
}

pub(crate) fn is_managed_token(value: &str) -> bool {
    value == "PROXY_MANAGED"
        || value.strip_prefix(TOKEN_PREFIX).is_some_and(|suffix| {
            suffix.len() == 64 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

pub(super) async fn authorize(
    State(port): State<u16>,
    mut request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    if headers.contains_key(header::ORIGIN) || !local_host(headers, port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // The configured provider supplies its own upstream auth.
    for name in ["authorization", "x-api-key", "x-goog-api-key"] {
        request.headers_mut().remove(name);
    }
    next.run(request).await
}

fn local_host(headers: &HeaderMap, port: u16) -> bool {
    let mut hosts = headers.get_all(header::HOST).iter();
    let actual = hosts.next().and_then(|host| host.to_str().ok());
    hosts.next().is_none()
        && actual.is_some_and(|host| {
            host == format!("{HOST}:{port}")
                || host.eq_ignore_ascii_case(&format!("localhost:{port}"))
        })
}

fn authorized(headers: &HeaderMap) -> bool {
    let expected = token().as_bytes();
    let mut found = false;
    for name in ["authorization", "x-api-key", "x-goog-api-key"] {
        let mut values = headers.get_all(name).iter();
        if let Some(value) = values.next() {
            let value = if name == "authorization" {
                let bytes = value.as_bytes();
                let Some((scheme, credential)) = bytes.split_at_checked(7) else {
                    return false;
                };
                if !scheme.eq_ignore_ascii_case(b"Bearer ") {
                    return false;
                }
                credential
            } else {
                value.as_bytes()
            };
            if values.next().is_some() || !bool::from(value.ct_eq(expected)) {
                return false;
            }
            found = true;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeover_recognizes_legacy_and_current_credentials() {
        assert!(is_managed_token("PROXY_MANAGED"));
        assert!(is_managed_token(token()));
        assert!(!is_managed_token("ofox-local-unrelated-provider-key"));
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", "PROXY_MANAGED".parse().unwrap());
        assert!(!authorized(&headers));
        headers.insert("x-api-key", token().parse().unwrap());
        assert!(authorized(&headers));
        headers.append("x-api-key", token().parse().unwrap());
        assert!(!authorized(&headers));
    }
}
