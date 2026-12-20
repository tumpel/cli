use crate::{print_json, shown, signed_in, SessionLifecycleCommand};
use anyhow::Result;
use tumpel_api::types::SessionLifecycleTimersUpdate;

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
    let body = SessionLifecycleTimersUpdate {
        idle_seconds,
        stopped_seconds,
        suspended_seconds,
    };
    print_json(&shown(client.session_lifecycle_set(&body).await, || url)?)
}
