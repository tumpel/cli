use crate::api::types::{ApiKeyUpdate, ApiKeyUpdateKind, ApiKeyValue, ApiKeyValueKind, ConfigApiKey, ConfigApiKeyKind};
use crate::api::types::{
    ConfigExpiry, ConfigExpiryValue, ConfigHost, ConfigPersona, ConfigPersonaFile, ConfigPersonaWithSecretSetNames,
    ConfigPlan,
};
use crate::api::types::{
    ConfigSecret, ConfigSecretSet, ConfigSecretValue, ConfigSecretVariable, ConfigSecretVariableKind,
    ConfigSubscriptionToken, ConfigSubscriptionTokenKind, ConfigTrigger, Connector, DisplayName,
    EffectiveHarnessVersion, EntityId, EnvironmentVariableName, HarnessPinCreate, Host, HostState, PersonaApi93,
    PersonaFile, PersonaFilePath, PersonaRead, SecretKey, SecretMemberUpdate, SecretName, SecretSet, SecretValue,
    SecretValueSource, SecretVariableUpdate, SecretVariableUpdateKind, SecretVariableValue, SecretVariableValueKind,
    SessionLifecycleTimeouts, Sha256Digest, SubscriptionTokenUpdate, SubscriptionTokenUpdateKind,
    SubscriptionTokenValue, SubscriptionTokenValueKind, TenantConfig, TenantConfigApply, TenantConfigPlanRequest,
    Trigger, TriggerSource,
};
use crate::api::{Client, ClientInfo, TENANT_CONFIG_SCHEMA};
use crate::bundle;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::num::NonZeroU32;
use std::path::Path;

fn held_digest(file: PersonaFile, endpoint: &str) -> Result<Sha256Digest> {
    Ok(match bundle::compatible_file(file, endpoint)? {
        PersonaFile::InlinePersonaFileRead(file) => file.digest,
        PersonaFile::StoredPersonaFileRead(file) => file.digest,
        PersonaFile::Unrecognised(_) => return Err(crate::unrecognised_response(endpoint).into()),
    })
}

pub(crate) fn connector_identity<'a>(connector: &'a Connector, endpoint: &str) -> Result<(&'a str, &'a DisplayName)> {
    Ok(match connector {
        Connector::StaticConnector(connector) => (connector.connector_id.as_str(), &connector.name),
        Connector::OAuthConnector(connector) => (connector.connector_id.as_str(), &connector.name),
        Connector::Unrecognised(_) => return Err(crate::unrecognised_response(endpoint).into()),
    })
}

fn held_path(file: PersonaFile, endpoint: &str) -> Result<PersonaFilePath> {
    Ok(match bundle::compatible_file(file, endpoint)? {
        PersonaFile::InlinePersonaFileRead(file) => file.path,
        PersonaFile::StoredPersonaFileRead(file) => file.path,
        PersonaFile::Unrecognised(_) => return Err(crate::unrecognised_response(endpoint).into()),
    })
}

fn schema() -> Result<Value> {
    serde_json::from_str(TENANT_CONFIG_SCHEMA).context("the built-in TenantConfig schema is not JSON; rebuild tumpel")
}

pub fn schema_errors(document: &Value) -> Result<Vec<String>> {
    let validator = jsonschema::validator_for(&schema()?)
        .map_err(|error| anyhow!("the built-in TenantConfig schema does not compile: {error}"))?;
    Ok(validator
        .iter_errors(document)
        .map(|error| {
            let pointer = error.instance_path().to_string();
            format!(
                "{}: {}",
                if pointer.is_empty() { "/" } else { &pointer },
                error.masked()
            )
        })
        .collect())
}

pub fn parse(file: &Path) -> Result<TenantConfig> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let document: Value = serde_json::from_str(&text).with_context(|| {
        format!(
            "{} is not JSON; fix the syntax at the line and column above",
            file.display()
        )
    })?;
    let errors = schema_errors(&document)?;
    if !errors.is_empty() {
        bail!(
            "{} does not match the TenantConfig schema:\n  {}\nFix each key named above; tumpel config init writes a valid starter file.",
            file.display(),
            errors.join("\n  ")
        );
    }
    let config: TenantConfig = serde_json::from_value(document).with_context(|| {
        format!(
            "{} matches the schema but does not read as a TenantConfig",
            file.display()
        )
    })?;
    if let Some((index, _)) = config.personas.iter().enumerate().find(|(_, persona)| match persona {
        ConfigPersona::Name(persona) => persona.tumpel_mcp.is_none(),
        ConfigPersona::Names(persona) => persona.tumpel_mcp.is_none(),
        ConfigPersona::Unrecognised(_) => false,
    }) {
        bail!(
            "{} leaves out /personas/{index}/tumpelMcp; set it to true or false before planning or applying the config",
            file.display()
        );
    }
    Ok(config)
}

