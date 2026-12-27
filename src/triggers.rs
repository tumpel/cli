use crate::api::types::{
    AtSchedule, AtScheduleKind, ConnectorTriggerSource, ConnectorTriggerSourceKind, CreateScheduleTriggerSource,
    CreateScheduleTriggerSourceKind, CronSchedule, CronScheduleKind, DraftTriggerTest, DraftTriggerTestKind,
    GitHubTriggerSource, Prompt, StoredTriggerTest, StoredTriggerTestKind, TriggerCondition, TriggerCreate,
    TriggerHandover, TriggerPatch, TriggerTest,
};
use crate::api::Client;
use crate::resources::read_json;
use crate::sessions::{id, parsed, resolve_session};
use crate::{answered, print_json, shown, signed_in, TriggerCommand, TriggerFields};
use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;

fn grouped(wheres: &[String]) -> Result<Vec<(String, Vec<String>)>> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for spec in wheres {
        let (field, value) = spec
            .split_once('=')
            .ok_or_else(|| anyhow!("--where {spec:?} is not <field>=<value>, such as action=closed"))?;
        match groups.iter_mut().find(|(known, _)| known == field) {
            Some((_, values)) => values.push(value.to_string()),
            None => groups.push((field.to_string(), vec![value.to_string()])),
        }
    }
    Ok(groups)
}

fn conditions(wheres: &[String]) -> Result<Vec<TriggerCondition>> {
    grouped(wheres)?
        .into_iter()
        .map(|(field, values)| {
            Ok(TriggerCondition {
                field: parsed("--where", &field)?,
                values: values
                    .iter()
                    .map(|value| parsed("--where", value))
                    .collect::<Result<_>>()?,
            })
        })
        .collect()
}

fn source(kind: &str, event: &str, wheres: &[String]) -> Result<GitHubTriggerSource> {
    Ok(GitHubTriggerSource {
        conditions: conditions(wheres)?,
        event: parsed("--event", event)?,
        kind: parsed("--source", kind)?,
    })
}

fn prompt(text: Option<String>, file: Option<PathBuf>) -> Result<Option<Prompt>> {
    if let Some(file) = file {
        let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
        return Ok(Some(parsed("--prompt-file", &text)?));
    }
    text.map(|text| parsed("--prompt", &text)).transpose()
}

async fn trigger_create(
    client: &Client,
    endpoint: &str,
    file: Option<PathBuf>,
    fields: Option<TriggerFields>,
) -> Result<TriggerCreate> {
    let mut body = match fields {
        None => read_json(&file.unwrap_or_default(), "TriggerCreate")?,
        Some(fields) => {
            let repository = fields
                .repository
                .as_deref()
                .map(|value| parsed("--repository", value))
                .transpose()?;
            let when = match (fields.cron.as_deref(), fields.at.as_deref()) {
                (Some(expression), None) => Some(
                    CronSchedule {
                        expression: parsed("--cron", expression)?,
                        kind: CronScheduleKind::Cron,
                        time_zone: parsed("--time-zone", fields.time_zone.as_deref().unwrap_or("UTC"))?,
                    }
                    .into(),
                ),
                (None, Some(at)) => Some(
                    AtSchedule {
                        at: parsed("--at", at)?,
                        kind: AtScheduleKind::At,
                    }
                    .into(),
                ),
                _ => None,
            };
            TriggerCreate {
                handover: fields
                    .handover_from
                    .as_deref()
                    .map(|from| id("--handover-from", from).map(|session_id| TriggerHandover { session_id }))
                    .transpose()?,
                model: fields
                    .model
                    .as_deref()
                    .map(|value| parsed("--model", value))
                    .transpose()?,
                name: parsed("--name", &fields.name)?,
                persona_id: id("--persona-id", &fields.persona_id)?,
                prompt: prompt(fields.prompt, fields.prompt_file)?
                    .ok_or_else(|| anyhow!("pass --prompt or --prompt-file"))?,
                session_id: fields.session_id.map(|value| id("--session-id", &value)).transpose()?,
                source: match (when, &fields.connector) {
                    (Some(when), _) => CreateScheduleTriggerSource {
                        kind: CreateScheduleTriggerSourceKind::Schedule,
                        repository,
                        when,
                    }
                    .into(),
                    (None, Some(connector)) => ConnectorTriggerSource {
                        conditions: conditions(&fields.condition)?,
                        connector_id: id("--connector", connector)?,
                        event: parsed("--event", fields.event.as_deref().unwrap_or_default())?,
                        kind: ConnectorTriggerSourceKind::Connector,
                        repository,
                    }
                    .into(),
                    (None, None) => source(
                        &fields.source.unwrap_or_default(),
                        fields.event.as_deref().unwrap_or_default(),
                        &fields.condition,
                    )?
                    .into(),
                },
            }
        }
    };
    if let Some(session) = &body.session_id {
        body.session_id = Some(resolve_session(client, endpoint, "--session-id", session).await?);
    }
    if let Some(handover) = &body.handover {
        body.handover = Some(TriggerHandover {
            session_id: resolve_session(client, endpoint, "--handover-from", &handover.session_id).await?,
        });
    }
    Ok(body)
}

