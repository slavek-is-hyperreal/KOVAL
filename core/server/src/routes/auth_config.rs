use axum::{extract::State, response::IntoResponse, Json};
use crate::rolemap::TokenKind;
use crate::routes::AppState;
use serde::Serialize;

/// The common answer, and what only some providers need.
#[derive(Serialize)]
pub struct AuthConfig {
    #[serde(flatten)]
    pub common: schema::AuthConfigResponse,
    /// `id`: the provider's ID token is the bearer (Google). Not there: the access token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<&'static str>,
}

/// `GET /auth/config`: unauthenticated, public facts a client needs to find
/// the identity provider. No secrets. `mode` is always `oidc`.
pub async fn auth_config_handler(State(state): State<AppState>) -> impl IntoResponse {
    Json(auth_config(&state.auth))
}

pub fn auth_config(auth: &crate::auth::AuthSettings) -> AuthConfig {
    let map = auth.oidc.map();
    // Not in the mapping: `koval login` gets as far as the server's refusal.
    let cli = map.cli_client().unwrap_or("koval-cli").to_string();
    AuthConfig {
        common: schema::AuthConfigResponse {
            schema: 1,
            mode: "oidc".to_string(),
            issuer: Some(map.issuer().to_string()),
            // The audience of an ID token is the program it is made for.
            audience: map.audience().unwrap_or(&cli).to_string(),
            cli_client_id: cli.clone(),
        },
        token: (map.token_kind() == TokenKind::Id).then_some("id"),
    }
}