pub struct Live {
    pub personas: Vec<PersonaApi93>,
    pub persona_lifecycles: HashMap<String, SessionLifecycleTimeouts>,
    pub secret_sets: Vec<SecretSet>,
    pub pins: Vec<EffectiveHarnessVersion>,
    pub hosts: Vec<Host>,
    pub connectors: Vec<Connector>,
    pub triggers: Vec<Trigger>,
}

pub async fn personas(client: &Client) -> Result<Vec<PersonaApi93>> {
    Ok(persona_reads(client).await?.0)
}

pub async fn persona_reads(client: &Client) -> Result<(Vec<PersonaApi93>, HashMap<String, SessionLifecycleTimeouts>)> {
    let endpoint = format!("{}/v1/personas", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client.personas_list(after, None, None, None, None, None).await
    })
    .await?;
    let mut personas = Vec::new();
    let mut lifecycles = HashMap::new();
    for row in crate::list_pages::typed::<PersonaRead>(rows, &endpoint)? {
        if let PersonaRead::Variant0(persona) = &row {
            lifecycles.insert(persona.persona_id.to_string(), persona.session_lifecycle.clone());
        }
        personas.push(known_persona(row, &endpoint)?);
    }
    Ok((personas, lifecycles))
}

pub fn known_persona(read: PersonaRead, endpoint: &str) -> Result<PersonaApi93> {
    match read {
        PersonaRead::Variant1(persona) => Ok(persona),
        PersonaRead::Variant0(persona) => Ok(PersonaApi93 {
            box_disk_mib: persona.box_disk_mib,
            box_memory_mib: persona.box_memory_mib,
            box_retention: persona.box_retention,
            connector_ids: persona.connector_ids,
            created_at: persona.created_at,
            files: persona.files,
            harness: persona.harness,
            max_idle_seconds: persona.max_idle_seconds,
            name: persona.name,
            persona_id: persona.persona_id,
            secret_set_id: persona.secret_set_id,
            secret_set_ids: persona.secret_set_ids,
            tenant_id: persona.tenant_id,
            tool_ids: persona.tool_ids,
            tumpel_mcp: persona.tumpel_mcp,
            updated_at: persona.updated_at,
        }),
        PersonaRead::Unrecognised(_) => Err(crate::unrecognised_response(endpoint).into()),
    }
}

pub async fn secret_sets(client: &Client) -> Result<Vec<SecretSet>> {
    let endpoint = format!("{}/v1/secret-sets", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client.secret_sets_list(after, None, None, None).await
    })
    .await?;
    crate::list_pages::typed(rows, &endpoint)
}

pub async fn pins(client: &Client) -> Result<Vec<EffectiveHarnessVersion>> {
    let endpoint = format!("{}/v1/harnesses/pins", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client
            .harness_catalog_list_pins(after, None, None, None, None, None)
            .await
    })
    .await?;
    crate::list_pages::typed(rows, &endpoint)
}

pub async fn hosts(client: &Client) -> Result<Vec<Host>> {
    let endpoint = format!("{}/v1/hosts", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client.hosts_list(after, None, None, None, None, None, None).await
    })
    .await?;
    crate::list_pages::typed(rows, &endpoint)
}

pub async fn host(client: &Client, id: &EntityId) -> Result<Host> {
    crate::answered(client.hosts_get(id).await, || client.baseurl().to_string())
}

pub async fn connectors(client: &Client) -> Result<Vec<Connector>> {
    let endpoint = format!("{}/v1/connectors", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client.connectors_list(after, None, None, None).await
    })
    .await?;
    crate::list_pages::typed(rows, &endpoint)
}

pub async fn trigger_rows(client: &Client) -> Result<Vec<Value>> {
    let endpoint = format!("{}/v1/triggers", client.baseurl());
    let rows = crate::list_pages::read(&endpoint, async |after| {
        client.triggers_list(after, None, None, None, None, None).await
    })
    .await?;
    crate::list_pages::typed(rows, &endpoint)
}

pub fn trigger_id(row: &Value, endpoint: &str) -> Result<EntityId> {
    serde_json::from_value(row["triggerId"].clone()).map_err(|_| crate::unrecognised_response(endpoint).into())
}

pub async fn trigger(client: &Client, row: &Value) -> Result<Trigger> {
    if row.get("prompt").is_some() {
        return serde_json::from_value(row.clone()).map_err(|_| crate::unrecognised_response(client.baseurl()).into());
    }
    let id = trigger_id(row, client.baseurl())?;
    crate::answered(client.triggers_get(&id).await, || {
        format!("{}/v1/triggers/{id}", client.baseurl())
    })
}

pub async fn triggers(client: &Client) -> Result<Vec<Trigger>> {
    let rows = trigger_rows(client).await?;
    let mut triggers = Vec::with_capacity(rows.len());
    for row in &rows {
        triggers.push(trigger(client, row).await?);
    }
    Ok(triggers)
}

pub async fn live(client: &Client) -> Result<Live> {
    let (personas, persona_lifecycles) = persona_reads(client).await?;
    Ok(Live {
        personas,
        persona_lifecycles,
        secret_sets: secret_sets(client).await?,
        pins: pins(client).await?,
        hosts: hosts(client).await?,
        connectors: connectors(client).await?,
        triggers: triggers(client).await?,
    })
}

