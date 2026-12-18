use axum::{extract::State, response::IntoResponse, Json};
use crate::oidc::AuthMode;
use crate::routes::AppState;

/// `GET /auth/config`: unauthenticated, public facts a client needs to find
/// the identity provider. No secrets; `issuer` is null in legacy mode.
pub async fn auth_config_handler(State(state): State<AppState>) -> impl IntoResponse {
    Json(auth_config(&state.auth))
}

pub fn auth_config(auth: &crate::auth::AuthSettings) -> schema::AuthConfigResponse {
    let mode = match auth.mode {
        AuthMode::Legacy => "legacy",
        AuthMode::Both => "both",
        AuthMode::Oidc => "oidc",
    };
    let cfg = auth.oidc.as_ref().map(|v| v.config());
    schema::AuthConfigResponse {
        schema: 1,
        mode: mode.to_string(),
        issuer: if auth.mode == AuthMode::Legacy { None } else { cfg.map(|c| c.issuer.clone()) },
        audience: cfg.map(|c| c.audience.clone()).unwrap_or_else(|| "koval-api".to_string()),
        cli_client_id: "koval-cli".to_string(),
    }
}
