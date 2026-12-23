//! Static files of the web app, sent with a strict content policy.

use std::path::Path;

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse as _, Response};
use tower_http::services::ServeDir;

use crate::directory::livekit_http_base;

const HASHED_FILES: &str = "/assets/";

fn content_policy(livekit_url: &str) -> HeaderValue {
    let media = livekit_url.trim().trim_end_matches('/');
    let http = livekit_http_base(media);
    let policy = format!(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; font-src 'self'; \
         img-src 'self' blob:; media-src 'self' blob:; connect-src 'self' {media} {http}; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    HeaderValue::from_str(&policy).unwrap_or(HeaderValue::from_static("default-src 'none'"))
}

pub(super) fn files(dir: &Path, livekit_url: &str) -> Router {
    let policy = content_policy(livekit_url);
    Router::new()
        .fallback_service(ServeDir::new(dir))
        .layer(axum::middleware::from_fn(
            move |method: Method, uri: Uri, request: Request, next: axum::middleware::Next| {
                let policy = policy.clone();
                async move {
                    // A newer app reads 404 on an unknown API route as "not supported here".
                    if method != Method::GET && method != Method::HEAD {
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    let mut response: Response = next.run(request).await;
                    let status = response.status();
                    if !status.is_success() && status != StatusCode::NOT_MODIFIED {
                        return response;
                    }
                    let cache = if uri.path().starts_with(HASHED_FILES) {
                        "public, max-age=31536000, immutable"
                    } else {
                        "no-cache"
                    };
                    let headers = response.headers_mut();
                    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
                    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
                    headers.insert(
                        header::X_CONTENT_TYPE_OPTIONS,
                        HeaderValue::from_static("nosniff"),
                    );
                    headers.insert(
                        header::REFERRER_POLICY,
                        HeaderValue::from_static("no-referrer"),
                    );
                    response
                }
            },
        ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use axum::body::Body;
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    use super::super::router;
    use super::super::test_support::{default_fake_dir, seeded_store, state_with, test_config};
    use super::*;

    struct WebDir(PathBuf);

    impl WebDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("zenha-web-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("assets")).unwrap();
            std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
            std::fs::write(dir.join("assets/app.js"), "1").unwrap();
            Self(dir)
        }
    }

    impl Drop for WebDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn get(web_dir: Option<&WebDir>, uri: &str) -> Response {
        send(web_dir, Request::get(uri).body(Body::empty()).unwrap()).await
    }

    async fn send(web_dir: Option<&WebDir>, request: Request) -> Response {
        let mut config = test_config();
        config.livekit_url = "wss://voice.example.com/".to_owned();
        config.web_dir = web_dir.map(|dir| dir.0.clone());
        let chat = Some(seeded_store(&config.rooms));
        router(state_with(config, default_fake_dir(), chat, Duration::ZERO))
            .oneshot(request)
            .await
            .unwrap()
    }

    fn header_of(response: &Response, name: header::HeaderName) -> &str {
        response.headers()[name].to_str().unwrap()
    }

    #[tokio::test]
    async fn page_is_revalidated_and_only_reaches_this_server() {
        let dir = WebDir::new();
        let response = get(Some(&dir), "/").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(header_of(&response, header::CACHE_CONTROL), "no-cache");
        assert_eq!(
            header_of(&response, header::X_CONTENT_TYPE_OPTIONS),
            "nosniff"
        );
        let policy = header_of(&response, header::CONTENT_SECURITY_POLICY);
        assert!(
            policy
                .contains("connect-src 'self' wss://voice.example.com https://voice.example.com;")
        );
        assert!(policy.contains("script-src 'self' 'wasm-unsafe-eval';"));
        assert_eq!(policy.matches("unsafe").count(), 1);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"<!doctype html>");
    }

    #[tokio::test]
    async fn hashed_files_are_cached_forever_but_missing_ones_are_not() {
        let dir = WebDir::new();
        let found = get(Some(&dir), "/assets/app.js").await;
        assert_eq!(
            header_of(&found, header::CACHE_CONTROL),
            "public, max-age=31536000, immutable"
        );
        let missing = get(Some(&dir), "/assets/old.js").await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(header_of(&missing, header::CACHE_CONTROL), "no-store");
    }

    #[tokio::test]
    async fn an_unchanged_page_keeps_its_cache_rule() {
        let dir = WebDir::new();
        let page = get(Some(&dir), "/").await;
        let request = Request::get("/")
            .header(
                header::IF_MODIFIED_SINCE,
                header_of(&page, header::LAST_MODIFIED),
            )
            .body(Body::empty())
            .unwrap();
        let unchanged = send(Some(&dir), request).await;
        assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(header_of(&unchanged, header::CACHE_CONTROL), "no-cache");
    }

    #[tokio::test]
    async fn unknown_api_routes_are_not_found() {
        let dir = WebDir::new();
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let request = Request::builder()
                .method(method.clone())
                .uri("/account/not-yet")
                .body(Body::empty())
                .unwrap();
            let response = send(Some(&dir), request).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method}");
        }
    }

    #[tokio::test]
    async fn files_outside_the_folder_stay_hidden() {
        let dir = WebDir::new();
        for uri in ["/../Cargo.toml", "/%2e%2e/Cargo.toml", "/..%5cCargo.toml"] {
            assert_eq!(
                get(Some(&dir), uri).await.status(),
                StatusCode::NOT_FOUND,
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn api_routes_win_over_files_and_the_web_app_is_optional() {
        let dir = WebDir::new();
        std::fs::write(dir.0.join("health"), "file").unwrap();
        let health = get(Some(&dir), "/health").await;
        assert_eq!(header_of(&health, header::CACHE_CONTROL), "no-store");
        assert_eq!(get(None, "/").await.status(), StatusCode::NOT_FOUND);
    }
}
