use crate::api::types::{DeploymentLimitsPatch, LimitsPatch, TenantLimitsProfile, TenantLimitsReset, TenantLimitsSet};
use crate::resources::read_json;
use crate::{print_json, shown, signed_in, DeploymentLimitsCommand, LimitsCommand};
use anyhow::Result;
use serde::de::IgnoredAny;
use std::collections::HashMap;
use std::path::Path;

pub async fn limits(command: LimitsCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/limits", credentials.endpoint);
    let body = match command {
        LimitsCommand::Get => return print_json(&shown(client.limits_get().await, || url)?),
        LimitsCommand::Set { file } => limits_set(&file)?,
        LimitsCommand::Reset => TenantLimitsSet::TenantLimitsReset(TenantLimitsReset { reset: true }),
    };
    print_json(&shown(client.limits_set(&body).await, || url)?)
}

pub async fn deployment_limits(command: DeploymentLimitsCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/deployment-limits", credentials.endpoint);
    let DeploymentLimitsCommand::Set { file } = command else {
        return print_json(&shown(client.deployment_limits_operations_get().await, || url)?);
    };
    let body: DeploymentLimitsPatch = read_json(&file, "DeploymentLimitsPatch")?;
    print_json(&shown(client.deployment_limits_operations_update(&body).await, || url)?)
}

fn limits_set(file: &Path) -> Result<TenantLimitsSet> {
    let keys: HashMap<String, IgnoredAny> = read_json(file, "LimitsPatch")?;
    let names = |known: &[&str]| known.iter().any(|key| keys.contains_key(*key));
    let old_shape = names(&["writesPerMinute", "hostFramesPerMinute"])
        && !names(&["writes", "reads", "webhookDeliveries", "hostFrames"]);
    if old_shape {
        let profile: TenantLimitsProfile = read_json(file, "TenantLimitsProfile")?;
        return Ok(TenantLimitsSet::TenantLimitsProfile(profile));
    }
    let patch: LimitsPatch = read_json(file, "LimitsPatch")?;
    Ok(TenantLimitsSet::LimitsPatch(patch))
}
