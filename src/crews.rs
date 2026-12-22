use crate::api::types::{
    CrewArbiterPicker, CrewArbiterPickerKind, CrewCreate, CrewForemanPicker, CrewForemanPickerKind, CrewMember,
    CrewUpdate,
};
use crate::api::Client;
use crate::resources::read_json;
use crate::sessions::{id, parsed};
use crate::{answered, print_json, shown, signed_in, CrewCommand, CrewFields};
use anyhow::{bail, Result};

pub async fn crew(command: CrewCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    run(&client, &credentials.endpoint, command).await
}

fn member(spec: &str) -> Result<CrewMember> {
    let mut parts = spec.splitn(3, ',');
    let (Some(persona_id), Some(model), Some(description)) = (parts.next(), parts.next(), parts.next()) else {
        bail!("--member {spec:?} is not <personaId>,<model>,<description>, such as <personaId>,claude-sonnet-5-5,Small UI fixes; leave the model empty to run the persona's own, as in <personaId>,,Small UI fixes");
    };
    Ok(CrewMember {
        description: parsed("--member", description)?,
        model: (!model.is_empty()).then(|| parsed("--member", model)).transpose()?,
        persona_id: id("--member", persona_id)?,
    })
}

fn crew_create(fields: CrewFields) -> Result<CrewCreate> {
    let picker = match fields.arbiter_id {
        Some(arbiter_id) => CrewArbiterPicker {
            arbiter_id: id("--arbiter-id", &arbiter_id)?,
            kind: CrewArbiterPickerKind::Arbiter,
        }
        .into(),
        None => CrewForemanPicker {
            kind: CrewForemanPickerKind::Foreman,
        }
        .into(),
    };
    Ok(CrewCreate {
        foreman_persona_id: id("--foreman-persona-id", &fields.foreman_persona_id)?,
        members: fields
            .member
            .iter()
            .map(String::as_str)
            .map(member)
            .collect::<Result<_>>()?,
        name: parsed("--name", &fields.name)?,
        picker,
    })
}

async fn run(client: &Client, endpoint: &str, command: CrewCommand) -> Result<()> {
    let url = format!("{endpoint}/v1/crews");
    match command {
        CrewCommand::Create { file, fields } => {
            let body = match fields {
                None => read_json(&file.unwrap_or_default(), "CrewCreate")?,
                Some(fields) => crew_create(fields)?,
            };
            print_json(&shown(client.crews_create(&body).await, || url)?)
        }
        CrewCommand::List => print_json(
            &crate::list_pages::read(&url, async |after| {
                client.crews_list(after, None, None, None, None).await
            })
            .await?,
        ),
        CrewCommand::Get { crew_id } => {
            let crew = id("crewId", &crew_id)?;
            print_json(&shown(client.crews_get(&crew).await, || format!("{url}/{crew_id}"))?)
        }
        CrewCommand::Update { crew_id, file, fields } => {
            let crew = id("crewId", &crew_id)?;
            let body = match fields {
                None => read_json(&file.unwrap_or_default(), "CrewUpdate")?,
                Some(fields) => {
                    let CrewCreate {
                        foreman_persona_id,
                        members,
                        name,
                        picker,
                    } = crew_create(fields)?;
                    CrewUpdate {
                        foreman_persona_id,
                        members,
                        name,
                        picker,
                    }
                }
            };
            print_json(&shown(client.crews_update(&crew, &body).await, || {
                format!("{url}/{crew_id}")
            })?)
        }
        CrewCommand::Delete { crew_id } => {
            let crew = id("crewId", &crew_id)?;
            answered(client.crews_delete(&crew).await, || format!("{url}/{crew_id}"))?;
            eprintln!("deleted crew {crew_id}");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::run;
    use crate::api::Client;
    use crate::test_support::serve;
    use crate::{CrewCommand, CrewFields};
    use serde_json::{json, Value};

    const CREW_ID: &str = "00000000-0000-4000-8000-000000000001";
    const FOREMAN: &str = "00000000-0000-4000-8000-000000000002";
    const MEMBER: &str = "00000000-0000-4000-8000-000000000003";
    const ARBITER: &str = "00000000-0000-4000-8000-000000000004";

    #[tokio::test]
    async fn crew_update_from_flags_puts_every_member_in_order_and_reads_an_empty_model_as_the_personas_own() {
        let crew = json!({
            "crewId": CREW_ID, "tenantId": CREW_ID, "name": "web", "foremanPersonaId": FOREMAN,
            "members": [{"personaId": MEMBER, "model": "claude-sonnet-5-5", "description": "Small UI fixes, cheap"},
                        {"personaId": MEMBER, "description": "Docs, guides"}],
            "picker": {"kind": "Arbiter", "arbiterId": ARBITER}, "createdAt": 1, "updatedAt": 2
        });
        let body = crew.to_string();
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let (url, task) = serve(vec![answer]).await;

        run(
            &Client::new(&url).unwrap(),
            &url,
            CrewCommand::Update {
                crew_id: CREW_ID.to_string(),
                file: None,
                fields: Some(CrewFields {
                    name: "web".to_string(),
                    foreman_persona_id: FOREMAN.to_string(),
                    member: vec![
                        format!("{MEMBER},claude-sonnet-5-5,Small UI fixes, cheap"),
                        format!("{MEMBER},,Docs, guides"),
                    ],
                    arbiter_id: Some(ARBITER.to_string()),
                }),
            },
        )
        .await
        .unwrap();

        let served = task.await.unwrap();
        let (line, sent) = served[0].split_once(" HTTP/1.1 ").unwrap();
        assert_eq!(line, format!("PUT /v1/crews/{CREW_ID}"));
        assert_eq!(
            serde_json::from_str::<Value>(sent).unwrap(),
            json!({
                "name": "web", "foremanPersonaId": FOREMAN,
                "members": [{"personaId": MEMBER, "model": "claude-sonnet-5-5", "description": "Small UI fixes, cheap"},
                            {"personaId": MEMBER, "description": "Docs, guides"}],
                "picker": {"kind": "Arbiter", "arbiterId": ARBITER}
            })
        );
    }
}
