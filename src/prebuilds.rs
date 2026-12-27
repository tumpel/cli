use crate::api::types::{
    PrebuildConfigurationCreate, PrebuildConfigurationPatch, PrebuildConfigurationStatusSet,
    PrebuildPreviewOfRepository, PrebuildPreviewOfRepositorySource, PrebuildPreviewOfSupplied,
    PrebuildPreviewOfSuppliedSource, PrebuildPreviewRequest, PrebuildSettingsPatch, PrebuildState, PrebuildTemplateId,
    PrebuildTemplatePullRequestOpen, PrebuildTemplateVersionNumber, RepositoryUrl,
};
use crate::sessions::{id, parsed};
use crate::{
    answered, print_json, shown, signed_in, PrebuildCommand, PrebuildConfigurationCommand, PrebuildSettingsCommand,
    PrebuildTemplateCommand,
};
use anyhow::{Context, Result};

fn optional<T>(flag: &str, value: Option<&str>) -> Result<Option<T>>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    value.map(|value| parsed(flag, value)).transpose()
}

pub async fn prebuild_configuration(command: PrebuildConfigurationCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/prebuild-configurations", credentials.endpoint);
    match command {
        PrebuildConfigurationCommand::Create {
            repository,
            branch,
            secret_set_id,
            automatic_builds,
            rebuild_on_base_image_change,
        } => {
            let body = PrebuildConfigurationCreate {
                repository: parsed("--repository", &repository)?,
                branch: optional("--branch", branch.as_deref())?,
                secret_set_ids: secret_sets(&secret_set_id)?.into(),
                automatic_builds,
                rebuild_on_base_image_change,
            };
            print_json(&shown(client.prebuild_configurations_create(&body).await, || url)?)
        }
        PrebuildConfigurationCommand::List { repository } => {
            let repository: Option<RepositoryUrl> = optional("--repository", repository.as_deref())?;
            print_json(
                &crate::list_pages::read(&url, async |after| {
                    client
                        .prebuild_configurations_list(after, None, None, repository.as_ref(), None, None)
                        .await
                })
                .await?,
            )
        }
        PrebuildConfigurationCommand::Get {
            prebuild_configuration_id,
        } => {
            let configuration = id("prebuildConfigurationId", &prebuild_configuration_id)?;
            print_json(&shown(
                client.prebuild_configurations_get(&configuration).await,
                || format!("{url}/{prebuild_configuration_id}"),
            )?)
        }
        PrebuildConfigurationCommand::Update {
            prebuild_configuration_id,
            branch,
            secret_set_id,
            no_secret_sets,
            automatic_builds,
            rebuild_on_base_image_change,
        } => {
            let configuration = id("prebuildConfigurationId", &prebuild_configuration_id)?;
            let secret_set_ids = match (no_secret_sets, secret_set_id.is_empty()) {
                (true, _) => Some(Vec::new()),
                (false, true) => None,
                (false, false) => Some(secret_sets(&secret_set_id)?),
            };
            let body = PrebuildConfigurationPatch {
                branch: optional("--branch", branch.as_deref())?,
                secret_set_ids: secret_set_ids.map(Into::into),
                automatic_builds,
                rebuild_on_base_image_change,
            };
            print_json(&shown(
                client.prebuild_configurations_update(&configuration, &body).await,
                || format!("{url}/{prebuild_configuration_id}"),
            )?)
        }
        PrebuildConfigurationCommand::SetStatus {
            prebuild_configuration_id,
            status,
        } => {
            let configuration = id("prebuildConfigurationId", &prebuild_configuration_id)?;
            let body = PrebuildConfigurationStatusSet {
                status: parsed("--status", &status)?,
            };
            print_json(&shown(
                client.prebuild_configurations_set_status(&configuration, &body).await,
                || format!("{url}/{prebuild_configuration_id}/status"),
            )?)
        }
        PrebuildConfigurationCommand::Delete {
            prebuild_configuration_id,
        } => {
            let configuration = id("prebuildConfigurationId", &prebuild_configuration_id)?;
            answered(client.prebuild_configurations_delete(&configuration).await, || {
                format!("{url}/{prebuild_configuration_id}")
            })?;
            eprintln!("deleted prebuild configuration {prebuild_configuration_id}");
            Ok(())
        }
    }
}

