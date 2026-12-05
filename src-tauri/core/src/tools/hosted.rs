//! Hosted monitors: TekWorks' servers run a check for the member. The app
//! calls with the member's sign-in; the tool page never sees a token, and
//! names nothing of the request but a monitor's id and body.

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{ApiClient, decode};
use crate::error::{AppError, AppResult};

const MAX_BODY: usize = 64 * 1024;
/// Set by the server; a tool may hand back what it was given.
const READ_ONLY: [&str; 3] = ["state", "lastCheckedAt", "lastLatencyMs"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    monitor: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Results {
    id: String,
    from: Option<String>,
    to: Option<String>,
    max_points: Option<u32>,
}

fn params<T: serde::de::DeserializeOwned>(value: Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|e| AppError::invalid(format!("Bad parameters: {e}.")))
}

/// Only a UUID reaches the path.
fn monitor_id(id: &str) -> AppResult<String> {
    uuid::Uuid::try_parse(id)
        .map(|id| id.to_string())
        .map_err(|_| AppError::invalid("A monitor id is a UUID."))
}

fn account(api: &ApiClient) -> AppResult<String> {
    api.account_id()
        .ok_or_else(|| AppError::new("signed_out", "Sign in to use hosted monitors."))
}

async fn request(
    api: &ApiClient,
    method: Method,
    path: &str,
    query: &[(&str, &str)],
    body: Option<&Value>,
) -> AppResult<Value> {
    let account = account(api)?;
    let (status, text) = api.request_as(&account, method, path, query, body).await?;
    let status = StatusCode::from_u16(status).map_err(|e| AppError::internal(e.to_string()))?;
    if status == StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    // A server without the routes does not answer in the API's error shape.
    if status == StatusCode::NOT_FOUND && !text.contains("\"error\"") {
        return Err(AppError::new(
            "unavailable",
            "Hosted monitors are not available yet.",
        ));
    }

    decode(status, &text)
}

/// What `hosted.put` sends, and the id its path names.
fn put_body(input: Value) -> AppResult<(String, Value)> {
    let Put { mut monitor } = params(input)?;
    let id = monitor_id(monitor.get("id").and_then(Value::as_str).unwrap_or(""))?;
    for field in READ_ONLY {
        monitor.remove(field);
    }
    // The server wants the body's id spelt as the path's.
    monitor.insert("id".to_string(), json!(id));
    let body = Value::Object(monitor);
    if body.to_string().len() > MAX_BODY {
        return Err(AppError::invalid("That monitor is too large."));
    }

    Ok((id, body))
}

pub(super) async fn call(api: &ApiClient, method: &str, input: Value) -> AppResult<Value> {
    match method {
        "hosted.list" => request(api, Method::GET, "/hosted-monitors", &[], None).await,
        "hosted.put" => {
            let (id, body) = put_body(input)?;
            let path = format!("/hosted-monitors/{id}");
            request(api, Method::PUT, &path, &[], Some(&body)).await
        }
        "hosted.delete" => {
            let p: Id = params(input)?;
            let path = format!("/hosted-monitors/{}", monitor_id(&p.id)?);
            request(api, Method::DELETE, &path, &[], None).await?;
            Ok(json!({ "ok": true }))
        }
        "hosted.results" => {
            let p: Results = params(input)?;
            let path = format!("/hosted-monitors/{}/results", monitor_id(&p.id)?);
            let max = p.max_points.map(|n| n.clamp(1, 5000).to_string());
            let mut query = Vec::new();
            for (name, value) in [("from", &p.from), ("to", &p.to)] {
                if let Some(value) = value {
                    if crate::data::parse_iso(value).is_none() {
                        return Err(AppError::invalid("Times are ISO-8601."));
                    }
                    query.push((name, value.as_str()));
                }
            }
            if let Some(max) = &max {
                query.push(("maxPoints", max.as_str()));
            }
            request(api, Method::GET, &path, &query, None).await
        }
        _ => Err(AppError::new("not_found", "There is no such function.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_names_the_monitor_as_the_path_does() {
        let (id, body) = put_body(json!({ "monitor": {
            "id": "6F9619FF8B86D011B42D00C04FC964FF", "state": "up", "enabled": false } }))
        .unwrap();
        assert_eq!(id, "6f9619ff-8b86-d011-b42d-00c04fc964ff");
        assert_eq!(body, json!({ "id": id, "enabled": false }));
    }

    #[test]
    fn the_servers_refusals_reach_the_tool() {
        for (status, code) in [(403, "forbidden"), (503, "unavailable"), (403, "limit")] {
            let text = json!({ "error": { "code": code, "message": "No." } }).to_string();
            let status = StatusCode::from_u16(status).unwrap();
            assert_eq!(decode::<Value>(status, &text).unwrap_err().code, code);
        }
    }
}