pub fn expiry_values(config: &TenantConfig, lookup: impl Fn(&str) -> Option<String>) -> Result<Vec<ConfigExpiryValue>> {
    let mut values = BTreeMap::new();
    for secret_set in &config.secret_sets {
        for secret in &secret_set.secrets {
            let ConfigSecret::SubscriptionToken(token) = secret else {
                continue;
            };
            let ConfigExpiry::SecretValueSource(from) = &token.expires_at else {
                continue;
            };
            let name = from.env.as_str();
            let text = lookup(name).filter(|value| !value.is_empty()).ok_or_else(|| {
                anyhow!(
                    "${name} is unset or empty; member {} of secret set {} reads its expiresAt from it, so export the token's expiry as an ISO 8601 date-time with an offset",
                    *token.name,
                    *secret_set.name
                )
            })?;
            let expires_at = chrono::DateTime::parse_from_rfc3339(&text).map_err(|error| {
                anyhow!(
                    "${name} is not an ISO 8601 date-time with an offset ({error}); member {} of secret set {} reads its expiresAt from it",
                    *token.name,
                    *secret_set.name
                )
            })?;
            values.insert(
                name.to_string(),
                ConfigExpiryValue {
                    env: from.env.clone(),
                    expires_at,
                },
            );
        }
    }
    Ok(values.into_values().collect())
}

pub fn source(secret: &ConfigSecret) -> Result<(&SecretName, &SecretValueSource)> {
    Ok(match secret {
        ConfigSecret::SecretVariable(variable) => (&variable.name, &variable.value_from),
        ConfigSecret::ApiKey(key) => (&key.name, &key.value_from),
        ConfigSecret::SubscriptionToken(token) => (&token.name, &token.value_from),
        ConfigSecret::Unrecognised(_) => {
            bail!("the config contains an unrecognised secret; update the CLI and run tumpel config validate")
        }
    })
}

pub fn secret_values<'a>(
    secret_sets: impl IntoIterator<Item = &'a ConfigSecretSet>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    for secret_set in secret_sets {
        for secret in &secret_set.secrets {
            let name = source(secret)?.1.env.as_str();
            if let Some(value) = lookup(name).filter(|value| !value.is_empty()) {
                values.insert(name.to_string(), value);
            }
        }
    }
    Ok(values)
}

fn env_names<'a>(names: impl IntoIterator<Item = &'a String>) -> Result<Vec<EnvironmentVariableName>> {
    names
        .into_iter()
        .map(|env| {
            env.clone()
                .try_into()
                .map_err(|error| anyhow!("{env} is not an environment variable name: {error}"))
        })
        .collect()
}

pub fn with_values(secret_set: &ConfigSecretSet, values: &BTreeMap<String, String>) -> Result<Vec<SecretValue>> {
    secret_set
        .secrets
        .iter()
        .map(|secret| {
            let (member, from) = source(secret)?;
            let value = values
                .get(from.env.as_str())
                .cloned()
                .ok_or_else(|| {
                    anyhow!(
                        "${} is unset or empty; export it with the value of member {}, then run this again",
                        *from.env,
                        **member
                    )
                })?
                .try_into()
                .map_err(|error| {
                    anyhow!(
                        "${} does not hold a usable value for member {} ({error})",
                        *from.env,
                        **member
                    )
                })?;
            Ok(match secret {
                ConfigSecret::Unrecognised(_) => {
                    bail!("the config contains an unrecognised secret; update the CLI and run tumpel config validate")
                }
                ConfigSecret::SecretVariable(variable) => SecretVariableValue {
                    kind: SecretVariableValueKind::Variable,
                    name: variable.name.clone(),
                    value,
                }
                .into(),
                ConfigSecret::ApiKey(key) => ApiKeyValue {
                    kind: ApiKeyValueKind::ApiKey,
                    name: key.name.clone(),
                    provider: key.provider.clone(),
                    value,
                }
                .into(),
                ConfigSecret::SubscriptionToken(token) => SubscriptionTokenValue {
                    expires_at: match &token.expires_at {
                        ConfigExpiry::Unrecognised(_) => bail!(
                            "the config contains an unrecognised expiry; update the CLI and run tumpel config validate"
                        ),
                        ConfigExpiry::DateTime(expires_at) => *expires_at,
                        ConfigExpiry::SecretValueSource(from) => bail!(
                            "the expiresAt of member {} names ${}; give it as an ISO 8601 date-time with an offset",
                            *token.name,
                            *from.env
                        ),
                    },
                    kind: SubscriptionTokenValueKind::SubscriptionToken,
                    name: token.name.clone(),
                    provider: token.provider.clone(),
                    value,
                }
                .into(),
            })
        })
        .collect()
}