pub async fn trigger(command: TriggerCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let url = format!("{}/v1/triggers", credentials.endpoint);
    match command {
        TriggerCommand::List => print_json(
            &crate::list_pages::read(&url, async |after| {
                client.triggers_list(after, None, None, None, None, None, None).await
            })
            .await?,
        ),
        TriggerCommand::Get { trigger_id } => {
            let trigger = id("triggerId", &trigger_id)?;
            print_json(&shown(client.triggers_get(&trigger).await, || {
                format!("{url}/{trigger_id}")
            })?)
        }
        TriggerCommand::Create { file, fields } => {
            let body = trigger_create(&client, &credentials.endpoint, file, fields).await?;
            print_json(&shown(client.triggers_create(&body).await, || url)?)
        }
        TriggerCommand::Update {
            trigger_id,
            file,
            name,
            source: kind,
            event,
            condition,
            persona_id,
            model,
            prompt: text,
            prompt_file,
        } => {
            let trigger = id("triggerId", &trigger_id)?;
            let body = match file {
                Some(file) => read_json(&file, "TriggerPatch")?,
                None => TriggerPatch {
                    model: model.map(|value| parsed("--model", &value)).transpose()?,
                    name: name.map(|value| parsed("--name", &value)).transpose()?,
                    persona_id: persona_id.map(|value| id("--persona-id", &value)).transpose()?,
                    prompt: prompt(text, prompt_file)?,
                    source: kind
                        .zip(event)
                        .map(|(kind, event)| source(&kind, &event, &condition).map(Into::into))
                        .transpose()?,
                },
            };
            print_json(&shown(client.triggers_update(&trigger, &body).await, || {
                format!("{url}/{trigger_id}")
            })?)
        }
        TriggerCommand::Pause { trigger_id } => {
            let trigger = id("triggerId", &trigger_id)?;
            print_json(&shown(client.triggers_pause(&trigger).await, || {
                format!("{url}/{trigger_id}/pause")
            })?)
        }
        TriggerCommand::Resume { trigger_id } => {
            let trigger = id("triggerId", &trigger_id)?;
            print_json(&shown(client.triggers_resume(&trigger).await, || {
                format!("{url}/{trigger_id}/resume")
            })?)
        }
        TriggerCommand::Delete { trigger_id } => {
            let trigger = id("triggerId", &trigger_id)?;
            answered(client.triggers_delete(&trigger).await, || format!("{url}/{trigger_id}"))?;
            eprintln!("deleted trigger {trigger_id}");
            Ok(())
        }
        TriggerCommand::Test {
            trigger_id,
            file,
            fields,
            payload_file,
        } => {
            let payload = read_json(&payload_file, "TriggerPayload")?;
            let body: TriggerTest = match trigger_id {
                Some(trigger_id) => StoredTriggerTest {
                    kind: StoredTriggerTestKind::Stored,
                    payload,
                    trigger_id: id("triggerId", &trigger_id)?,
                }
                .into(),
                None => DraftTriggerTest {
                    kind: DraftTriggerTestKind::Draft,
                    payload,
                    trigger: trigger_create(&client, &credentials.endpoint, file, fields).await?,
                }
                .into(),
            };
            print_json(&shown(client.triggers_test(&body).await, || format!("{url}/test"))?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn a_repeated_field_gathers_its_values_and_other_fields_stay_apart_in_order() {
        let wheres = [
            "action=closed".to_string(),
            "sender.login=jdoe".to_string(),
            "action=reopened".to_string(),
            "label.name=agent:work=now".to_string(),
        ];
        assert_eq!(
            grouped(&wheres).expect("every --where holds an ="),
            vec![
                ("action".to_string(), vec!["closed".to_string(), "reopened".to_string()]),
                ("sender.login".to_string(), vec!["jdoe".to_string()]),
                ("label.name".to_string(), vec!["agent:work=now".to_string()]),
            ]
        );
    }

    #[test]
    fn a_where_without_an_equals_sign_is_refused() {
        assert!(grouped(&["action".to_string()]).is_err());
    }
}
