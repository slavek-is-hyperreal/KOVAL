use axum::{extract::State, response::IntoResponse, Json};
use crate::routes::AppState;

/// `GET /auth/config`: unauthenticated, public facts a client needs to find
/// the identity provider. No secrets. `mode` is always `oidc`.
pub async fn auth_config_handler(State(state): State<AppState>) -> impl IntoResponse {
    Json(auth_config(&state.auth))
}

pub fn auth_config(auth: &crate::auth::AuthSettings) -> schema::AuthConfigResponse {
    let cfg = auth.oidc.config();
    schema::AuthConfigResponse {
        schema: 1,
        mode: "oidc".to_string(),
        issuer: Some(cfg.issuer.clone()),
        audience: cfg.audience.clone(),
        cli_client_id: cfg.cli_client_id.clone(),
    }
}
