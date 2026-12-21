use crate::api::types::{
    ApiKeyValue, ApiKeyValueKind, ConfigSecretSet, EditPersonaFilePatch, EditPersonaFilePatchKind, EntityId, Harness,
    HarnessPinCreate, Host, HostLabel, HostLabels, HostLabelsPatch, HostPatch, HostPlacement, HostUsage,
    InlinePersonaFile, InlinePersonaFileReadSource, InlinePersonaFileSource, PersonaCreate, PersonaFile,
    PersonaFilePatch, PersonaFileWrite, PersonaPatch, PersonaUpdate, PutPersonaFilePatch, PutPersonaFilePatchKind,
    RemovePersonaFilePatch, RemovePersonaFilePatchKind, SecretMemberUpdate, SecretSetCreate, SecretSetPatch,
    SecretSetUpdate, SecretText, SecretValue, SecretVariableValue, SecretVariableValueKind, StoredPersonaFile,
    StoredPersonaFileSource, SubscriptionTokenValue, SubscriptionTokenValueKind, SupervisorUpdateLatestStep,
    SupervisorUpdatePhase,
};
use crate::api::{Client, ClientInfo};
use crate::sessions::{parsed, retention};
use crate::tenant_config;
use crate::{
    answered, print_json, response, shown, signed_in, ApiResponse, HarnessCommand, PersonaCommand, PersonaFields,
    PersonaFileChange, PersonaPatchFields, SecretMemberCommand, SecretSetCommand,
};
use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

pub fn entity_id(raw: &str, what: &str) -> Result<EntityId> {
    raw.to_string()
        .try_into()
        .map_err(|error| anyhow!("{raw:?} is not a {what} id: {error}"))
}

pub(crate) fn read_json<T: DeserializeOwned>(file: &Path, schema: &str) -> Result<T> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    serde_json::from_str(&text).with_context(|| {
        format!(
            "{} is not a {schema}; fix it to match the {schema} schema in typespec",
            file.display()
        )
    })
}

fn connector_ids(raw: &[String]) -> Result<Vec<EntityId>> {
    raw.iter().map(|id| entity_id(id, "connector")).collect()
}

fn harness(raw: &str) -> Result<Harness> {
    raw.parse()
        .map_err(|error| anyhow!("{raw:?} is not a harness; tumpel harness list names them ({error})"))
}

fn secrets_from_env(secret_set: &ConfigSecretSet) -> Result<Vec<SecretValue>> {
    let values = tenant_config::secret_values([secret_set], |name| std::env::var(name).ok())?;
    tenant_config::with_values(secret_set, &values)
}

pub fn stdin_value(text: &str, name: &str) -> Result<SecretText> {
    let value = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    if value.is_empty() {
        bail!("stdin held no value for {name}; pipe it in, such as gh auth token | tumpel secret-set set-member ... --stdin");
    }
    value
        .to_string()
        .try_into()
        .map_err(|error| anyhow!("stdin does not hold a usable value for {name} ({error})"))
}

pub fn read_stdin(stdin: bool, name: &str) -> Result<SecretText> {
    if !stdin {
        bail!("pass --stdin and pipe the value of {name} in; a secret value is never an argument");
    }
    let mut input = std::io::stdin();
    if input.is_terminal() {
        bail!("--stdin reads a piped value and stdin is a terminal; pipe the value of {name} in");
    }
    let mut text = String::new();
    input
        .read_to_string(&mut text)
        .with_context(|| format!("reading the value of {name} from stdin"))?;
    stdin_value(&text, name)
}

async fn persona_file_spec(client: &Client, flag: &str, spec: &str, rerun: &str) -> Result<PersonaFileWrite> {
    let (path, local) = spec
        .split_once('=')
        .ok_or_else(|| anyhow!("{flag} {spec:?} is not <path in the harness home>=<local file>"))?;
    crate::bundle::persona_file(client, parsed(flag, path)?, &PathBuf::from(local), rerun).await
}

async fn persona_files(client: &Client, specs: &[String], rerun: &str) -> Result<Vec<PersonaFileWrite>> {
    let mut files = Vec::with_capacity(specs.len());
    for spec in specs {
        files.push(persona_file_spec(client, "--persona-file", spec, rerun).await?);
    }
    Ok(files)
}

