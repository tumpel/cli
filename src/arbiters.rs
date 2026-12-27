use crate::api::types::{
    ArbiterChoice, ArbiterCreate, ArbiterUpdate, Prompt, RulingFollowed, RulingFollowedVerdict, RulingOutcomeWrite,
    RulingOverruled, RulingOverruledVerdict, RulingRequest, RulingVerdict,
};
use crate::api::Client;
use crate::resources::read_json;
use crate::sessions::{id, parsed, resolve_session};
use crate::{answered, print_json, shown, signed_in, ArbiterCommand, ArbiterFields, RulingCommand};
use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;

pub async fn arbiter(command: ArbiterCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    run_arbiter(&client, &credentials.endpoint, command).await
}

pub async fn ruling(command: RulingCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    run_ruling(&client, &credentials.endpoint, command).await
}

fn arbiter_create(fields: &ArbiterFields) -> Result<ArbiterCreate> {
    Ok(ArbiterCreate {
        model: parsed("--model", &fields.model)?,
        name: parsed("--name", &fields.name)?,
        provider: parsed("--provider", &fields.provider)?,
        secret_set_id: id("--secret-set-id", &fields.secret_set_id)?,
    })
}

fn choice(value: &str) -> Result<ArbiterChoice> {
    let (key, description) = value.split_once('=').ok_or_else(|| {
        anyhow!("--choice {value:?} is not <key>=<description>, such as retry=\"The failure is transient\"")
    })?;
    Ok(ArbiterChoice {
        description: parsed("--choice", description)?,
        key: parsed("--choice", key)?,
    })
}

fn state(text: Option<String>, file: Option<PathBuf>) -> Result<Prompt> {
    let Some(file) = file else {
        return parsed("--state", &text.unwrap_or_default());
    };
    let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    parsed("--state-file", &text)
}

fn verdict(overruled_by: Option<String>) -> Result<RulingVerdict> {
    let Some(key) = overruled_by else {
        return Ok(RulingVerdict::Followed(RulingFollowed {
            verdict: RulingFollowedVerdict::Followed,
        }));
    };
    Ok(RulingVerdict::Overruled(RulingOverruled {
        chosen_key: parsed("--overruled-by", &key)?,
        verdict: RulingOverruledVerdict::Overruled,
    }))
}

async fn run_arbiter(client: &Client, endpoint: &str, command: ArbiterCommand) -> Result<()> {
    let url = format!("{endpoint}/v1/arbiters");
    match command {
        ArbiterCommand::Create { file, fields } => {
            let body = match fields {
                Some(fields) => arbiter_create(&fields)?,
                None => read_json(&file.unwrap_or_default(), "ArbiterCreate")?,
            };
            print_json(&shown(client.arbiters_create(&body).await, || url)?)
        }
        ArbiterCommand::List => print_json(
            &crate::list_pages::read(&url, async |after| {
                client.arbiters_list(after, None, None, None, None, None).await
            })
            .await?,
        ),
        ArbiterCommand::Get { arbiter_id } => {
            let arbiter = id("arbiterId", &arbiter_id)?;
            print_json(&shown(client.arbiters_get(&arbiter).await, || {
                format!("{url}/{arbiter_id}")
            })?)
        }
        ArbiterCommand::Update {
            arbiter_id,
            file,
            fields,
        } => {
            let arbiter = id("arbiterId", &arbiter_id)?;
            let body = if let Some(fields) = fields {
                let ArbiterCreate {
                    model,
                    name,
                    provider,
                    secret_set_id,
                } = arbiter_create(&fields)?;
                ArbiterUpdate {
                    model,
                    name,
                    provider,
                    secret_set_id,
                }
            } else {
                read_json(&file.unwrap_or_default(), "ArbiterUpdate")?
            };
            print_json(&shown(client.arbiters_update(&arbiter, &body).await, || {
                format!("{url}/{arbiter_id}")
            })?)
        }
        ArbiterCommand::Delete { arbiter_id } => {
            let arbiter = id("arbiterId", &arbiter_id)?;
            answered(client.arbiters_delete(&arbiter).await, || format!("{url}/{arbiter_id}"))?;
            eprintln!("deleted arbiter {arbiter_id}");
            Ok(())
        }
        ArbiterCommand::Rule {
            arbiter_id,
            file,
            question,
            state: text,
            state_file,
            choice: choices,
        } => {
            let arbiter = id("arbiterId", &arbiter_id)?;
            let body = match file {
                Some(file) => read_json(&file, "RulingRequest")?,
                None => RulingRequest {
                    choices: choices.iter().map(|value| choice(value)).collect::<Result<_>>()?,
                    question: parsed("--question", &question.unwrap_or_default())?,
                    state: state(text, state_file)?,
                },
            };
            print_json(&shown(client.arbiters_rule(&arbiter, &body).await, || {
                format!("{url}/{arbiter_id}/rulings")
            })?)
        }
    }
}