pub fn with_kept_values(
    secret_set: &ConfigSecretSet,
    values: &BTreeMap<String, String>,
) -> Result<Vec<SecretMemberUpdate>> {
    secret_set
        .secrets
        .iter()
        .map(|secret| {
            let (member, from) = source(secret)?;
            let value = values
                .get(from.env.as_str())
                .map(|value| {
                    value.clone().try_into().map_err(|error| {
                        anyhow!(
                            "${} does not hold a usable value for member {} ({error})",
                            *from.env,
                            **member
                        )
                    })
                })
                .transpose()?;
            Ok(match secret {
                ConfigSecret::Unrecognised(_) => {
                    bail!("the config contains an unrecognised secret; update the CLI and run tumpel config validate")
                }
                ConfigSecret::SecretVariable(variable) => SecretVariableUpdate {
                    kind: SecretVariableUpdateKind::Variable,
                    name: variable.name.clone(),
                    previous_name: None,
                    value,
                }
                .into(),
                ConfigSecret::ApiKey(key) => ApiKeyUpdate {
                    kind: ApiKeyUpdateKind::ApiKey,
                    name: key.name.clone(),
                    previous_name: None,
                    provider: key.provider.clone(),
                    value,
                }
                .into(),
                ConfigSecret::SubscriptionToken(token) => SubscriptionTokenUpdate {
                    expires_at: match &token.expires_at {
                        ConfigExpiry::Unrecognised(_) => bail!(
                            "the config contains an unrecognised expiry; update the CLI and run tumpel config validate"
                        ),
                        ConfigExpiry::DateTime(expires_at) => *expires_at,
                        ConfigExpiry::SecretValueSource(from) => bail!(
                            "the expiresAt of member {} names ${}; give it as an ISO 8601 date-time with an offset",
                            *token.name,
                            *from.env
                        ),
                    },
                    kind: SubscriptionTokenUpdateKind::SubscriptionToken,
                    name: token.name.clone(),
                    previous_name: None,
                    provider: token.provider.clone(),
                    value,
                }
                .into(),
            })
        })
        .collect()
}

pub fn print_plan(plan: &ConfigPlan) {
    if plan.changes.is_empty() {
        println!("no changes; the tenant matches the file");
        return;
    }
    for change in &plan.changes {
        println!("{}", change.description);
    }
}

pub async fn plan(client: &Client, file: &Path, lookup: impl Fn(&str) -> Option<String>) -> Result<ConfigPlan> {
    let config = parse(file)?;
    let files = bundle::read(file, &config)?;
    let sent = secret_values(&config.secret_sets, &lookup)?;
    let body = TenantConfigPlanRequest {
        expiry_values: expiry_values(&config, &lookup)?,
        files: files.iter().map(bundle::digest).collect::<Result<_>>()?,
        secret_values: env_names(sent.keys())?
            .into_iter()
            .map(|env| SecretValueSource { env })
            .collect(),
        config,
    };
    crate::answered(client.tenant_configs_plan(&body).await, || client.baseurl().to_string())
}

pub async fn apply(client: &Client, file: &Path, lookup: impl Fn(&str) -> Option<String>) -> Result<ConfigPlan> {
    let config = parse(file)?;
    let files = bundle::read(file, &config)?;
    let values = secret_values(&config.secret_sets, &lookup)?;
    let personas = personas(client).await?;
    let held: HashSet<String> = personas
        .into_iter()
        .flat_map(|persona| persona.files)
        .map(|file| held_digest(file, client.baseurl()).map(Into::into))
        .collect::<Result<_>>()?;
    let mut writes = Vec::with_capacity(files.len());
    for local in &files {
        writes.push(bundle::write(client, local, held.contains(local.digest.as_str())).await?);
    }
    let body = TenantConfigApply {
        expiry_values: expiry_values(&config, &lookup)?,
        files: writes,
        secret_values: values
            .into_iter()
            .map(|(env, value)| {
                Ok(ConfigSecretValue {
                    env: env
                        .clone()
                        .try_into()
                        .map_err(|error| anyhow!("{env} is not an environment variable name: {error}"))?,
                    value: value
                        .try_into()
                        .map_err(|error| anyhow!("${env} does not hold a usable secret value ({error})"))?,
                })
            })
            .collect::<Result<_>>()?,
        config,
    };
    crate::answered(client.tenant_configs_apply(&body).await, || {
        client.baseurl().to_string()
    })
}

fn env_name(secret_set: &SecretSet, key: &str) -> Result<EnvironmentVariableName> {
    let raw: String = format!("{}_{key}", *secret_set.name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    let name = if raw.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{raw}")
    } else {
        raw
    };
    name.clone()
        .try_into()
        .map_err(|error| anyhow!("{name:?} is not a usable environment variable name: {error}"))
}