async fn persona_create(
    client: &Client,
    file: Option<PathBuf>,
    fields: Option<PersonaFields>,
) -> Result<PersonaCreate> {
    let Some(fields) = fields else {
        return read_json(&file.unwrap_or_default(), "PersonaCreate");
    };
    Ok(PersonaCreate {
        box_retention: retention(fields.box_retention.as_deref())?,
        box_memory_mib: fields.box_memory_mib,
        box_disk_mib: fields.box_disk_mib,
        max_idle_seconds: fields.max_idle_seconds,
        connector_ids: connector_ids(&fields.connector)?,
        files: persona_files(client, &fields.persona_file, "tumpel persona create").await?,
        harness: harness(&fields.harness)?,
        name: parsed("--name", &fields.name)?,
        secret_set_id: entity_id(&fields.secret_set_id, "secret set")?,
        secret_set_ids: Vec::new(),
        session_lifecycle: crate::LifecycleTimeouts {
            idle_seconds: fields.idle_seconds,
            suspended_seconds: fields.suspended_seconds,
            stopped_seconds: fields.stopped_seconds,
        }
        .given(),
        tool_ids: Vec::new(),
        tumpel_mcp: fields.tumpel_mcp.then_some(true),
    })
}

async fn persona_update(
    client: &Client,
    url: &str,
    id: &EntityId,
    fields: PersonaPatchFields,
    persona_file: Vec<String>,
    no_connectors: bool,
) -> Result<PersonaUpdate> {
    let PersonaPatchFields {
        name,
        secret_set_id,
        connector,
        box_memory_mib,
        box_disk_mib,
        max_idle_seconds,
        box_retention,
        tumpel_mcp,
        timeouts,
    } = fields;
    let current = tenant_config::known_persona(answered(client.personas_get(id).await, || url.to_string())?, url)?;
    let files = if persona_file.is_empty() {
        current
            .files
            .into_iter()
            .map(|held| {
                Ok(match crate::bundle::compatible_file(held, url)? {
                    PersonaFile::InlinePersonaFileRead(held) => InlinePersonaFile {
                        content: held.content,
                        path: held.path,
                        media_type: held.media_type,
                        source: InlinePersonaFileSource::Inline,
                    }
                    .into(),
                    PersonaFile::StoredPersonaFileRead(held) => StoredPersonaFile {
                        digest: held.digest,
                        path: held.path,
                        media_type: held.media_type,
                        size_bytes: held.size_bytes,
                        source: StoredPersonaFileSource::Stored,
                    }
                    .into(),
                    PersonaFile::Unrecognised(_) => return Err(crate::unrecognised_response(url).into()),
                })
            })
            .collect::<Result<_>>()?
    } else {
        persona_files(client, &persona_file, "tumpel persona update").await?
    };
    let connector_ids = if connector.is_empty() && !no_connectors {
        current.connector_ids
    } else {
        connector_ids(&connector)?
    };
    Ok(PersonaUpdate {
        box_retention: Some(
            box_retention.map_or(Ok(current.box_retention), |value| parsed("--box-retention", &value))?,
        ),
        box_memory_mib: box_memory_mib.or(current.box_memory_mib),
        box_disk_mib: box_disk_mib.or(current.box_disk_mib),
        max_idle_seconds,
        connector_ids,
        files,
        name: name.map_or(Ok(current.name), |name| parsed("--name", &name))?,
        secret_set_id: secret_set_id.map(|raw| entity_id(&raw, "secret set")).transpose()?,
        secret_set_ids: Vec::new(),
        session_lifecycle: timeouts.given(),
        tool_ids: Vec::new(),
        tumpel_mcp: Some(tumpel_mcp.unwrap_or(current.tumpel_mcp)),
    })
}

fn persona_patch(fields: PersonaPatchFields) -> Result<PersonaPatch> {
    Ok(PersonaPatch {
        box_disk_mib: fields.box_disk_mib,
        box_memory_mib: fields.box_memory_mib,
        max_idle_seconds: fields.max_idle_seconds,
        box_retention: retention(fields.box_retention.as_deref())?,
        connector_ids: connector_ids(&fields.connector)?,
        name: fields.name.map(|name| parsed("--name", &name)).transpose()?,
        secret_set_id: fields
            .secret_set_id
            .map(|raw| entity_id(&raw, "secret set"))
            .transpose()?,
        secret_set_ids: Vec::new(),
        session_lifecycle: fields.timeouts.given(),
        tool_ids: Vec::new(),
        tumpel_mcp: fields.tumpel_mcp,
    })
}

