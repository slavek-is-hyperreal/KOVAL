use axum::{
    response::{Html, IntoResponse, Response},
    http::header,
};

/// Serves the single-page, responsive Web UI directly from static embedded resources.
pub async fn ui_handler() -> impl IntoResponse {
    Html(include_str!("../../static/index.html"))
}

pub async fn probe_js_handler() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../../static/koval-browser-probe.js")
    ).into_response()
}

pub async fn compiler_js_handler() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../../static/bend2-in-browser-compiler.js")
    ).into_response()
}

pub async fn webgpu_js_handler() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../../static/bend2-webgpu-engine.js")
    ).into_response()
}

pub async fn official_kernel_js_handler() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../../static/bend2-official-kernel.js")
    ).into_response()
}