fn starter_member(secret_set: &SecretSet, key: &SecretKey, endpoint: &str) -> Result<ConfigSecret> {
    Ok(match key {
        SecretKey::Unrecognised(_) => return Err(crate::unrecognised_response(endpoint).into()),
        SecretKey::SecretVariableKey(variable) => ConfigSecretVariable {
            kind: ConfigSecretVariableKind::Variable,
            name: variable.name.clone(),
            value_from: SecretValueSource {
                env: env_name(secret_set, &variable.name)?,
            },
        }
        .into(),
        SecretKey::ApiKeyKey(api_key) => ConfigApiKey {
            kind: ConfigApiKeyKind::ApiKey,
            name: api_key.name.clone(),
            provider: api_key.provider.clone(),
            value_from: SecretValueSource {
                env: env_name(secret_set, &api_key.name)?,
            },
        }
        .into(),
        SecretKey::SubscriptionTokenKey(token) => ConfigSubscriptionToken {
            expires_at: token.expires_at.into(),
            kind: ConfigSubscriptionTokenKind::SubscriptionToken,
            name: token.name.clone(),
            provider: token.provider.clone(),
            value_from: SecretValueSource {
                env: env_name(secret_set, &token.name)?,
            },
        }
        .into(),
        SecretKey::CredentialFileKey(file) => bail!(
            "secret set {} holds the login file {}, which a tenant config cannot carry; remove it from the set, apply the config, then sign in again from the dashboard",
            *secret_set.name,
            *file.name
        ),
    })
}

pub fn starter_path(persona: &str, path: &str) -> String {
    let folder: String = persona
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("persona-files/{folder}/{path}")
}

fn starter_triggers(personas: &[PersonaApi93], triggers: &[Trigger], endpoint: &str) -> Result<Vec<ConfigTrigger>> {
    let persona_names: HashMap<&str, &DisplayName> = personas
        .iter()
        .map(|persona| (persona.persona_id.as_str(), &persona.name))
        .collect();
    if triggers
        .iter()
        .any(|trigger| matches!(trigger.source, TriggerSource::Unrecognised(_)))
    {
        return Err(crate::unrecognised_response(endpoint).into());
    }
    if triggers
        .iter()
        .any(|trigger| trigger.session_id.is_none() && !matches!(trigger.source, TriggerSource::GitHubTriggerSource(_)))
    {
        return Ok(Vec::new());
    }
    triggers
        .iter()
        .filter_map(|trigger| {
            if trigger.session_id.is_some() {
                return None;
            }
            let TriggerSource::GitHubTriggerSource(source) = &trigger.source else {
                return None;
            };
            let persona_name = persona_names.get(trigger.persona_id.as_str()).ok_or_else(|| {
                anyhow!(
                    "trigger {} names persona {}, which tumpel persona list does not show; point it at a persona with tumpel trigger update",
                    *trigger.name,
                    *trigger.persona_id
                )
            });
            Some(persona_name.map(|persona_name| ConfigTrigger {
                model: trigger.model.clone(),
                name: trigger.name.clone(),
                persona_name: (*persona_name).clone(),
                prompt: trigger.prompt.clone(),
                source: source.clone().into(),
            }))
        })
        .collect()
}

pub(crate) fn starter_hosts(hosts: &[Host], endpoint: &str) -> Result<Vec<ConfigHost>> {
    hosts
        .iter()
        .filter_map(|host| {
            let (state, host_id, labels) = match host {
                Host::OnlineHost(host) => (&host.state, &host.host_id, &host.labels),
                Host::DegradedHost(host) => (&host.state, &host.host_id, &host.labels),
                Host::OfflineHost(host) => (&host.state, &host.host_id, &host.labels),
                Host::Unrecognised(_) => return Some(Err(crate::unrecognised_response(endpoint).into())),
            };
            (state != &HostState::Revoked).then(|| {
                Ok(ConfigHost {
                    host_id: host_id.clone(),
                    labels: labels.clone(),
                })
            })
        })
        .collect()
}

pub fn starter(live: &Live, endpoint: &str) -> Result<TenantConfig> {
    projected(live, endpoint, true)
}

pub(crate) fn projected_secret_sets(
    secret_sets: &[SecretSet],
    endpoint: &str,
    for_apply: bool,
) -> Result<Vec<ConfigSecretSet>> {
    secret_sets
        .iter()
        .map(|secret_set| {
            Ok(ConfigSecretSet {
                name: secret_set.name.clone(),
                secrets: secret_set
                    .keys
                    .iter()
                    .filter(|key| {
                        for_apply || !matches!(key, SecretKey::CredentialFileKey(_) | SecretKey::Unrecognised(_))
                    })
                    .map(|key| starter_member(secret_set, key, endpoint))
                    .collect::<Result<_>>()?,
            })
        })
        .collect()
}