async fn persona_file_patch(client: &Client, change: PersonaFileChange) -> Result<PersonaFilePatch> {
    let PersonaFileChange {
        put,
        remove,
        edit,
        old_text,
        new_text,
    } = change;
    if let Some(put) = put {
        return Ok(PutPersonaFilePatch {
            file: persona_file_spec(client, "--put", &put, "tumpel persona patch-file").await?,
            kind: PutPersonaFilePatchKind::Put,
        }
        .into());
    }
    if let Some(path) = remove {
        return Ok(RemovePersonaFilePatch {
            kind: RemovePersonaFilePatchKind::Remove,
            path: parsed("--remove", &path)?,
        }
        .into());
    }
    Ok(EditPersonaFilePatch {
        kind: EditPersonaFilePatchKind::Edit,
        new_text: parsed("--new-text", &new_text.unwrap_or_default())?,
        old_text: parsed("--old-text", &old_text.unwrap_or_default())?,
        path: parsed("--edit", &edit.unwrap_or_default())?,
    }
    .into())
}

fn kept_members(secret_set: &ConfigSecretSet) -> Result<Vec<SecretMemberUpdate>> {
    tenant_config::with_kept_values(
        secret_set,
        &tenant_config::secret_values([secret_set], |name| std::env::var(name).ok())?,
    )
}

fn secret_set_patch(file: Option<PathBuf>, name: Option<String>) -> Result<SecretSetPatch> {
    let Some(file) = file else {
        return Ok(SecretSetPatch {
            name: Some(parsed("--name", &name.unwrap_or_default())?),
            secrets: Vec::new(),
        });
    };
    let secret_set: ConfigSecretSet = read_json(&file, "ConfigSecretSet")?;
    Ok(SecretSetPatch {
        name: Some(secret_set.name.clone()),
        secrets: kept_members(&secret_set)?,
    })
}

struct Admission {
    budget_mib: i64,
    percent: i32,
    applies: bool,
}

impl Admission {
    fn new(base_mib: i64, percent: i32, applies: bool) -> Self {
        let budget_mib = if applies {
            base_mib * (100 + i64::from(percent)) / 100
        } else {
            base_mib
        };
        Self {
            budget_mib,
            percent,
            applies,
        }
    }

    fn fitting(&self, held_mib: i64, size_mib: i64) -> i64 {
        (self.budget_mib - held_mib).max(0) / size_mib
    }
}

impl std::fmt::Display for Admission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}% oversubscription", self.percent)?;
        if !self.applies {
            write!(f, "; it applies once the host's supervisor is updated")?;
        }
        Ok(())
    }
}

fn admissions(usage: &HostUsage, memory_percent: i32, disk_percent: i32, negotiated: i32) -> (Admission, Admission) {
    (
        Admission::new(usage.memory_budget_mib, memory_percent, negotiated >= 43),
        Admission::new(usage.disk_budget_mib, disk_percent, negotiated >= 44),
    )
}

fn host_capacity(name: &str, usage: &HostUsage, memory_percent: i32, disk_percent: i32, negotiated: i32) -> String {
    let (memory, disk) = admissions(usage, memory_percent, disk_percent, negotiated);
    format!(
        "{name}: memory {} of {} MiB admission budget held ({} MiB budget, {memory}), about {} more 2 GiB or {} more 4 GiB boxes fit (estimate); disk {} of {} MiB admission budget held ({} MiB budget, {disk}), {} more 32 GiB box disks fit (reservation estimate)",
        usage.memory_held_mib,
        memory.budget_mib,
        usage.memory_budget_mib,
        memory.fitting(usage.memory_held_mib, 2048),
        memory.fitting(usage.memory_held_mib, 4096),
        usage.disk_held_mib,
        disk.budget_mib,
        usage.disk_budget_mib,
        disk.fitting(usage.disk_held_mib, 32768),
    )
}

fn capacity(host: &Host) -> Option<String> {
    match host {
        Host::OnlineHost(host) => Some(host_capacity(
            &host.name,
            &host.usage,
            host.memory_oversubscription_percent,
            host.disk_oversubscription_percent,
            host.negotiated_channel_protocol,
        )),
        Host::DegradedHost(host) => Some(host_capacity(
            &host.name,
            &host.usage,
            host.memory_oversubscription_percent,
            host.disk_oversubscription_percent,
            host.negotiated_channel_protocol,
        )),
        Host::OfflineHost(_) | Host::Unrecognised(_) => None,
    }
}

