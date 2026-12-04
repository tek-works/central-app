//! Stand-in tools to exercise storage, consent and alerts while there are no
//! real ones. Compiled into debug builds only.

use serde_json::json;
use tauri::State;

use tekworks_core::data::{DataType, Declaration, Hub, Severity};
use tekworks_core::error::AppResult;

use crate::state::AppState;

const WEB: &str = "dev-sample";
const LOCAL: &str = "dev-sample-local";

fn declaration(id: &str, name: &str, description: &str, web: bool) -> Declaration {
    let data_type = |id: &str, name: &str, description: &str| DataType {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        syncable: web,
    };

    Declaration {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        declaration_version: 1,
        data_types: vec![
            data_type(
                "latency",
                "Latency",
                "Round-trip time in milliseconds to each host you add, with the host name.",
            ),
            data_type(
                "loss",
                "Lost probes",
                "Percentage of probes with no reply, per host.",
            ),
        ],
        web_alerts: web,
        heartbeat_sec: web.then_some(300),
        sample: true,
    }
}

pub fn register(hub: &Hub) -> AppResult<()> {
    hub.register(declaration(
        WEB,
        "Sample monitor",
        "Development stand-in with web support. It measures nothing real.",
        true,
    ))?;
    hub.register(declaration(
        LOCAL,
        "Sample local tool",
        "Development stand-in that never leaves this computer.",
        false,
    ))
}

/// Write a few made-up readings, and optionally raise an alert.
#[tauri::command]
pub fn dev_sample_run(state: State<'_, AppState>, tool_id: String, alert: bool) -> AppResult<()> {
    let tool = state.hub.tool(&tool_id)?;
    tool.alive(300)?;

    for i in 0..5 {
        tool.put("latency", "example.net", None, json!({ "ms": 20 + i }))?;
    }
    tool.put("loss", "example.net", None, json!({ "percent": 0 }))?;

    if alert {
        tool.alert(
            Severity::Warning,
            "example.net is slow",
            "Latency above 200 ms for 5 minutes.",
        )?;
    }

    Ok(())
}
