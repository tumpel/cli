use crate::{print_json, shown, signed_in, ProblemText, SessionLifecycleCommand};
use anyhow::{bail, Result};
use tumpel_api::types::{ProblemCode, SessionLifecycleTimersUpdate};
use tumpel_api::{Client, ClientInfo};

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

pub async fn exported(client: &Client) -> Result<Option<SessionLifecycleTimersUpdate>> {
    let url = format!("{}/v1/session-lifecycle", client.baseurl());
    match crate::response(client.session_lifecycle_get().await, || url)?.recognised()? {
        Ok(timers) => Ok(Some(SessionLifecycleTimersUpdate {
            idle_seconds: timers.idle_seconds,
            stopped_seconds: timers.stopped_seconds,
            suspended_seconds: timers.suspended_seconds,
        })),
        Err(problem) if problem.code == ProblemCode::NotFound => Ok(None),
        Err(problem) => bail!("{}", problem.text()),
    }
}