fn staged_update(host: &Host) -> Option<String> {
    let step = match host {
        Host::OnlineHost(host) => &host.supervisor_update_step,
        Host::DegradedHost(host) => &host.supervisor_update_step,
        Host::OfflineHost(host) => &host.supervisor_update_step,
        Host::Unrecognised(_) => return None,
    };
    let SupervisorUpdateLatestStep::StepReported(reported) = step else {
        return None;
    };
    if reported.step.phase != SupervisorUpdatePhase::Staged {
        return None;
    }
    Some(format!(
        "Update to {} staged, waiting for {} boxes",
        *reported.step.release_version, reported.step.boxes_running
    ))
}

fn paused(host: &Host) -> Option<String> {
    let (name, placement) = match host {
        Host::OnlineHost(host) => (&host.name, &host.placement),
        Host::DegradedHost(host) => (&host.name, &host.placement),
        Host::OfflineHost(host) => (&host.name, &host.placement),
        Host::Unrecognised(_) => return None,
    };
    (*placement == Some(HostPlacement::Paused)).then(|| format!("{name}: paused, takes no new boxes"))
}

pub async fn host_list(client: &Client) -> Result<()> {
    let url = format!("{}/v1/hosts", client.baseurl());
    let listed = crate::list_pages::read(&url, async |after| {
        client.hosts_list(after, None, None, None, None, None, None).await
    })
    .await?;
    let notes: Vec<String> = listed
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| match serde_json::from_value::<Host>(row.clone()) {
            Ok(host) => capacity(&host).into_iter().chain(paused(&host)),
            Err(_) => None.into_iter().chain(None),
        })
        .collect();
    print_json(&listed)?;
    for note in notes {
        eprintln!("{note}");
    }
    Ok(())
}

pub async fn host_patch(
    client: &Client,
    host_id: String,
    name: Option<String>,
    memory_oversubscription_percent: Option<i32>,
    disk_oversubscription_percent: Option<i32>,
    placement: Option<String>,
) -> Result<()> {
    let id = entity_id(&host_id, "host")?;
    let body = HostPatch {
        name: name.map(|name| parsed("--name", &name)).transpose()?,
        memory_oversubscription_percent,
        disk_oversubscription_percent,
        runtime: None,
        placement: placement
            .map(|placement| parsed("--placement", &placement))
            .transpose()?,
    };
    print_json(&shown(client.hosts_patch(&id, &body).await, || {
        format!("{}/v1/hosts/{host_id}", client.baseurl())
    })?)
}

pub async fn host_get(client: &Client, host_id: String) -> Result<()> {
    let id = entity_id(&host_id, "host")?;
    let host = response(client.hosts_get(&id).await, || {
        format!("{}/v1/hosts/{host_id}", client.baseurl())
    })?;
    let notes: Vec<String> = match &host {
        ApiResponse::Answer(host) => capacity(host).into_iter().chain(staged_update(host)).collect(),
        ApiResponse::Refusal(_) | ApiResponse::Unrecognised(..) => Vec::new(),
    };
    print_json(&host.shown()?)?;
    for note in notes {
        eprintln!("{note}");
    }
    Ok(())
}

fn host_labels(labels: Vec<String>) -> Result<Vec<HostLabel>> {
    labels
        .into_iter()
        .map(|label| {
            label
                .clone()
                .try_into()
                .map_err(|error| anyhow!("{label:?} is not a host label: {error}"))
        })
        .collect()
}

pub async fn host_set_labels(host_id: String, labels: Vec<String>) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let id = entity_id(&host_id, "host")?;
    let body = HostLabels {
        labels: host_labels(labels)?,
    };
    print_json(&shown(client.hosts_set_labels(&id, &body).await, || {
        format!("{}/v1/hosts/{host_id}/labels", credentials.endpoint)
    })?)
}

pub async fn host_patch_labels(host_id: String, add: Vec<String>, remove: Vec<String>) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let id = entity_id(&host_id, "host")?;
    let body = HostLabelsPatch {
        add: host_labels(add)?,
        remove: host_labels(remove)?,
    };
    print_json(&shown(client.hosts_patch_labels(&id, &body).await, || {
        format!("{}/v1/hosts/{host_id}/labels", credentials.endpoint)
    })?)
}