fn secret_sets(values: &[String]) -> Result<Vec<crate::api::types::EntityId>> {
    values.iter().map(|value| id("--secret-set-id", value)).collect()
}

pub async fn prebuild_settings(command: PrebuildSettingsCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/prebuild-settings", credentials.endpoint);
    let PrebuildSettingsCommand::Set {
        failure_limit,
        kept_base_images,
        max_secret_sets,
    } = command
    else {
        return print_json(&shown(client.prebuild_settings_operations_get().await, || url)?);
    };
    let body = PrebuildSettingsPatch {
        failure_limit: optional("--failure-limit", failure_limit.as_deref())?,
        kept_base_images: optional("--kept-base-images", kept_base_images.as_deref())?,
        max_secret_sets: optional("--max-secret-sets", max_secret_sets.as_deref())?,
    };
    print_json(&shown(client.prebuild_settings_operations_update(&body).await, || url)?)
}

pub async fn prebuild(command: PrebuildCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        PrebuildCommand::List { repository, state } => {
            let repository: Option<RepositoryUrl> = optional("--repository", repository.as_deref())?;
            let state: Option<PrebuildState> = optional("--state", state.as_deref())?;
            print_json(
                &crate::list_pages::read(&format!("{endpoint}/v1/prebuilds"), async |after| {
                    client
                        .prebuilds_list(after, None, None, repository.as_ref(), None, state.clone())
                        .await
                })
                .await?,
            )
        }
        PrebuildCommand::Get { prebuild_id } => {
            let prebuild = id("prebuildId", &prebuild_id)?;
            print_json(&shown(client.prebuilds_get(&prebuild).await, || {
                format!("{endpoint}/v1/prebuilds/{prebuild_id}")
            })?)
        }
        PrebuildCommand::Failure { prebuild_id } => {
            let prebuild = id("prebuildId", &prebuild_id)?;
            print_json(&shown(client.prebuilds_get_failure(&prebuild).await, || {
                format!("{endpoint}/v1/prebuilds/{prebuild_id}/failure")
            })?)
        }
        PrebuildCommand::Preview {
            repository,
            branch,
            config,
        } => {
            let repository: RepositoryUrl = parsed("--repository", &repository)?;
            let branch = optional("--branch", branch.as_deref())?;
            let body: PrebuildPreviewRequest = match config {
                None => PrebuildPreviewOfRepository {
                    source: PrebuildPreviewOfRepositorySource::RepositoryFile,
                    repository,
                    branch,
                }
                .into(),
                Some(path) => {
                    let text = std::fs::read_to_string(&path)
                        .with_context(|| format!("reading {}, the --config file", path.display()))?;
                    PrebuildPreviewOfSupplied {
                        source: PrebuildPreviewOfSuppliedSource::Supplied,
                        repository,
                        branch,
                        devcontainer: text.parse().map_err(|error| {
                            anyhow::anyhow!("{}, the --config file, is not valid: {error}", path.display())
                        })?,
                    }
                    .into()
                }
            };
            print_json(&shown(client.prebuilds_preview(&body).await, || {
                format!("{endpoint}/v1/prebuilds/preview")
            })?)
        }
    }
}

pub async fn prebuild_template(command: PrebuildTemplateCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        PrebuildTemplateCommand::List => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/prebuild-templates"), async |after| {
                client.prebuild_templates_list(after, None, None, None).await
            })
            .await?,
        ),
        PrebuildTemplateCommand::Get { template, version } => {
            let template_id: PrebuildTemplateId = parsed("--template", &template)?;
            let version_number: PrebuildTemplateVersionNumber = parsed("--version", &version)?;
            print_json(&shown(
                client.prebuild_templates_get(&template_id, &version_number).await,
                || format!("{endpoint}/v1/prebuild-templates/{template}/versions/{version}"),
            )?)
        }
        PrebuildTemplateCommand::OpenPullRequest {
            repository,
            template,
            version,
            branch,
            replace,
        } => {
            let body = PrebuildTemplatePullRequestOpen {
                repository: parsed("--repository", &repository)?,
                prebuild_template_id: parsed("--template", &template)?,
                prebuild_template_version: parsed("--version", &version)?,
                branch: optional("--branch", branch.as_deref())?,
                replace,
            };
            print_json(&shown(
                client.prebuild_templates_open_pull_request(&body).await,
                || format!("{endpoint}/v1/prebuild-templates/pull-request"),
            )?)
        }
    }
}
