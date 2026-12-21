use crate::api::types::{ProblemCode, SessionLifecycleTimeouts};
use crate::api::{Client, ClientInfo};
use crate::{print_json, shown, signed_in, ProblemText, SessionLifecycleCommand};
use anyhow::{bail, Result};

pub async fn lifecycle(command: SessionLifecycleCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/session-lifecycle", credentials.endpoint);
    let SessionLifecycleCommand::Set(timeouts) = command else {
        return print_json(&shown(client.session_lifecycle_get().await, || url)?);
    };
    print_json(&shown(client.session_lifecycle_set(&timeouts.body()).await, || url)?)
}

pub async fn exported(client: &Client) -> Result<Option<SessionLifecycleTimeouts>> {
    let url = format!("{}/v1/session-lifecycle", client.baseurl());
    match crate::response(client.session_lifecycle_get().await, || url)?.recognised()? {
        Ok(read) => Ok(Some(read.timeouts)),
        Err(problem) if problem.code == ProblemCode::NotFound => Ok(None),
        Err(problem) => bail!("{}", problem.text()),
    }
}