pub async fn harnesses(command: HarnessCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        HarnessCommand::List => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/harnesses"), async |after| {
                client.harness_catalog_list(after, None, None, None, None).await
            })
            .await?,
        ),
        HarnessCommand::ListPins => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/harnesses/pins"), async |after| {
                client
                    .harness_catalog_list_pins(after, None, None, None, None, None)
                    .await
            })
            .await?,
        ),
        HarnessCommand::Pin { harness: name, version } => {
            let body = HarnessPinCreate {
                harness: harness(&name)?,
                harness_version: version
                    .clone()
                    .try_into()
                    .map_err(|error| anyhow!("{version:?} is not a harness version: {error}"))?,
            };
            print_json(&shown(client.harness_catalog_pin(&body).await, || {
                format!("{endpoint}/v1/harnesses/pins")
            })?)
        }
        HarnessCommand::Unpin { harness: name } => {
            answered(client.harness_catalog_unpin(harness(&name)?).await, || {
                format!("{endpoint}/v1/harnesses/pins/{name}")
            })?;
            eprintln!("unpinned {name}");
            Ok(())
        }
    }
}

fn format_persona_files(persona: &mut serde_json::Value) {
    let Some(files) = persona.get_mut("files").and_then(serde_json::Value::as_array_mut) else {
        return;
    };
    for file in files {
        let Ok(parsed) = serde_json::from_value::<PersonaFile>(file.clone()) else {
            continue;
        };
        let Some(object) = file.as_object_mut() else {
            continue;
        };
        let (path, content, digest) = match parsed {
            PersonaFile::InlinePersonaFileRead(inline) if inline.source == InlinePersonaFileReadSource::Inline => (
                inline.path.as_str().to_owned(),
                inline.content.as_str().to_owned(),
                inline.digest.as_str().to_owned(),
            ),
            PersonaFile::Unrecognised(raw)
                if raw.get("source").and_then(serde_json::Value::as_str) == Some("Inline") =>
            {
                let (Some(path), Some(content), Some(digest)) = (
                    raw.get("path").and_then(serde_json::Value::as_str),
                    raw.get("content").and_then(serde_json::Value::as_str),
                    raw.get("digest").and_then(serde_json::Value::as_str),
                ) else {
                    continue;
                };
                (path.to_owned(), content.to_owned(), digest.to_owned())
            }
            _ => continue,
        };
        let media_type = object
            .get("mediaType")
            .and_then(serde_json::Value::as_str)
            .map_or_else(|| crate::bundle::media_type_for_path(&path).to_owned(), str::to_owned);
        if let Some(formatted) = crate::bundle::display_inline_content(&content, &media_type, &digest) {
            object.insert("content".to_string(), serde_json::Value::String(formatted));
        }
    }
}

fn print_persona_json(value: &mut serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::Array(personas) => {
            for persona in personas {
                format_persona_files(persona);
            }
        }
        serde_json::Value::Object(_) => format_persona_files(value),
        _ => {}
    }
    print_json(value)
}

fn print_persona_write(mut written: serde_json::Value, sent_timeouts: bool) -> Result<()> {
    print_persona_json(&mut written)?;
    if sent_timeouts && written.get("sessionLifecycle").is_none() {
        bail!("the control plane saved the persona without its timeouts because its version does not support them; ask its operator to update it, then set the timeouts again");
    }
    Ok(())
}

