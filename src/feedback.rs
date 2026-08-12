// Routes feedback to the centralized feedback server
// (https://feedback.collinpfeifer.dev) instead of the local SQLite DB.
// Two-step: mint a single-use token, then POST the feedback.
//
// Used by the MCP `give_feedback` tool, the `redline feedback` CLI command,
// and the async derivation daemon. The local DB's read path (`list_feedback`)
// is kept only for the Tauri app's legacy view — nothing writes it anymore.

use serde::{Deserialize, Serialize};

pub const FEEDBACK_URL: &str = "https://feedback.collinpfeifer.dev";

#[derive(Serialize)]
struct FeedbackBody<'a> {
    source: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    severity: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rating: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<&'a str>,
}

#[derive(Deserialize)]
struct TokenResp {
    token: String,
}

#[derive(Deserialize)]
struct IdResp {
    id: i64,
}

/// POST feedback to the remote server. Returns the new feedback id.
/// Errors propagate (network/parse) — callers decide whether to surface them.
pub async fn submit(
    source: &str,
    message: &str,
    severity: Option<&str>,
    rating: Option<i64>,
    agent_id: Option<&str>,
) -> anyhow::Result<i64> {
    let client = reqwest::Client::new();
    let token = client
        .post(format!("{FEEDBACK_URL}/token"))
        .send()
        .await?
        .json::<TokenResp>()
        .await?
        .token;
    let id = client
        .post(format!("{FEEDBACK_URL}/feedback"))
        .header("x-feedback-token", token)
        .json(&FeedbackBody {
            source,
            message,
            severity,
            rating,
            agent_id,
        })
        .send()
        .await?
        .error_for_status()?
        .json::<IdResp>()
        .await?
        .id;
    Ok(id)
}
