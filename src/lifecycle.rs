use crate::{print_json, shown, signed_in, SessionLifecycleCommand};
use anyhow::Result;
use serde_json::json;

pub async fn lifecycle(command: SessionLifecycleCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/session-lifecycle", credentials.endpoint);
    let SessionLifecycleCommand::Set {
        idle_seconds,
        suspended_seconds,
        stopped_seconds,
    } = command
    else {
        return print_json(&shown(client.session_lifecycle_get().await, || url)?);
    };
    let body = serde_json::from_value(json!({
        "idleSeconds": idle_seconds,
        "suspendedSeconds": suspended_seconds,
        "stoppedSeconds": stopped_seconds,
    }))?;
    print_json(&shown(client.session_lifecycle_set(&body).await, || url)?)
}