pub async fn personas(command: PersonaCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        PersonaCommand::Create { file, fields } => {
            let body = persona_create(&client, file, fields).await?;
            let written = shown(client.personas_create(&body).await, || {
                format!("{endpoint}/v1/personas")
            })?;
            print_persona_write(written, body.session_lifecycle.is_some())
        }
        PersonaCommand::List => print_persona_json(
            &mut crate::list_pages::read(&format!("{endpoint}/v1/personas"), async |after| {
                client.personas_list(after, None, None, None, None, None).await
            })
            .await?,
        ),
        PersonaCommand::Get { persona_id } => {
            let id = entity_id(&persona_id, "persona")?;
            print_persona_json(&mut shown(client.personas_get(&id).await, || {
                format!("{endpoint}/v1/personas/{persona_id}")
            })?)
        }
        PersonaCommand::Update {
            persona_id,
            file,
            persona_file,
            no_connectors,
            fields,
        } => {
            let id = entity_id(&persona_id, "persona")?;
            let url = format!("{endpoint}/v1/personas/{persona_id}");
            let body = match file {
                Some(file) => read_json(&file, "PersonaUpdate")?,
                None => persona_update(&client, &url, &id, fields, persona_file, no_connectors).await?,
            };
            let written = shown(client.personas_update(&id, &body).await, || url)?;
            print_persona_write(written, body.session_lifecycle.is_some())
        }
        PersonaCommand::Patch { persona_id, fields } => {
            let id = entity_id(&persona_id, "persona")?;
            let body = persona_patch(fields)?;
            let written = shown(client.personas_patch(&id, &body).await, || {
                format!("{endpoint}/v1/personas/{persona_id}")
            })?;
            print_persona_write(written, body.session_lifecycle.is_some())
        }
        PersonaCommand::PatchFile { persona_id, change } => {
            let id = entity_id(&persona_id, "persona")?;
            let body = persona_file_patch(&client, change).await?;
            print_persona_json(&mut shown(client.personas_patch_file(&id, &body).await, || {
                format!("{endpoint}/v1/personas/{persona_id}/file-patches")
            })?)
        }
        PersonaCommand::UploadFile { file } => {
            let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            let (digest, size_bytes) = crate::bundle::upload(&client, &bytes, "tumpel persona upload-file").await?;
            print_json(&serde_json::json!({ "digest": digest, "sizeBytes": size_bytes }))
        }
        PersonaCommand::Delete { persona_id } => {
            let id = entity_id(&persona_id, "persona")?;
            answered(client.personas_delete(&id).await, || {
                format!("{endpoint}/v1/personas/{persona_id}")
            })?;
            eprintln!("deleted persona {persona_id}");
            Ok(())
        }
    }
}

async fn set_member(client: &Client, endpoint: &str, member: SecretMemberCommand) -> Result<()> {
    let (SecretMemberCommand::Variable { target }
    | SecretMemberCommand::ApiKey { target, .. }
    | SecretMemberCommand::SubscriptionToken { target, .. }) = &member;
    let id = entity_id(&target.secret_set_id, "secret set")?;
    let url = format!("{endpoint}/v1/secret-sets/{}/members", target.secret_set_id);
    let name = parsed("--name", &target.name)?;
    let value = read_stdin(target.stdin, &target.name)?;
    let body: SecretValue = match member {
        SecretMemberCommand::Variable { .. } => SecretVariableValue {
            kind: SecretVariableValueKind::Variable,
            name,
            value,
        }
        .into(),
        SecretMemberCommand::ApiKey { provider, .. } => ApiKeyValue {
            kind: ApiKeyValueKind::ApiKey,
            name,
            provider: parsed("--provider", &provider)?,
            value,
        }
        .into(),
        SecretMemberCommand::SubscriptionToken {
            provider, expires_at, ..
        } => SubscriptionTokenValue {
            expires_at: chrono::DateTime::parse_from_rfc3339(&expires_at).map_err(|error| {
                anyhow!("--expires-at {expires_at:?} is not an ISO 8601 date-time with an offset ({error})")
            })?,
            kind: SubscriptionTokenValueKind::SubscriptionToken,
            name,
            provider: parsed("--provider", &provider)?,
            value,
        }
        .into(),
    };
    print_json(&shown(client.secret_sets_set_member(&id, &body).await, || url)?)
}