async fn run_ruling(client: &Client, endpoint: &str, command: RulingCommand) -> Result<()> {
    let url = format!("{endpoint}/v1/rulings");
    match command {
        RulingCommand::List {
            arbiter_id,
            session_id,
            after,
            limit,
        } => {
            let arbiter = arbiter_id.map(|value| id("--arbiter-id", &value)).transpose()?;
            let session = match session_id {
                Some(value) => Some(resolve_session(client, endpoint, "--session-id", &value).await?),
                None => None,
            };
            let after = after.map(|value| parsed("--after", &value)).transpose()?;
            let limit = limit.map(crate::api::types::PageLimit::from);
            let fetch = async |after: Option<&crate::api::types::ListCursor>| {
                client
                    .rulings_list(after, arbiter.as_ref(), limit.as_ref(), None, None, session.as_ref())
                    .await
            };
            if after.is_none() && limit.is_none() {
                return print_json(&crate::list_pages::read(&url, fetch).await?);
            }
            let (rows, next_cursor) =
                crate::list_pages::page::<_, crate::api::types::ListCursor>(fetch(after.as_ref()).await, &url, true)?;
            print_json(&rows)?;
            if let Some(cursor) = next_cursor {
                eprintln!("Next cursor {cursor}");
            }
            Ok(())
        }
        RulingCommand::Get { ruling_id } => {
            let ruling = id("rulingId", &ruling_id)?;
            print_json(&shown(client.rulings_get(&ruling).await, || {
                format!("{url}/{ruling_id}")
            })?)
        }
        RulingCommand::Outcome {
            ruling_id,
            file,
            followed: _,
            overruled_by,
            result,
            note,
        } => {
            let ruling = id("rulingId", &ruling_id)?;
            let body = match file {
                Some(file) => read_json(&file, "RulingOutcomeWrite")?,
                None => RulingOutcomeWrite {
                    note: parsed("--note", &note.unwrap_or_default())?,
                    result: parsed("--result", &result.unwrap_or_default())?,
                    verdict: verdict(overruled_by)?,
                },
            };
            print_json(&shown(client.rulings_record_outcome(&ruling, &body).await, || {
                format!("{url}/{ruling_id}/outcome")
            })?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{run_arbiter, run_ruling};
    use crate::api::Client;
    use crate::test_support::serve;
    use crate::{ArbiterCommand, ArbiterFields, RulingCommand};

    const ARBITER_ID: &str = "00000000-0000-4000-8000-000000000001";
    const RULING_ID: &str = "00000000-0000-4000-8000-000000000002";

    fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn ruling() -> String {
        format!(
            r#"{{"rulingId":"{RULING_ID}","tenantId":"{ARBITER_ID}","arbiterId":"{ARBITER_ID}","provider":"OpenRouter","model":"jev-1.14.0","caller":{{"kind":"Person","principalId":"{ARBITER_ID}"}},"question":"Retry?","state":"exit 137","choices":[],"pick":"retry","confidence":0.9,"probabilities":[],"inputTokens":1,"outputTokens":1,"cost":{{"costBasis":"NotReported"}},"latencyMilliseconds":5,"outcome":{{"kind":"Pending"}},"createdAt":1}}"#
        )
    }

    #[tokio::test]
    async fn rule_sends_each_choice_split_at_its_first_equals_sign() {
        let (url, task) = serve(vec![ok(&ruling())]).await;

        run_arbiter(
            &Client::new(&url).unwrap(),
            &url,
            ArbiterCommand::Rule {
                arbiter_id: ARBITER_ID.to_string(),
                file: None,
                question: Some("Retry?".to_string()),
                state: Some("exit 137".to_string()),
                state_file: None,
                choice: vec![
                    "retry=The box ran out of memory, so a=b retry may pass".to_string(),
                    "leave=The failure is in the code".to_string(),
                ],
            },
        )
        .await
        .unwrap();

        assert_eq!(
            task.await.unwrap(),
            vec![format!(
                r#"POST /v1/arbiters/{ARBITER_ID}/rulings HTTP/1.1 {{"choices":[{{"description":"The box ran out of memory, so a=b retry may pass","key":"retry"}},{{"description":"The failure is in the code","key":"leave"}}],"question":"Retry?","state":"exit 137"}}"#
            )]
        );
    }

    #[tokio::test]
    async fn update_replaces_the_arbiter_without_reading_it_first() {
        let arbiter = format!(
            r#"{{"arbiterId":"{ARBITER_ID}","tenantId":"{ARBITER_ID}","name":"judge","provider":"OpenRouter","model":"typesafe/jev-1.14","secretSetId":"{RULING_ID}","createdAt":1,"updatedAt":2}}"#
        );
        let (url, task) = serve(vec![ok(&arbiter)]).await;

        run_arbiter(
            &Client::new(&url).unwrap(),
            &url,
            ArbiterCommand::Update {
                arbiter_id: ARBITER_ID.to_string(),
                file: None,
                fields: Some(ArbiterFields {
                    name: "judge".to_string(),
                    provider: "OpenRouter".to_string(),
                    model: "typesafe/jev-1.14".to_string(),
                    secret_set_id: RULING_ID.to_string(),
                }),
            },
        )
        .await
        .unwrap();

        assert_eq!(
            task.await.unwrap(),
            vec![format!(
                r#"PUT /v1/arbiters/{ARBITER_ID} HTTP/1.1 {{"model":"typesafe/jev-1.14","name":"judge","provider":"OpenRouter","secretSetId":"{RULING_ID}"}}"#
            )]
        );
    }

    #[tokio::test]
    async fn outcome_overruled_by_sends_the_key_taken_instead() {
        let (url, task) = serve(vec![ok(&ruling())]).await;

        run_ruling(
            &Client::new(&url).unwrap(),
            &url,
            RulingCommand::Outcome {
                ruling_id: RULING_ID.to_string(),
                file: None,
                followed: false,
                overruled_by: Some("leave".to_string()),
                result: Some("Succeeded".to_string()),
                note: Some("The code was at fault".to_string()),
            },
        )
        .await
        .unwrap();

        assert_eq!(
            task.await.unwrap(),
            vec![format!(
                r#"PUT /v1/rulings/{RULING_ID}/outcome HTTP/1.1 {{"note":"The code was at fault","result":"Succeeded","verdict":{{"chosenKey":"leave","verdict":"Overruled"}}}}"#
            )]
        );
    }
}