pub(crate) fn projected_personas(
    personas: &[PersonaApi93],
    lifecycles: &HashMap<String, SessionLifecycleTimeouts>,
    sets: &[SecretSet],
    connectors: &[Connector],
    endpoint: &str,
    for_apply: bool,
    field: Option<&str>,
) -> Result<Vec<ConfigPersona>> {
    let connector_names: HashMap<&str, &DisplayName> = connectors
        .iter()
        .filter(|connector| for_apply || !matches!(connector, Connector::Unrecognised(_)))
        .map(|connector| connector_identity(connector, endpoint))
        .collect::<Result<_>>()?;
    let set_names: HashMap<&str, &SecretSet> = sets.iter().map(|set| (set.secret_set_id.as_str(), set)).collect();
    personas
        .iter()
        .map(|persona| {
            let secret_set_names = persona
                .secret_set_ids
                .iter()
                .filter(|_| matches!(field, None | Some("secretSetNames")))
                .map(|id| {
                    set_names.get(id.as_str()).map(|set| set.name.clone()).ok_or_else(|| {
                        anyhow!(
                            "persona {} names secret set {}, which tumpel secret-set list does not show",
                            *persona.name,
                            **id
                        )
                    })
                })
                .collect::<Result<_>>()?;
            let connector_names = persona
                .connector_ids
                .iter()
                .filter(|_| matches!(field, None | Some("connectorNames")))
                .map(|id| {
                    connector_names
                        .get(id.as_str())
                        .map(|name| (*name).clone())
                        .ok_or_else(|| {
                            anyhow!(
                                "persona {} lists connector {}, which tumpel connector list does not show",
                                *persona.name,
                                **id
                            )
                        })
                })
                .collect::<Result<_>>()?;
            Ok(ConfigPersona::Names(ConfigPersonaWithSecretSetNames {
                box_retention: Some(persona.box_retention.clone()),
                box_memory_mib: persona.box_memory_mib,
                box_disk_mib: persona.box_disk_mib,
                max_idle_seconds: NonZeroU32::new(persona.max_idle_seconds.unwrap_or(0).max(0).unsigned_abs()),
                connector_names,
                files: persona
                    .files
                    .iter()
                    .filter(|_| matches!(field, None | Some("files")))
                    .map(|file| {
                        let path = held_path(file.clone(), endpoint)?;
                        let from = starter_path(&persona.name, &path);
                        Ok(ConfigPersonaFile {
                            from: from
                                .clone()
                                .try_into()
                                .map_err(|error| anyhow!("{from} is not a usable local path: {error}"))?,
                            path,
                        })
                    })
                    .collect::<Result<_>>()?,
                harness: persona.harness.clone(),
                name: persona.name.clone(),
                secret_set_names,
                session_lifecycle: lifecycles.get(persona.persona_id.as_str()).cloned(),
                tumpel_mcp: Some(persona.tumpel_mcp),
            }))
        })
        .collect()
}

pub(crate) fn projected_pins(pins: &[EffectiveHarnessVersion]) -> Vec<HarnessPinCreate> {
    pins.iter()
        .filter(|pin| pin.pinned)
        .map(|pin| HarnessPinCreate {
            harness: pin.harness.clone(),
            harness_version: pin.harness_version.clone(),
        })
        .collect()
}

pub fn projected(live: &Live, endpoint: &str, for_apply: bool) -> Result<TenantConfig> {
    Ok(TenantConfig {
        schema: None,
        arbiters: Vec::new(),
        crews: Vec::new(),
        triggers: if for_apply {
            starter_triggers(&live.personas, &live.triggers, endpoint)?
        } else {
            Vec::new()
        },
        personas: projected_personas(
            &live.personas,
            &live.persona_lifecycles,
            &live.secret_sets,
            &live.connectors,
            endpoint,
            for_apply,
            None,
        )?,
        secret_sets: projected_secret_sets(&live.secret_sets, endpoint, for_apply)?,
        harness_pins: projected_pins(&live.pins),
        hosts: starter_hosts(&live.hosts, endpoint)?,
        session_lifecycle: None,
    })
}