pub async fn secret_sets(command: SecretSetCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        SecretSetCommand::Create { file, name } => {
            let body = match file {
                Some(file) => {
                    let secret_set: ConfigSecretSet = read_json(&file, "ConfigSecretSet")?;
                    SecretSetCreate {
                        name: secret_set.name.clone(),
                        secrets: secrets_from_env(&secret_set)?,
                    }
                }
                None => SecretSetCreate {
                    name: parsed("--name", &name.unwrap_or_default())?,
                    secrets: Vec::new(),
                },
            };
            print_json(&shown(client.secret_sets_create(&body).await, || {
                format!("{endpoint}/v1/secret-sets")
            })?)
        }
        SecretSetCommand::List => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/secret-sets"), async |after| {
                client.secret_sets_list(after, None, None, None).await
            })
            .await?,
        ),
        SecretSetCommand::Get { secret_set_id } => {
            let id = entity_id(&secret_set_id, "secret set")?;
            print_json(&shown(client.secret_sets_get(&id).await, || {
                format!("{endpoint}/v1/secret-sets/{secret_set_id}")
            })?)
        }
        SecretSetCommand::Update { secret_set_id, file } => {
            let id = entity_id(&secret_set_id, "secret set")?;
            let secret_set: ConfigSecretSet = read_json(&file, "ConfigSecretSet")?;
            let body = SecretSetUpdate {
                name: secret_set.name.clone(),
                secrets: kept_members(&secret_set)?,
            };
            print_json(&shown(client.secret_sets_update(&id, &body).await, || {
                format!("{endpoint}/v1/secret-sets/{secret_set_id}")
            })?)
        }
        SecretSetCommand::Patch {
            secret_set_id,
            file,
            name,
        } => {
            let id = entity_id(&secret_set_id, "secret set")?;
            let body = secret_set_patch(file, name)?;
            print_json(&shown(client.secret_sets_patch(&id, &body).await, || {
                format!("{endpoint}/v1/secret-sets/{secret_set_id}")
            })?)
        }
        SecretSetCommand::SetMember { command: member } => set_member(&client, &endpoint, member).await,
        SecretSetCommand::RemoveMember { secret_set_id, name } => {
            let id = entity_id(&secret_set_id, "secret set")?;
            let member = parsed("name", &name)?;
            print_json(&shown(client.secret_sets_remove_member(&id, &member).await, || {
                format!("{endpoint}/v1/secret-sets/{secret_set_id}/members/{name}")
            })?)
        }
        SecretSetCommand::Delete { secret_set_id } => {
            let id = entity_id(&secret_set_id, "secret set")?;
            answered(client.secret_sets_delete(&id).await, || {
                format!("{endpoint}/v1/secret-sets/{secret_set_id}")
            })?;
            eprintln!("deleted secret set {secret_set_id}");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{admissions, host_capacity, read_json, stdin_value};
    use crate::api::types::{HostUsage, PersonaUpdate};

    #[test]
    fn a_persona_update_file_with_a_mistyped_timeout_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("persona.json");
        let update = r#"{"name": "dev", "connectorIds": [], "files": [], "sessionLifecycle": {"idleSeconds": 30}}"#;
        std::fs::write(&file, update).unwrap();
        assert!(read_json::<PersonaUpdate>(&file, "PersonaUpdate").is_ok());
        std::fs::write(&file, update.replace("idleSeconds", "idelSeconds")).unwrap();
        assert!(read_json::<PersonaUpdate>(&file, "PersonaUpdate").is_err());
    }

    #[test]
    fn admissions_raise_memory_from_channel_43_and_disk_from_channel_44() {
        let usage = HostUsage {
            load_average: 1.0,
            memory_available_mib: 34787,
            memory_budget_mib: 36130,
            memory_held_mib: 34816,
            disk_budget_mib: 380_000,
            disk_held_mib: 360_448,
            suspended_disk_mib: None,
        };
        for (negotiated, memory_budget, disk_budget) in
            [(42, 36130, 380_000), (43, 45162, 380_000), (44, 45162, 760_000)]
        {
            let (memory, disk) = admissions(&usage, 25, 100, negotiated);
            assert_eq!(
                (memory.budget_mib, disk.budget_mib),
                (memory_budget, disk_budget),
                "channel {negotiated}"
            );
        }
    }

    #[test]
    fn host_capacity_labels_box_disks_a_reservation_estimate() {
        let usage = HostUsage {
            load_average: 1.0,
            memory_available_mib: 34787,
            memory_budget_mib: 36130,
            memory_held_mib: 34816,
            disk_budget_mib: 380_000,
            disk_held_mib: 360_448,
            suspended_disk_mib: None,
        };
        assert!(host_capacity("tumpel-host", &usage, 25, 100, 44)
            .ends_with("12 more 32 GiB box disks fit (reservation estimate)"));
    }

    #[test]
    fn stdin_value_drops_one_trailing_newline_and_refuses_an_empty_value() {
        assert_eq!(&*stdin_value("tok\n", "the connector token").unwrap(), "tok");
        assert_eq!(&*stdin_value("tok\r\n", "the connector token").unwrap(), "tok");
        assert!(stdin_value("\n", "the connector token").is_err());
    }
}
