//! Only with the cargo feature `bridge`, for tests: serves the page to a
//! browser on this computer, with the same commands as the window. It has no
//! login, so a release never has it.

use crate::app::A;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

async fn file(Path(path): Path<String>) -> Response {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let path = if path.is_empty() { "index.html".into() } else { path };
    let kind = match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "png" => "image/png",
        _ => "application/octet-stream",
    };
    match std::fs::read(root.join(&path)) {
        Ok(b) if !path.contains("..") => ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-store")], b).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn call(State(app): State<A>, Path(name): Path<String>, Json(args): Json<Value>) -> Response {
    match crate::api::call(&app, &name, &args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response(),
    }
}

pub async fn serve(app: A, port: u16) {
    let routes = Router::new()
        .route("/api/{name}", post(call))
        .route("/", get(|| file(Path(String::new()))))
        .route("/{*path}", get(file))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("the bridge port is free");
    axum::serve(listener, routes).await.expect("the bridge runs");
}
