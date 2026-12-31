//! `koval-panel`: the App Server behind KOVAL's OxiTerm panel (docs/panel.md).

/// The only way the panel writes a log line while it serves: tests read what was written.
macro_rules! log {
    ($($t:tt)*) => {
        $crate::write_log(format!($($t)*))
    };
}

mod api;
mod pages;
mod panel;
mod settings;
mod view;
#[cfg(test)]
mod tests;

koval_client::lang::languages!("pl");

use axum::{extract::State, http::HeaderMap, http::StatusCode, response::IntoResponse, routing::post, Json, Router};
#[cfg(test)]
use panel::Config;
use panel::{Event, Panel};
use std::sync::Arc;

#[cfg(test)]
static LOGGED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn write_log(line: String) {
    #[cfg(test)]
    {
        let mut all = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
        all.push_str(&line);
        all.push('\n');
    }
    eprintln!("{line}");
}

struct App {
    panel: Arc<Panel>,
    token: String,
}

/// Constant-time for equal lengths; the length of the token is not a secret.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y))) == 0
}

async fn events(State(app): State<Arc<App>>, headers: HeaderMap, body: axum::body::Bytes) -> axum::response::Response {
    let given = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    if !same(given.as_bytes(), app.token.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(ev) = serde_json::from_slice::<Event>(&body) else { return StatusCode::BAD_REQUEST.into_response() };
    match app.panel.event(ev).await {
        Some(p) if !p.is_empty() => Json(p).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

fn router(panel: Arc<Panel>, token: String) -> Router {
    Router::new().route("/events", post(events)).with_state(Arc::new(App { panel, token }))
}

async fn serve() -> Result<(), String> {
    let s = settings::read(&|k| std::env::var(k).ok())?;
    let l = tokio::net::TcpListener::bind(&s.listen).await.map_err(|e| format!("cannot listen on {}: {e}", s.listen))?;
    eprintln!("koval-panel: listening on {}", s.listen);
    axum::serve(l, router(Panel::with_key(s.config, s.koval, s.oxiterm, s.key.map(|k| Arc::new(panel::approve::Held(k)) as _)), s.token)).await.map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve"] => serve().await,
        ["--check-config"] => settings::check(),
        ["pages", dir] => pages::write_to(dir.as_ref()).map_err(|e| format!("{dir}: {e}")),
        ["new-key", file] => koval_client::panel_key::PanelKey::make(file.as_ref()).map_err(|e| e.to_string()).map(|(id, public)| println!("{id}\n{}", public.display())),
        _ => Err("usage: koval-panel serve | koval-panel --check-config | koval-panel pages <dir> | koval-panel new-key <file>  (docs/panel.md)".into()),
    };
    match r {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("koval-panel: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