pub fn write_new(file: &Path, config: &TenantConfig) -> Result<()> {
    let text = format!("{}\n", serde_json::to_string_pretty(&serde_json::to_value(config)?)?);
    let mut handle = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .with_context(|| format!("creating {}; pick a path where no file exists yet", file.display()))?;
    handle
        .write_all(text.as_bytes())
        .with_context(|| format!("writing {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::{expiry_values, parse, schema_errors, starter, starter_triggers, Live};
    use crate::api::types::{ConfigExpiry, ConfigSecret};
    use serde_json::json;
    use std::path::PathBuf;

    const EXPIRY_VARIABLE: &str = "TUMPEL_TEST_TOKEN_EXPIRES_AT";

    #[test]
    fn init_names_every_secret_set_of_a_persona() {
        let secret_set = |id: &str, name: &str| {
            serde_json::from_value(json!({
                "secretSetId": id,
                "tenantId": "7d0f0b8e-0000-4000-8000-000000000009",
                "name": name,
                "keys": [],
                "createdAt": 1,
                "updatedAt": 1
            }))
            .expect("a secret set")
        };
        let live = Live {
            personas: vec![serde_json::from_value(json!({
                "personaId": "7d0f0b8e-0000-4000-8000-000000000001",
                "tenantId": "7d0f0b8e-0000-4000-8000-000000000009",
                "name": "reviewer",
                "harness": "ClaudeCode",
                "secretSetId": "7d0f0b8e-0000-4000-8000-000000000002",
                "secretSetIds": ["7d0f0b8e-0000-4000-8000-000000000002", "7d0f0b8e-0000-4000-8000-000000000003"],
                "toolIds": [],
                "boxRetention": "Auto",
                "connectorIds": [],
                "files": [],
                "tumpelMcp": false,
                "createdAt": 1,
                "updatedAt": 1
            }))
            .expect("a persona")],
            secret_sets: vec![
                secret_set("7d0f0b8e-0000-4000-8000-000000000003", "openrouter"),
                secret_set("7d0f0b8e-0000-4000-8000-000000000002", "github"),
            ],
            persona_lifecycles: std::collections::HashMap::new(),
            pins: Vec::new(),
            hosts: Vec::new(),
            connectors: Vec::new(),
            triggers: Vec::new(),
        };

        let written = starter(&live, "https://example.test").expect("every set of the persona is live");
        assert_eq!(
            serde_json::to_value(written.personas).expect("config personas serialize"),
            json!([{
                "name": "reviewer",
                "harness": "ClaudeCode",
                "boxRetention": "Auto",
                "connectorNames": [],
                "files": [],
                "secretSetNames": ["github", "openrouter"],
                "tumpelMcp": false
            }])
        );
    }

    #[test]
    fn init_writes_each_live_trigger_naming_its_persona_by_name() {
        let personas = [serde_json::from_value(json!({
            "personaId": "7d0f0b8e-0000-4000-8000-000000000001",
            "tenantId": "7d0f0b8e-0000-4000-8000-000000000009",
            "name": "reviewer",
            "harness": "ClaudeCode",
            "secretSetId": "7d0f0b8e-0000-4000-8000-000000000002",
            "secretSetIds": ["7d0f0b8e-0000-4000-8000-000000000002"],
            "toolIds": [],
            "boxRetention": "Auto",
            "connectorIds": [],
            "files": [],
            "tumpelMcp": false,
            "createdAt": 1,
            "updatedAt": 1
        }))
        .expect("a persona")];
        let source = json!({
            "kind": "GitHub",
            "event": "status",
            "conditions": [{ "field": "state", "values": ["pending"] }]
        });
        let trigger = |persona_id: &str, source: serde_json::Value| {
            serde_json::from_value(json!({
                "triggerId": "7d0f0b8e-0000-4000-8000-000000000003",
                "tenantId": "7d0f0b8e-0000-4000-8000-000000000009",
                "name": "agent-review",
                "source": source,
                "personaId": persona_id,
                "model": "claude-opus-5-5",
                "prompt": "Review {{target_url}}.",
                "principalId": "7d0f0b8e-0000-4000-8000-000000000004",
                "createdAt": 1,
                "updatedAt": 1
            }))
            .expect("a trigger")
        };

        let written = starter_triggers(
            &personas,
            &[trigger("7d0f0b8e-0000-4000-8000-000000000001", source.clone())],
            "https://example.test",
        )
        .expect("the trigger's persona is live");
        assert_eq!(
            serde_json::to_value(written).expect("config triggers serialize"),
            json!([{
                "name": "agent-review",
                "source": source,
                "personaName": "reviewer",
                "model": "claude-opus-5-5",
                "prompt": "Review {{target_url}}."
            }])
        );
        assert!(starter_triggers(
            &personas,
            &[trigger("7d0f0b8e-0000-4000-8000-000000000005", source.clone())],
            "https://example.test"
        )
        .is_err());
        let mut targeted = trigger("7d0f0b8e-0000-4000-8000-000000000001", source.clone());
        targeted.session_id = Some("7d0f0b8e-0000-4000-8000-000000000007".parse().expect("a session id"));
        let written = starter_triggers(
            &personas,
            &[
                trigger("7d0f0b8e-0000-4000-8000-000000000001", source.clone()),
                targeted,
            ],
            "https://example.test",
        )
        .expect("a targeted trigger is skipped on its own");
        assert_eq!(
            serde_json::to_value(written).expect("config triggers serialize"),
            json!([{
                "name": "agent-review",
                "source": source,
                "personaName": "reviewer",
                "model": "claude-opus-5-5",
                "prompt": "Review {{target_url}}."
            }])
        );
        let schedule = json!({"kind": "Schedule", "repository": "https://github.com/example/project",
                               "when": {"expression": "0 7 * * *", "kind": "Cron", "timeZone": "UTC"},
                               "state": {"kind": "Armed", "nextRunAt": "2026-12-10T06:00:00Z"},
                               "lastRun": {"kind": "Never"}});
        let written = starter_triggers(
            &personas,
            &[
                trigger("7d0f0b8e-0000-4000-8000-000000000001", source),
                trigger("7d0f0b8e-0000-4000-8000-000000000001", schedule),
            ],
            "https://example.test",
        )
        .expect("the tenant's triggers stay as they are");
        assert_eq!(
            serde_json::to_value(written).expect("config triggers serialize"),
            json!([])
        );
    }

    fn config_with_expiry_from_env(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("tumpel-{}-{name}.json", std::process::id()));
        let document = json!({
            "$schema": "https://example.test/TenantConfig.json",
            "personas": [],
            "secretSets": [{
                "name": "prod",
                "secrets": [{
                    "kind": "SubscriptionToken", "name": "ANTHROPIC_API_KEY", "provider": "Anthropic",
                    "expiresAt": { "env": EXPIRY_VARIABLE }, "valueFrom": { "env": "ANTHROPIC_API_KEY" },
                }],
            }],
            "harnessPins": [],
            "hosts": [],
        });
        std::fs::write(&file, document.to_string()).expect("the test config is written");
        file
    }

    fn expiry(config: &crate::api::types::TenantConfig) -> &ConfigExpiry {
        let ConfigSecret::SubscriptionToken(token) = &config.secret_sets[0].secrets[0] else {
            panic!("the first secret is not a subscription token");
        };
        &token.expires_at
    }

    #[test]
    fn validate_reads_an_expiry_variable_name_without_its_value() {
        let file = config_with_expiry_from_env("validate");
        let config = parse(&file).expect("the file matches the schema");
        assert!(
            matches!(expiry(&config), ConfigExpiry::SecretValueSource(from) if from.env.as_str() == EXPIRY_VARIABLE)
        );
    }

    #[test]
    fn validate_refuses_a_persona_without_a_tumpel_mcp_choice() {
        let file = std::env::temp_dir().join(format!("tumpel-{}-missing-tumpel-mcp.json", std::process::id()));
        let document = json!({
            "$schema": "https://example.test/TenantConfig.json",
            "personas": [{
                "name": "reviewer", "harness": "ClaudeCode", "secretSetName": "prod",
                "connectorNames": [], "files": [],
            }],
            "secretSets": [{ "name": "prod", "secrets": [] }],
            "harnessPins": [],
            "hosts": [],
        });
        std::fs::write(&file, document.to_string()).expect("the test config is written");
        let error = parse(&file).expect_err("tumpelMcp is absent");
        assert!(error.to_string().contains("/personas/0/tumpelMcp"), "{error}");
    }

    #[test]
    fn plan_fails_naming_an_unset_expiry_variable() {
        let file = config_with_expiry_from_env("plan");
        let config = parse(&file).expect("the file matches the schema");
        let error = expiry_values(&config, |_| None).expect_err("the expiry variable is unset");
        assert!(error.to_string().contains(EXPIRY_VARIABLE), "{error}");
    }

    #[test]
    fn apply_resolves_a_set_expiry_variable() {
        let file = config_with_expiry_from_env("apply");
        let config = parse(&file).expect("the file matches the schema");
        let values = expiry_values(&config, |name| {
            (name == EXPIRY_VARIABLE).then(|| "2026-12-01T00:00:00+01:00".to_string())
        })
        .expect("the expiry variable is set");
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].env.as_str(), EXPIRY_VARIABLE);
        assert_eq!(values[0].expires_at.to_rfc3339(), "2026-12-01T00:00:00+01:00");
    }

    #[test]
    fn an_unknown_key_fails_validation_at_its_object() {
        let document = json!({
            "personas": [], "secretSets": [], "harnessPins": [], "hosts": [{"hostId": "7d0f0b8e-0000-4000-8000-000000000001", "labels": [], "colour": "red"}],
            "sessionLifecyle": {"idleSeconds": 60},
        });
        let errors = schema_errors(&document).expect("the schema compiles");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors.iter().any(|error| error.starts_with("/: ")), "{errors:#?}");
        assert!(
            errors.iter().any(|error| error.starts_with("/hosts/0: ")),
            "{errors:#?}"
        );
    }

    #[test]
    fn a_secret_value_where_its_variable_name_belongs_fails_with_every_pointer_and_without_the_value() {
        let document = json!({
            "$schema": "https://example.test/TenantConfig.json",
            "personas": [{
                "name": "", "harness": "ClaudeCode", "secretSetName": "prod", "connectorNames": [], "files": [],
            }],
            "secretSets": [{
                "name": "prod",
                "secrets": [{ "kind": "ApiKey", "name": "ANTHROPIC_API_KEY", "provider": "Anthropic", "value": "sk-ant-secret", "valueFrom": { "env": "sk-ant-secret" } }],
            }],
            "harnessPins": [],
        });
        let errors = schema_errors(&document).expect("the schema compiles");
        assert_eq!(errors.len(), 3, "{errors:#?}");
        for pointer in ["/: ", "/personas/0: ", "/secretSets/0/secrets/0: "] {
            assert!(
                errors.iter().any(|error| error.starts_with(pointer)),
                "no error at {pointer} in {errors:#?}"
            );
        }
        assert!(errors.iter().any(|error| error.contains("hosts")), "{errors:#?}");
        assert!(
            errors.iter().all(|error| !error.contains("sk-ant-secret")),
            "{errors:#?}"
        );
    }
}
