//! A per-launch Gemini gateway. The desktop process only receives a local token.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};

pub(super) struct Gateway {
    pub endpoint: String,
    pub token: String,
    active: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.task.abort();
    }
}

struct Upstream {
    client: reqwest::Client,
    endpoint: String,
    key: String,
    token: String,
    model: String,
    active: Arc<AtomicBool>,
    still_bound: Box<dyn Fn() -> bool + Send + Sync>,
}

pub(super) async fn start(
    client: reqwest::Client,
    endpoint: String,
    key: String,
    model: String,
    still_bound: impl Fn() -> bool + Send + Sync + 'static,
) -> Result<Gateway, String> {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| "Could not start the Antigravity App gateway")?;
    let addr = listener
        .local_addr()
        .map_err(|_| "Missing gateway address")?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let active = Arc::new(AtomicBool::new(true));
    let routes = Router::new()
        .fallback(forward)
        .with_state(Arc::new(Upstream {
            client,
            endpoint,
            key,
            token: token.clone(),
            model,
            active: active.clone(),
            still_bound: Box::new(still_bound),
        }));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, routes).await;
    });
    Ok(Gateway {
        endpoint: format!("http://{addr}"),
        token,
        active,
        task,
    })
}

async fn forward(State(upstream): State<Arc<Upstream>>, request: Request) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if token != Some(upstream.token.as_str()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !upstream.active.load(Ordering::Acquire) || !(upstream.still_bound)() {
        upstream.active.store(false, Ordering::Release);
        return StatusCode::FORBIDDEN.into_response();
    }

    let path = request.uri().path();
    let model_path = format!("/v1beta/models/{}", upstream.model);
    if request.method() == Method::GET && path == "/v1beta/models" {
        return Json(serde_json::json!({"models": [{
            "name": format!("models/{}", upstream.model),
            "supportedGenerationMethods": ["generateContent", "countTokens"]
        }]}))
        .into_response();
    }
    if request.method() != Method::POST {
        return StatusCode::NOT_FOUND.into_response();
    }
    let query = match path.strip_prefix(&model_path) {
        Some(":streamGenerateContent") => "?alt=sse",
        Some(":generateContent" | ":countTokens") => "",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };

    let url = format!("{}{path}{query}", upstream.endpoint);
    let response = upstream
        .client
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-goog-api-key", &upstream.key)
        .bearer_auth(&upstream.key)
        .body(reqwest::Body::wrap_stream(
            request.into_body().into_data_stream(),
        ))
        .send()
        .await;
    let Ok(response) = response else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let status = response.status();
    if !status.is_success() {
        return status.into_response();
    }
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let mut result = (status, Body::from_stream(response.bytes_stream())).into_response();
    if let Some(content_type) = content_type {
        result
            .headers_mut()
            .insert(header::CONTENT_TYPE, content_type);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test]
    async fn forwards_only_the_selected_model_with_the_upstream_key() {
        let calls = Arc::new(AtomicUsize::new(0));
        let upstream_calls = calls.clone();
        let upstream = Router::new().fallback(move |req: Request| {
            let upstream_calls = upstream_calls.clone();
            async move {
                upstream_calls.fetch_add(1, Ordering::Relaxed);
                assert_eq!(
                    req.uri().to_string(),
                    "/gemini/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
                );
                assert_eq!(
                    req.headers()[header::AUTHORIZATION],
                    "Bearer fixture-upstream-key"
                );
                assert_eq!(req.headers()["x-goog-api-key"], "fixture-upstream-key");
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    "data: {}\n\n",
                )
            }
        });
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let active_binding = Arc::new(AtomicBool::new(true));
        let check_binding = active_binding.clone();
        let gateway = start(
            client.clone(),
            format!("http://{address}/gemini"),
            "fixture-upstream-key".into(),
            "gemini-2.5-flash".into(),
            move || check_binding.load(Ordering::Acquire),
        )
        .await
        .unwrap();
        let endpoint = format!("{}/v1beta/models", gateway.endpoint);
        let allowed = format!("{endpoint}/gemini-2.5-flash:streamGenerateContent");
        let other = format!("{endpoint}/gemini-2.5-pro:streamGenerateContent");
        assert_eq!(
            client.post(&allowed).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            client
                .post(other)
                .bearer_auth(&gateway.token)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let response = client
            .post(&allowed)
            .bearer_auth(&gateway.token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
        assert_eq!(response.text().await.unwrap(), "data: {}\n\n");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        active_binding.store(false, Ordering::Release);
        let response = client
            .post(allowed)
            .bearer_auth(&gateway.token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        task.abort();
    }
}
