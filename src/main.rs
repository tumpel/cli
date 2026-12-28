mod api;
mod arbiters;
mod bundle;
mod claude_setups;
mod config;
mod config_path;
mod connections;
mod connectors;
mod crews;
mod events;
mod lifecycle;
mod limits;
mod list_pages;
mod members;
mod metrics;
mod mistral;
mod openrouter;
mod prebuilds;
mod resources;
mod sessions;
mod subscriptions;
mod tenant_config;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;
mod triggers;

use crate::api::types::{
    CliCredentials, CliProofCredentials, DeviceApproval, DeviceCodeRequest, DeviceTokenRequest,
    DeviceTokenRequestGrantType, DeviceTokenTokenType, EnrolmentTokenMint, EventProblem, OAuthError, OAuthErrorCode,
    Problem,
};
use crate::api::{Client, Error, ResponseValue};
use anyhow::{bail, Context, Result};
use clap::{ArgGroup, Args, Parser, Subcommand};
use semver::Version;
use serde::Serialize;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "tumpel", version = env!("TUMPEL_RELEASE_VERSION"), about = "Harnesses on any hardware, driven over MCP")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[expect(
    clippy::large_enum_variant,
    reason = "the trigger create flags are the widest in the tree and the parsed command is never copied"
)]
enum Command {
    /// Sign this terminal in through a browser on any device.
    Login {
        /// The control plane to sign in to; defaults to `TUMPEL_ENDPOINT` from the environment or the env file.
        #[arg(long)]
        endpoint: Option<String>,
        /// The name this device is listed under; defaults to the host name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Show the tenant and principal this terminal is signed in as.
    Whoami,
    /// List every tenant you belong to and your role there; log in again to act in another.
    Tenants,
    /// List the people of the tenant, or remove one (Owner only).
    Member {
        #[command(subcommand)]
        command: MemberCommand,
    },
    /// Invite an email to the tenant, list open invitations or revoke one (Owner only).
    Invitation {
        #[command(subcommand)]
        command: InvitationCommand,
    },
    /// List or revoke the devices signed in as you.
    Devices {
        #[command(subcommand)]
        command: DevicesCommand,
    },
    /// Add, list or revoke the machines that run your boxes.
    Host {
        #[command(subcommand)]
        command: HostCommand,
    },
    /// Read the limits the tenant runs under and who passed one lately, or set them (Owner only).
    Limits {
        #[command(subcommand)]
        command: LimitsCommand,
    },
    /// Read the default limits and the ceiling of the whole deployment, or set them (operator only).
    DeploymentLimits {
        #[command(subcommand)]
        command: DeploymentLimitsCommand,
    },
    /// Read how long a session waits while idle, suspended or stopped before its next step, or set it (Owner only).
    SessionLifecycle {
        #[command(subcommand)]
        command: SessionLifecycleCommand,
    },
    /// List the harness catalog.
    Harness {
        #[command(subcommand)]
        command: HarnessCommand,
    },
    /// Read the current release: the supervisor and guest images hosts run.
    Release {
        #[command(subcommand)]
        command: ReleaseCommand,
    },
    /// Create, list, read, update or delete the tenant's personas.
    Persona {
        #[command(subcommand)]
        command: PersonaCommand,
    },
    /// Create, list, read, update or delete arbiters, the decision models that answer one question with a ruling, and ask them.
    Arbiter {
        #[command(subcommand)]
        command: ArbiterCommand,
    },
    /// List and read the rulings arbiters gave, and record what came of one.
    Ruling {
        #[command(subcommand)]
        command: RulingCommand,
    },
    /// Create, list, read, update, delete, connect or disconnect the remote MCP servers personas reach (Owner only to change).
    Connector {
        #[command(subcommand)]
        command: ConnectorCommand,
    },
    /// Create, list, read, update or delete secret sets; values come from environment variables, never arguments.
    SecretSet {
        #[command(subcommand)]
        command: SecretSetCommand,
    },
    /// Connect GitHub accounts or organizations through the stage's GitHub App, or list and remove them.
    Github {
        #[command(subcommand)]
        command: GithubCommand,
    },
    /// Keep the tenant's personas, secret sets, host labels and triggers in one file.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Start, get, list, stop, archive or delete sessions, and print what their turns wrote.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Read the events that a new subscription reacts to by default, or set them (Owner only).
    SubscriptionSettings {
        #[command(subcommand)]
        command: SubscriptionSettingsCommand,
    },
    /// Create, list, read, update or delete the crews: the personas a foreman hands work to, and who picks among them.
    Crew {
        #[command(subcommand)]
        command: CrewCommand,
    },
    /// Create, list, get, pause, resume, delete or complete the subscriptions that send a session a turn when its crew records an event.
    Subscription {
        #[command(subcommand)]
        command: SubscriptionCommand,
    },
    /// Create, list, get, update, pause, resume, delete or test the triggers that start a session when a GitHub event, a connector webhook or a schedule time matches them (Owner only to change).
    Trigger {
        #[command(subcommand)]
        command: TriggerCommand,
    },
    /// Send, get or list a session's turns, and read why one failed; tumpel transcript read prints what a turn wrote.
    Turn {
        #[command(subcommand)]
        command: TurnCommand,
    },
    /// Wait for or follow what happens in the tenant: turns ending, sessions going idle, hosts going offline.
    Events {
        #[command(subcommand)]
        command: EventsCommand,
    },
    /// Read what the harness wrote in a turn.
    Transcript {
        #[command(subcommand)]
        command: TranscriptCommand,
    },
    /// List or get a session's snapshots.
    Snapshot {
        #[command(subcommand)]
        command: SnapshotCommand,
    },
    /// List the tenant's metrics, chart one over time, or list the turns behind it.
    Metrics {
        #[command(subcommand)]
        command: MetricsCommand,
    },
    /// List the OAuth clients, such as an MCP connector or the dashboard, signed in as you.
    OauthGrant {
        #[command(subcommand)]
        command: OauthGrantCommand,
    },
    /// List every connection with its state and the account it bills.
    Connection {
        #[command(subcommand)]
        command: ConnectionCommand,
    },
    /// Onboard a repository for prebuilds, read its configuration, change it, pause or rebuild it, or offboard it.
    PrebuildConfiguration {
        #[command(subcommand)]
        command: PrebuildConfigurationCommand,
    },
    /// Read the tenant's prebuild limits, or set them (Owner only).
    PrebuildSettings {
        #[command(subcommand)]
        command: PrebuildSettingsCommand,
    },
    /// List and read the prebuilds that install a repository's dependencies ahead of its sessions, and preview one.
    Prebuild {
        #[command(subcommand)]
        command: PrebuildCommand,
    },
    /// List and read the devcontainer.json templates, and open a pull request that adds one to a repository.
    PrebuildTemplate {
        #[command(subcommand)]
        command: PrebuildTemplateCommand,
    },
    /// Sign in to a harness and save its credential to a secret set.
    ClaudeSetup {
        #[command(subcommand)]
        command: ClaudeSetupCommand,
    },
    /// Mint an OpenRouter API key into a secret set through OpenRouter's approval page, without copying a key.
    Openrouter {
        #[command(subcommand)]
        command: OpenrouterCommand,
    },
    /// Sign in to Mistral to store a Mistral API key in a secret set, without copying a key.
    Mistral {
        #[command(subcommand)]
        command: MistralCommand,
    },
    /// Start a session on a persona that runs Mistral Vibe.
    Vibe {
        #[command(subcommand)]
        command: VibeCommand,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Check a file against the tenant config schema and print every error with its JSON pointer.
    Validate {
        /// The tenant config file, such as tumpel.json.
        file: PathBuf,
    },
    /// Print what apply would create, update and delete; the tenant stays as it is.
    Plan {
        /// The tenant config file, such as tumpel.json.
        file: PathBuf,
    },
    /// Replace the tenant's config with the file, all of it or nothing: whatever the file leaves out is deleted. Export every variable the secret sets name to rewrite them all, or none to keep their stored values.
    Apply {
        /// The tenant config file, such as tumpel.json.
        file: PathBuf,
    },
    /// Write a new file holding the tenant's current configuration.
    Init {
        /// Where to write it; the file must not exist yet.
        file: PathBuf,
    },
    /// Print the current value of one field of the tenant config as JSON, or the whole config at /; a secret value is never shown.
    Get {
        /// The field as / then the list, the entry's name and the field, such as `/personas/reviewer/boxMemoryMib`; a host is named by its hostId.
        path: String,
    },
    /// Change one field of the tenant config; every other field stays as it is.
    Set {
        /// The field as / then the list, the entry's name and the field, such as `/personas/reviewer/boxMemoryMib` or `/secretSets/prod/secrets/GITHUB_TOKEN`.
        path: String,
        /// The new value as JSON, with text quoted, such as 4096, true or '"reviewer"'.
        #[arg(required_unless_present = "stdin", conflicts_with = "stdin")]
        value: Option<String>,
        /// Read a secret set member's value from stdin; a secret value is never taken as an argument.
        #[arg(long)]
        stdin: bool,
    },
    /// Delete one entry or field of the tenant config: a persona, secret set, member, trigger, persona file, connector or host label.
    Delete {
        /// The entry or field, such as `/secretSets/prod/secrets/GITHUB_TOKEN`.
        path: String,
    },
}

#[derive(Subcommand)]
enum MemberCommand {
    /// List the people of the tenant with their roles and join times.
    List,
    /// Remove a person from the tenant and sign out their devices there; the last Owner stays.
    Remove {
        /// The `principalId` that tumpel member list prints.
        principal_id: String,
    },
}

#[derive(Subcommand)]
enum InvitationCommand {
    /// Invite an email for seven days; prints the accept link once, since no email is sent.
    Create {
        /// The email the invitee signs in to Cloudflare Access with.
        email: String,
        /// The role they join as: Owner or Member.
        #[arg(long, default_value = "Member")]
        role: String,
    },
    /// List the tenant's open invitations.
    List,
    /// Revoke an open invitation; its link stops working.
    Revoke {
        /// The `invitationId` that tumpel invitation list prints.
        invitation_id: String,
    },
}

#[derive(Subcommand)]
enum HostCommand {
    /// Mint a one-time enrolment token; it is printed once, to stdout only, and never again.
    MintToken {
        /// How long the token enrols a host, in seconds (60 to 86400).
        #[arg(long, default_value_t = 3600)]
        expires_in: i32,
    },
    /// List the unused, unexpired enrolment tokens, without their token values.
    ListTokens,
    /// Revoke an unused enrolment token; no host can enrol with it.
    RevokeToken {
        /// The `enrolmentTokenId` that tumpel host list-tokens prints.
        enrolment_token_id: String,
    },
    /// List your hosts, whether each is online, and the memory and disk each online host can still admit.
    List,
    /// List the box slots, running and warm boxes, load and available memory of each unrevoked host that has connected.
    ListUsage,
    /// Show one host with its presence, labels and the memory and disk it can still admit.
    Get {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
    },
    /// Replace every label of a host; pass none to clear them.
    SetLabels {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
        /// The labels, such as gpu or region-eu.
        labels: Vec<String>,
    },
    /// Add and remove labels of a host; every other label stays.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["add", "remove"])))]
    PatchLabels {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
        /// A label to add, such as gpu; repeat it for each label.
        #[arg(long)]
        add: Vec<String>,
        /// A label to remove; repeat it for each label.
        #[arg(long)]
        remove: Vec<String>,
    },
    /// Rename a host, change how far placement may oversubscribe its memory and disk, or pause and resume placement on it; prints the host.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["name", "memory_oversubscription_percent", "disk_oversubscription_percent", "placement"])))]
    Patch {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
        /// The name the host is listed under.
        #[arg(long)]
        name: Option<String>,
        /// How far beyond its memory budget placement may reserve memory on the host, in percent (0 to 100).
        #[arg(long, value_parser = clap::value_parser!(i32).range(0..=100))]
        memory_oversubscription_percent: Option<i32>,
        /// How far beyond its disk budget placement may reserve box disks on the host, in percent (0 to 300).
        #[arg(long, value_parser = clap::value_parser!(i32).range(0..=300))]
        disk_oversubscription_percent: Option<i32>,
        /// Paused puts no new boxes on the host while its running boxes finish; Open lets placement use it again.
        #[arg(long, value_parser = ["Open", "Paused"])]
        placement: Option<String>,
    },
    /// Revoke a host: its channel closes and it cannot connect again.
    Revoke {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
    },
    /// Remove a host after you confirm: it is revoked, then deleted with its tokens, usage and labels, so it leaves the host list.
    Remove {
        /// The `hostId` that tumpel host list prints.
        host_id: String,
    },
}

#[derive(Subcommand)]
enum ReleaseCommand {
    /// Show the current release: its version, commit, channel protocol version, supervisors, CLIs and guest images.
    Current,
}

#[derive(Subcommand)]
enum LimitsCommand {
    /// Print the limits in force, their source (Free, Configured or Custom), the ones an Owner set, and in `signals` who passed a soft limit lately: a client with its calls, or the sessions that hold most wake-up triggers.
    Get,
    /// Set the limits the file names; a limit left out stays. No value passes the deployment's ceiling, or the Free preset for a Free tenant.
    Set {
        /// The `LimitsPatch` JSON file: any of `writes`, `reads`, `webhookDeliveries`, `hostFrames`, `usage`, `wakeTriggersPerSession` and `wakeTriggersPerTenant`, each complete.
        #[arg(long)]
        file: PathBuf,
    },
    /// Drop the tenant's own limits, so it runs under the preset of its tier. The tier never changes.
    Reset,
}

#[derive(Subcommand)]
enum DeploymentLimitsCommand {
    /// Print the tier a new tenant gets, the Free and Configured presets, and the ceiling: the most an Owner may set.
    Get,
    /// Change the limits the file names for every tenant; a limit left out stays.
    Set {
        /// The `DeploymentLimitsPatch` JSON file: any of `defaultTier`, `free`, `configured` and `ceiling`, the last three with only the limits to change.
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum SessionLifecycleCommand {
    /// Print the tenant's own timeouts in seconds and the values a persona that sets none gets.
    Get,
    /// Replace the tenant's timeouts; a timeout left out takes the built-in default. A session already waiting keeps its time until its next step.
    Set(LifecycleTimeouts),
}

#[derive(Args)]
#[expect(
    clippy::struct_field_names,
    reason = "each field names its --*-seconds flag, which the persona commands also list in their argument groups"
)]
struct LifecycleTimeouts {
    /// Seconds an idle session waits before it is suspended: its box leaves memory and its disk stays on the host.
    #[arg(long)]
    idle_seconds: Option<crate::api::types::LifecycleSeconds>,
    /// Seconds a suspended session waits before it is stopped: the host deletes its disk and the session keeps its latest snapshot.
    #[arg(long)]
    suspended_seconds: Option<crate::api::types::LifecycleSeconds>,
    /// Seconds a stopped session waits before it is archived: its snapshots are deleted and its transcript stays; a later turn wakes it on a fresh box.
    #[arg(long)]
    stopped_seconds: Option<crate::api::types::LifecycleSeconds>,
}

impl LifecycleTimeouts {
    fn body(self) -> crate::api::types::SessionLifecycleTimeouts {
        crate::api::types::SessionLifecycleTimeouts {
            idle_seconds: self.idle_seconds,
            stopped_seconds: self.stopped_seconds,
            suspended_seconds: self.suspended_seconds,
        }
    }

    fn given(self) -> Option<crate::api::types::SessionLifecycleTimeouts> {
        let given = self.idle_seconds.is_some() || self.suspended_seconds.is_some() || self.stopped_seconds.is_some();
        given.then(|| self.body())
    }
}

#[derive(Subcommand)]
enum HarnessCommand {
    /// List every harness and version the catalog offers.
    List,
}

#[derive(Subcommand)]
enum PersonaCommand {
    /// Create a persona from a `PersonaCreate` JSON file, or from --name, --harness, --secret-set-id and --persona-file.
    #[command(group(ArgGroup::new("source").required(true).args(["file", "name"])))]
    Create {
        /// The `PersonaCreate` JSON file.
        #[arg(long, conflicts_with = "PersonaFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<PersonaFields>,
    },
    /// List the tenant's personas.
    List,
    /// Show one persona.
    Get {
        /// The `personaId` that tumpel persona list prints.
        persona_id: String,
    },
    /// Replace a persona with a `PersonaUpdate` JSON file, or change the parts its flags name; --persona-file replaces the whole file set, and any timeout flag replaces all three timeouts, so one left out takes the tenant's value.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["file", "name", "secret_set_id", "persona_file", "connector", "no_connectors", "box_memory_mib", "box_disk_mib", "max_idle_seconds", "box_retention", "tumpel_mcp", "idle_seconds", "suspended_seconds", "stopped_seconds"])))]
    Update {
        /// The `personaId` that tumpel persona list prints.
        persona_id: String,
        /// The `PersonaUpdate` JSON file.
        #[arg(long, conflicts_with_all = ["name", "secret_set_id", "persona_file", "connector", "no_connectors", "box_memory_mib", "box_disk_mib", "max_idle_seconds", "box_retention", "tumpel_mcp", "idle_seconds", "suspended_seconds", "stopped_seconds"])]
        file: Option<PathBuf>,
        /// A persona file as `<path in the harness home>=<local file>`; repeat it for each file. Left out, the files stay.
        #[arg(long, value_name = "PATH=LOCAL")]
        persona_file: Vec<String>,
        /// Give the persona no connectors.
        #[arg(long, conflicts_with = "connector")]
        no_connectors: bool,
        #[command(flatten)]
        fields: PersonaPatchFields,
    },
    /// Change the persona fields its flags name; every other field and every file stays. Any timeout flag replaces all three timeouts, so one left out takes the tenant's value.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["name", "secret_set_id", "connector", "box_memory_mib", "box_disk_mib", "max_idle_seconds", "box_retention", "tumpel_mcp", "idle_seconds", "suspended_seconds", "stopped_seconds"])))]
    Patch {
        /// The `personaId` that tumpel persona list prints.
        persona_id: String,
        #[command(flatten)]
        fields: PersonaPatchFields,
    },
    /// Change one file of a persona: --put adds or replaces it, --remove deletes it, --edit replaces the one occurrence of --old-text in it with --new-text. Every other file stays.
    #[command(group(ArgGroup::new("change").required(true).args(["put", "remove", "edit"])))]
    PatchFile {
        /// The `personaId` that tumpel persona list prints.
        persona_id: String,
        #[command(flatten)]
        change: PersonaFileChange,
    },
    /// Delete a persona and its files.
    Delete {
        /// The `personaId` that tumpel persona list prints.
        persona_id: String,
    },
    /// Upload a persona file larger than the inline cap and print the digest and size to name it by in a persona write.
    UploadFile {
        /// The local file to upload.
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ArbiterCommand {
    /// Create an arbiter from an `ArbiterCreate` JSON file, or from --name, --provider, --model and --secret-set-id.
    #[command(group(ArgGroup::new("source").required(true).args(["file", "name"])))]
    Create {
        /// The `ArbiterCreate` JSON file.
        #[arg(long, conflicts_with = "ArbiterFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<ArbiterFields>,
    },
    /// List the tenant's arbiters.
    List,
    /// Show one arbiter.
    Get {
        /// The `arbiterId` that tumpel arbiter list prints.
        arbiter_id: String,
    },
    /// Replace an arbiter with an `ArbiterUpdate` JSON file, or with --name, --provider, --model and --secret-set-id; every field is required.
    #[command(group(ArgGroup::new("source").required(true).args(["file", "name"])))]
    Update {
        /// The `arbiterId` that tumpel arbiter list prints.
        arbiter_id: String,
        /// The `ArbiterUpdate` JSON file.
        #[arg(long, conflicts_with = "ArbiterFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<ArbiterFields>,
    },
    /// Delete an arbiter and its rulings.
    Delete {
        /// The `arbiterId` that tumpel arbiter list prints.
        arbiter_id: String,
    },
    /// Ask an arbiter one question about a state, from a `RulingRequest` JSON file or from --question, --state and --choice, and print its ruling.
    #[command(group(ArgGroup::new("state_source").required(true).args(["file", "state", "state_file"])))]
    Rule {
        /// The `arbiterId` that tumpel arbiter list prints.
        arbiter_id: String,
        /// The `RulingRequest` JSON file.
        #[arg(long, conflicts_with_all = ["question", "choice"])]
        file: Option<PathBuf>,
        /// The question, such as "Is this foreman stuck?".
        #[arg(long, required_unless_present = "file")]
        question: Option<String>,
        /// What the question is about, such as a task prompt or a turn failure.
        #[arg(long)]
        state: Option<String>,
        /// A file holding the state.
        #[arg(long)]
        state_file: Option<PathBuf>,
        /// A choice the arbiter may pick, as `<key>=<when it applies>`; repeat it for each choice, at least two.
        #[arg(long = "choice", value_name = "KEY=DESCRIPTION", required_unless_present = "file")]
        choice: Vec<String>,
    },
}

#[derive(Args)]
struct ArbiterFields {
    /// The arbiter name, unique in the tenant.
    #[arg(long)]
    name: String,
    /// The provider the control plane calls: `TypeSafe` or `OpenRouter`.
    #[arg(long)]
    provider: String,
    /// The model as the provider names it, such as `jev-latest` at `TypeSafe` or `typesafe/jev-1.14` at `OpenRouter`.
    #[arg(long)]
    model: String,
    /// The `secretSetId` that tumpel secret-set list prints; it holds the API key for the provider.
    #[arg(long)]
    secret_set_id: String,
}

#[derive(Subcommand)]
enum RulingCommand {
    /// List rulings, newest first, without their state, choices and probabilities.
    List {
        /// Only the rulings of this arbiter.
        #[arg(long)]
        arbiter_id: Option<String>,
        /// Only the rulings a turn of this session asked for; the sessionId or name tumpel session list prints.
        #[arg(long)]
        session_id: Option<String>,
        /// Continue from the cursor printed by the previous page, or its last rulingId on an older server.
        #[arg(long)]
        after: Option<String>,
        /// The most rulings to print.
        #[arg(long)]
        limit: Option<NonZeroU32>,
    },
    /// Show one ruling with its state, choices, probabilities and outcome.
    Get {
        /// The `rulingId` that tumpel ruling list prints.
        ruling_id: String,
    },
    /// Record, or replace, what you did with a ruling and how the work turned out, from a `RulingOutcomeWrite` JSON file or from its flags.
    #[command(group(ArgGroup::new("verdict").required(true).args(["file", "followed", "overruled_by"])))]
    Outcome {
        /// The `rulingId` that tumpel ruling list prints.
        ruling_id: String,
        /// The `RulingOutcomeWrite` JSON file.
        #[arg(long, conflicts_with_all = ["result", "note"])]
        file: Option<PathBuf>,
        /// You took the choice the arbiter picked.
        #[arg(long)]
        followed: bool,
        /// You took another choice: its key.
        #[arg(long, value_name = "KEY")]
        overruled_by: Option<String>,
        /// How the work turned out: Succeeded, Failed or Abandoned.
        #[arg(long, required_unless_present = "file")]
        result: Option<String>,
        /// A note on the outcome.
        #[arg(long, required_unless_present = "file")]
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConnectorCommand {
    /// List the tenant's connectors with their status.
    List,
    /// Show one connector.
    Get {
        /// The `connectorId` that tumpel connector list prints.
        connector_id: String,
    },
    /// Create a connector that sends one bearer token to a remote MCP server; set the token with set-token.
    CreateStatic {
        /// The connector name, unique in the tenant.
        #[arg(long)]
        name: String,
        /// The HTTPS address of the MCP server; it never changes once the connector exists.
        #[arg(long)]
        url: String,
    },
    /// Create a connector that signs in to a remote MCP server with OAuth; connect it with authorize.
    CreateOauth {
        /// The connector name, unique in the tenant.
        #[arg(long)]
        name: String,
        /// The HTTPS address of the MCP server; it never changes once the connector exists.
        #[arg(long)]
        url: String,
    },
    /// Rename a connector; its address never changes.
    Update {
        /// The `connectorId` that tumpel connector list prints.
        connector_id: String,
        /// The new connector name.
        #[arg(long)]
        name: String,
    },
    /// Delete a connector and its credential; it is refused while a persona lists it or a running turn uses it.
    Delete {
        /// The `connectorId` that tumpel connector list prints.
        connector_id: String,
    },
    /// Start the sign-in of an OAuth connector and print the link an Owner opens, the attempt id and when the attempt expires.
    Authorize {
        /// The `connectorId` of an OAuth connector.
        connector_id: String,
    },
    /// Set the bearer token of a static connector, read from stdin.
    SetToken {
        /// The `connectorId` of a static connector.
        connector_id: String,
        /// Read the token from stdin; it is never taken as an argument.
        #[arg(long)]
        stdin: bool,
    },
    /// Disconnect a connector: new turns stop using it, and turns already running keep it until they end.
    ClearCredential {
        /// The `connectorId` that tumpel connector list prints.
        connector_id: String,
    },
}

#[derive(Subcommand)]
enum SecretSetCommand {
    /// Create a secret set from a `ConfigSecretSet` JSON file, each value read from the variable its `valueFrom.env` names, or an empty one with --name.
    Create {
        /// The `ConfigSecretSet` JSON file.
        #[arg(long, required_unless_present = "name", conflicts_with = "name")]
        file: Option<PathBuf>,
        /// The name of a new, empty secret set; add its members with set-member.
        #[arg(long)]
        name: Option<String>,
    },
    /// List the secret sets with their member names and kinds; values are never shown.
    List,
    /// Show one secret set with its member names and kinds.
    Get {
        /// The `secretSetId` that tumpel secret-set list prints.
        secret_set_id: String,
    },
    /// Set a secret set's name and members from a `ConfigSecretSet` JSON file; a member the file leaves out is deleted, and a member whose variable is unset keeps its stored value.
    Update {
        /// The `secretSetId` that tumpel secret-set list prints.
        secret_set_id: String,
        /// The `ConfigSecretSet` JSON file.
        #[arg(long)]
        file: PathBuf,
    },
    /// Rename a secret set with --name, or set its name and the members a `ConfigSecretSet` JSON file lists; a member the file leaves out keeps its value, and so does a listed member whose variable is unset.
    Patch {
        /// The `secretSetId` that tumpel secret-set list prints.
        secret_set_id: String,
        /// The `ConfigSecretSet` JSON file.
        #[arg(long, required_unless_present = "name", conflicts_with = "name")]
        file: Option<PathBuf>,
        /// The new secret set name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Delete a secret set and its stored values; refused while a persona names it.
    Delete {
        /// The `secretSetId` that tumpel secret-set list prints.
        secret_set_id: String,
    },
    /// Write one member with the value piped on stdin, replacing a member of the same name; every other member keeps its value.
    SetMember {
        #[command(subcommand)]
        command: SecretMemberCommand,
    },
    /// Delete one member and its stored value; every other member keeps its value.
    RemoveMember {
        /// The `secretSetId` that tumpel secret-set list prints.
        secret_set_id: String,
        /// The member name tumpel secret-set get prints.
        name: String,
    },
}

#[derive(Args)]
struct PersonaPatchFields {
    /// The new persona name.
    #[arg(long)]
    name: Option<String>,
    /// The `secretSetId` of the secret set it runs on.
    #[arg(long)]
    secret_set_id: Option<String>,
    /// The `connectorId` of a connector every session of the persona reaches; repeat it for each connector. It replaces the whole list.
    #[arg(long = "connector", value_name = "CONNECTOR_ID")]
    connector: Vec<String>,
    /// The memory in MiB of each box the persona's sessions boot, from 512 up to 65536.
    #[arg(long)]
    box_memory_mib: Option<i32>,
    /// The disk in MiB of each box the persona's sessions boot, from 1024 up to 262144.
    #[arg(long)]
    box_disk_mib: Option<i32>,
    /// The longest in seconds a box of the persona's sessions stays idle before the host suspends it; 0 means no maximum.
    #[arg(long)]
    max_idle_seconds: Option<i32>,
    /// What happens to a session's box after each turn: Off, Warm or Auto.
    #[arg(long, value_name = "Off|Warm|Auto")]
    box_retention: Option<String>,
    /// Whether every session of the persona reaches the Tumpel MCP server, to start sessions and send turns.
    #[arg(long, value_name = "true|false")]
    tumpel_mcp: Option<bool>,
    #[command(flatten)]
    timeouts: LifecycleTimeouts,
}

#[derive(Args)]
struct PersonaFileChange {
    /// The file as `<path in the harness home>=<local file>`.
    #[arg(long, value_name = "PATH=LOCAL")]
    put: Option<String>,
    /// The path in the harness home of the file to delete.
    #[arg(long, value_name = "PATH")]
    remove: Option<String>,
    /// The path in the harness home of the file to edit.
    #[arg(long, value_name = "PATH", requires_all = ["old_text", "new_text"])]
    edit: Option<String>,
    /// The text to replace; it occurs once in the file.
    #[arg(long, requires = "edit")]
    old_text: Option<String>,
    /// The text that replaces it.
    #[arg(long, requires = "edit")]
    new_text: Option<String>,
}

#[derive(Args)]
struct PersonaFields {
    /// The persona name.
    #[arg(long)]
    name: String,
    /// The harness, such as `ClaudeCode`; fixed once the persona exists.
    #[arg(long)]
    harness: String,
    /// The `secretSetId` that tumpel secret-set list prints.
    #[arg(long)]
    secret_set_id: String,
    /// A persona file as `<path in the harness home>=<local file>`, such as `.claude/settings.json=./settings.json`; repeat it for each file.
    #[arg(long, value_name = "PATH=LOCAL")]
    persona_file: Vec<String>,
    /// The `connectorId` of a connector every session of the persona reaches; repeat it for each connector.
    #[arg(
        long = "connector",
        value_name = "CONNECTOR_ID",
        required_unless_present_any = ["no_connectors", "file"]
    )]
    connector: Vec<String>,
    /// Give the persona no connectors.
    #[arg(long, conflicts_with = "connector")]
    no_connectors: bool,
    /// The memory in MiB of each box the persona's sessions boot, from 512 up to 65536; left out, boxes get 2048.
    #[arg(long)]
    box_memory_mib: Option<i32>,
    /// The disk in MiB of each box the persona's sessions boot, from 1024 up to 262144; left out, boxes get 131072.
    #[arg(long)]
    box_disk_mib: Option<i32>,
    /// The longest in seconds a box of the persona's sessions stays idle before the host suspends it; 0 means no maximum. Left out, Auto boxes idle for the host default and Warm boxes stay.
    #[arg(long)]
    max_idle_seconds: Option<i32>,
    /// What happens to a session's box after each turn: Off tears it down, Warm keeps it until a stop, Auto keeps it until placement needs the room; left out, Auto.
    #[arg(long, value_name = "Off|Warm|Auto")]
    box_retention: Option<String>,
    /// Let every session of the persona reach the Tumpel MCP server, to start sessions and send turns.
    #[arg(long)]
    tumpel_mcp: bool,
    /// Seconds an idle session waits before it is suspended: its box leaves memory and its disk stays on the host.
    #[arg(long)]
    idle_seconds: Option<crate::api::types::LifecycleSeconds>,
    /// Seconds a suspended session waits before it is stopped: the host deletes its disk and the session keeps its latest snapshot.
    #[arg(long)]
    suspended_seconds: Option<crate::api::types::LifecycleSeconds>,
    /// Seconds a stopped session waits before it is archived: its snapshots are deleted and its transcript stays; a later turn wakes it on a fresh box.
    #[arg(long)]
    stopped_seconds: Option<crate::api::types::LifecycleSeconds>,
}

#[derive(Args)]
struct MemberTarget {
    /// The `secretSetId` that tumpel secret-set list prints.
    secret_set_id: String,
    /// The member name, such as `GITHUB_TOKEN` or `CLAUDE_CODE_OAUTH_TOKEN`.
    #[arg(long)]
    name: String,
    /// Read the value from stdin; it is never taken as an argument.
    #[arg(long)]
    stdin: bool,
}

#[derive(Subcommand)]
enum SecretMemberCommand {
    /// Write a plain environment variable.
    Variable {
        #[command(flatten)]
        target: MemberTarget,
    },
    /// Write a provider API key.
    ApiKey {
        #[command(flatten)]
        target: MemberTarget,
        /// The provider, such as `Anthropic`.
        #[arg(long)]
        provider: String,
    },
    /// Write a provider subscription token.
    SubscriptionToken {
        #[command(flatten)]
        target: MemberTarget,
        /// The provider, such as `Anthropic`.
        #[arg(long)]
        provider: String,
        /// When the token stops working, as an ISO 8601 date-time with an offset.
        #[arg(long)]
        expires_at: String,
    },
}

#[derive(Args)]
struct SessionStartArgs {
    /// The GitHub repository, as `https://github.com/owner/name`.
    #[arg(long)]
    repository: String,
    /// The model the session runs; left out, the model in the persona's harness settings applies, then the harness's own default.
    #[arg(long)]
    model: Option<String>,
    /// The personaId tumpel persona list prints; the session runs that persona's harness, files and secret set.
    #[arg(long)]
    persona_id: String,
    /// The first prompt.
    #[arg(long)]
    prompt: String,
    /// The HTTPS URL of the tracker item this session works on.
    #[arg(long, value_name = "URL")]
    spine_item: Option<String>,
    /// The memory in MiB of the boxes the session boots, from 512 up to 65536; left out, the persona's memory at the start.
    #[arg(long)]
    box_memory_mib: Option<i32>,
    /// What happens to the session's box after each turn: Off, Warm or Auto; left out, the persona's mode.
    #[arg(long, value_name = "Off|Warm|Auto")]
    box_retention: Option<String>,
    /// A tag for the session, such as team:payments; repeat it for each tag, up to 16.
    #[arg(long = "tag", value_name = "TAG")]
    tag: Vec<String>,
    /// Boot the plain base image on every box the session ever boots, even when its repository has a prebuild.
    #[arg(long)]
    no_prebuild: bool,
}

#[derive(Subcommand)]
enum SessionCommand {
    /// Start a session with its first prompt on an online host of the tenant.
    Start(SessionStartArgs),
    /// Start a session from an open GitHub issue; the control plane writes the first prompt from it.
    StartFromIssue {
        /// The owner of the issue's repository, such as `acme`.
        #[arg(long)]
        owner: String,
        /// The name of the issue's repository, such as `app`.
        #[arg(long)]
        name: String,
        /// The number of an open issue of that repository.
        #[arg(long)]
        issue_number: String,
        /// The model the session runs; left out, the model in the persona's harness settings applies, then the harness's own default.
        #[arg(long)]
        model: Option<String>,
        /// The personaId tumpel persona list prints; the session runs that persona's harness, files and secret set.
        #[arg(long)]
        persona_id: String,
        /// The memory in MiB of the boxes the session boots, from 512 up to 65536; left out, the persona's memory at the start.
        #[arg(long)]
        box_memory_mib: Option<i32>,
        /// What happens to the session's box after each turn: Off, Warm or Auto; left out, the persona's mode.
        #[arg(long, value_name = "Off|Warm|Auto")]
        box_retention: Option<String>,
        /// A tag for the session, such as team:payments; repeat it for each tag, up to 16.
        #[arg(long = "tag", value_name = "TAG")]
        tag: Vec<String>,
        /// Boot the plain base image on every box the session ever boots, even when its repository has a prebuild.
        #[arg(long)]
        no_prebuild: bool,
    },
    /// Show one session with the stops of it that failed, the image its latest turn boots, and whether its box booted a prebuild: Hit, Miss or None with the reason.
    Get {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// List what each open session does now, newest first: its state, its latest turn and how many turns wait. Archived sessions are left out.
    Statuses {
        /// Only sessions that carry this tag; repeat it to keep sessions that carry every tag named.
        #[arg(long = "tag", value_name = "TAG")]
        tag: Vec<String>,
    },
    /// Show one session with the first 20 of its turns, snapshots, credential handovers, failed stops and triggers, without prompts, and the conditions set on it.
    View {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// Replace every trigger a session holds under one wake name, all or none. Each trigger sends the session one turn when its event arrives, then deletes itself.
    SetWakeTriggers {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// Your name for the one thing the session waits for, such as pr-123.
        wake_name: String,
        /// The `WakeTriggerSet` JSON file: triggers lists up to 10, each with a source and a prompt; an empty list removes them all.
        #[arg(long)]
        file: PathBuf,
    },
    /// Replace the conditions your session set on a session that one of its turns started, all or none. After every finished turn of that session each condition gets a verdict, and a yes or an unsure wakes yours. Run it inside a turn of a session with an active subscription.
    SetSmartSubscriptions {
        /// The sessionId or name of the session to judge, one that carries the crew tags of your subscription.
        session_id: String,
        /// The `SmartSubscriptionSet` JSON file: conditions lists up to 10, each judged by an Arbiter or a Regex; an empty list removes them all. An Arbiter condition sends that session's prompt, goal and transcript to the arbiter's model.
        #[arg(long)]
        file: PathBuf,
    },
    /// Change the memory of the boxes a session boots from now on. A box that is already up keeps its memory, so the change starts with the session's next box. To use it at once, stop the session, then send the next turn. A Queued session gets it for its first box.
    Patch {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// The memory in MiB of the session's next box, from 512 up to 65536.
        #[arg(long)]
        box_memory_mib: i32,
    },
    /// Replace every tag of a session; pass none to clear them.
    SetTags {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// The tags, such as team:payments, up to 16.
        tags: Vec<String>,
    },
    #[command(about = "Archive or replace tags on up to 50 sessions in one request")]
    BulkEdit {
        #[arg(
            long,
            help = "JSON file with sessionIds and an edit of kind Archive or SetTags; SetTags takes tags"
        )]
        file: PathBuf,
    },
    /// Add and remove tags of a session; every other tag stays.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["add", "remove"])))]
    PatchTags {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// A tag to add, such as team:payments; repeat it for each tag.
        #[arg(long)]
        add: Vec<String>,
        /// A tag to remove; repeat it for each tag.
        #[arg(long)]
        remove: Vec<String>,
    },
    /// List the stops of a session that failed, oldest first.
    StopFailures {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// Stop a session: its host snapshots it and frees its box. Refused while a turn runs, unless --cancel-turn is given.
    Stop {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// End the running turn at once: it fails Cancelled, and the host snapshots and frees the box.
        #[arg(long)]
        cancel_turn: bool,
    },
    /// Archive idle, stopped or failed sessions: discard an idle session's box, delete its snapshots, keep its transcript and refuse later sends.
    Archive {
        /// The sessionIds or names tumpel session list prints; give several to archive each of them.
        #[arg(required_unless_present_any = ["state", "last_turn_before"], conflicts_with_all = ["state", "last_turn_before"])]
        session_ids: Vec<String>,
        /// Archive every session in this state: Idle, Stopped or Failed.
        #[arg(long)]
        state: Option<String>,
        /// Archive every session whose latest turn last changed state at or before this time, such as 2026-11-17T12:00:00Z.
        #[arg(long)]
        last_turn_before: Option<String>,
    },
    /// Delete an idle, stopped, failed or archived session and everything stored for it: its turns, transcript and snapshots.
    Delete {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// List the credential handovers of a session, oldest first: variable names, never values.
    Handovers {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// Print what the harness wrote in every turn of a session, oldest first, one JSONL line per line.
    Transcript {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        #[command(flatten)]
        read: TranscriptArgs,
    },
    /// List your sessions.
    List {
        /// Only sessions in this state: Queued, Starting, Idle, Running, Stopping, Stopped or Archived.
        #[arg(long)]
        state: Option<String>,
        /// Only sessions on this host.
        #[arg(long)]
        host_id: Option<String>,
        /// Only sessions whose latest turn last changed state at or before this time, such as 2026-11-17T12:00:00Z.
        #[arg(long)]
        last_turn_before: Option<String>,
        /// Only sessions that carry this tag; repeat it to keep sessions that carry every tag named.
        #[arg(long = "tag", value_name = "TAG")]
        tag: Vec<String>,
        /// Only sessions this trigger started.
        #[arg(long = "trigger", value_name = "TRIGGER_ID")]
        trigger: Option<String>,
    },
}

#[derive(Subcommand)]
enum TriggerCommand {
    /// List the tenant's triggers.
    List,
    /// Show one trigger.
    Get {
        /// The `triggerId` that tumpel trigger list prints.
        trigger_id: String,
    },
    /// Create a trigger that runs as you, from a `TriggerCreate` JSON file or from its flags.
    #[command(group(ArgGroup::new("input").required(true).args(["file", "name"])))]
    #[command(group(ArgGroup::new("given").args(["file"])))]
    Create {
        /// The `TriggerCreate` JSON file.
        #[arg(long, conflicts_with = "TriggerFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<TriggerFields>,
    },
    /// Change the trigger fields a `TriggerPatch` JSON file or the flags name; every other field stays, and the trigger then runs as you. --source, --event and --where come together and replace what the trigger listens to.
    #[command(group(ArgGroup::new("change").required(true).multiple(true).args(["file", "name", "source", "event", "condition", "persona_id", "model", "prompt", "prompt_file"])))]
    Update {
        /// The `triggerId` that tumpel trigger list prints.
        trigger_id: String,
        /// The `TriggerPatch` JSON file.
        #[arg(long, conflicts_with_all = ["name", "source", "event", "condition", "persona_id", "model", "prompt", "prompt_file"])]
        file: Option<PathBuf>,
        /// The new trigger name.
        #[arg(long)]
        name: Option<String>,
        /// Where the events come from: GitHub.
        #[arg(long, requires = "event")]
        source: Option<String>,
        /// The event type: `pull_request`, `push`, `status`, `issues`, `check_suite` or `pull_request_review`.
        #[arg(long, requires = "source")]
        event: Option<String>,
        /// A condition as `<field>=<value>`, repeated as for create; together they replace every condition, and leaving them out with --event matches every event of the type.
        #[arg(long = "where", value_name = "FIELD=VALUE", requires = "event")]
        condition: Vec<String>,
        /// The `personaId` of every session it starts.
        #[arg(long)]
        persona_id: Option<String>,
        /// The model of every session it starts.
        #[arg(long)]
        model: Option<String>,
        /// The prompt, with `{{field}}` placeholders filled from the event.
        #[arg(long, conflicts_with = "prompt_file")]
        prompt: Option<String>,
        /// A file holding the prompt.
        #[arg(long)]
        prompt_file: Option<PathBuf>,
    },
    /// Pause a schedule so it holds no next run and fires nothing, until tumpel trigger resume.
    Pause {
        /// The `triggerId` that tumpel trigger list prints.
        trigger_id: String,
    },
    /// Resume a paused schedule from now: a Cron schedule at its next matching minute, an At schedule at its time or at once if that is past.
    Resume {
        /// The `triggerId` that tumpel trigger list prints.
        trigger_id: String,
    },
    /// Delete a trigger; the sessions it started stay.
    Delete {
        /// The `triggerId` that tumpel trigger list prints.
        trigger_id: String,
    },
    /// Match a stored trigger, or a `TriggerCreate` JSON file or the create flags before you create it, against a webhook payload and print each condition's verdict and the prompt it fills. It starts nothing.
    #[command(group(ArgGroup::new("trigger").required(true).args(["trigger_id", "file", "name"])))]
    #[command(group(ArgGroup::new("given").args(["trigger_id", "file"])))]
    Test {
        /// The `triggerId` that tumpel trigger list prints.
        #[arg(conflicts_with = "TriggerFields")]
        trigger_id: Option<String>,
        /// The `TriggerCreate` JSON file.
        #[arg(long, conflicts_with = "TriggerFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<TriggerFields>,
        /// The webhook payload as JSON, such as one copied from the recent deliveries in your GitHub settings.
        #[arg(long)]
        payload_file: PathBuf,
    },
}

#[derive(Args)]
struct TriggerFields {
    /// The trigger name, unique in the tenant.
    #[arg(long, required = false, required_unless_present = "given")]
    name: String,
    /// Where the events come from: GitHub. Leave it out with --connector, --cron or --at.
    #[arg(long, required_unless_present_any = ["given", "connector", "cron", "at"], conflicts_with_all = ["connector", "cron", "at"])]
    source: Option<String>,
    /// The `connectorId` whose webhook events it listens to, in place of --source; tumpel connector get shows its event catalog.
    #[arg(long, conflicts_with_all = ["cron", "at"])]
    connector: Option<String>,
    /// The event type: for GitHub `pull_request`, `push`, `status`, `issues`, `check_suite` or `pull_request_review`; with --connector an event from the connector's catalog, such as `answer.posted`. Leave it out with --cron or --at.
    #[arg(long, required = false, required_unless_present_any = ["given", "cron", "at"], conflicts_with_all = ["cron", "at"])]
    event: Option<String>,
    /// A condition as `<field>=<value>`, such as `action=closed`, the field a dotted path into the payload. Repeat a field to match any of its values; conditions on different fields must all hold. Left out, every event of the type matches.
    #[arg(long = "where", value_name = "FIELD=VALUE", conflicts_with_all = ["cron", "at"])]
    condition: Vec<String>,
    /// A five-field cron expression, such as `0 7 * * 1-5`, the trigger fires a prompt at every minute it matches, read in --time-zone. It replaces --source and --event.
    #[arg(long, conflicts_with_all = ["at", "source", "connector", "event", "condition"])]
    cron: Option<String>,
    /// The IANA time zone the cron expression is read in, such as Europe/Amsterdam. Left out, the expression is read in UTC.
    #[arg(long, requires = "cron")]
    time_zone: Option<String>,
    /// The time the trigger fires a prompt once at, such as 2026-12-10T07:00:00Z; a time already past fires at once. It replaces --source and --event.
    #[arg(long, conflicts_with_all = ["cron", "source", "connector", "event", "condition"])]
    at: Option<String>,
    /// The `personaId` of every session it starts, or with --session that session's persona; tumpel persona list prints it.
    #[arg(long, required = false, required_unless_present = "given")]
    persona_id: String,
    /// The model of every session it starts; one the persona's harness runs. Left out, a session it starts runs the model in the persona's harness settings, then the harness's own default. With --session, name the model that session has, or leave it out when that session has none.
    #[arg(long)]
    model: Option<String>,
    /// The prompt, with `{{field}}` placeholders filled from the event, such as `Review {{pull_request.html_url}}`; with --cron or --at it is sent as written and takes no placeholders, such as `Review yesterday`.
    #[arg(long, required_unless_present_any = ["prompt_file", "given"], conflicts_with = "prompt_file")]
    prompt: Option<String>,
    /// A file holding the prompt.
    #[arg(long)]
    prompt_file: Option<PathBuf>,
    /// The `sessionId` or name of the session each match sends one turn to, instead of starting a session. A session creates this for itself with its own turn token.
    #[arg(long, visible_alias = "session")]
    session_id: Option<String>,
    /// The `sessionId` or name of the session a started session takes over from, with --cron or --at; the new session reads the old transcript itself from a link in its prompt.
    #[arg(long, value_name = "SESSION", conflicts_with_all = ["session_id", "source", "connector"])]
    handover_from: Option<String>,
    /// With --connector, --cron or --at and no --session, the repository every session it starts runs on, such as `https://github.com/owner/name`.
    #[arg(long, conflicts_with_all = ["session_id", "source"])]
    repository: Option<String>,
}

#[derive(Subcommand)]
enum CrewCommand {
    /// Create a crew from a `CrewCreate` JSON file, or from --name, --foreman-persona-id, --member and --arbiter-id.
    #[command(group(ArgGroup::new("input").required(true).args(["file", "name"])))]
    #[command(group(ArgGroup::new("given").args(["file"])))]
    Create {
        /// The `CrewCreate` JSON file.
        #[arg(long, conflicts_with = "CrewFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<CrewFields>,
    },
    /// List the tenant's crews.
    List,
    /// Show one crew.
    Get {
        /// The `crewId` that tumpel crew list prints.
        crew_id: String,
    },
    /// Replace a crew's name, foreman, members and picker with a `CrewUpdate` JSON file, or with the same flags as create.
    #[command(group(ArgGroup::new("input").required(true).args(["file", "name"])))]
    #[command(group(ArgGroup::new("given").args(["file"])))]
    Update {
        /// The `crewId` that tumpel crew list prints.
        crew_id: String,
        /// The `CrewUpdate` JSON file.
        #[arg(long, conflicts_with = "CrewFields")]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Option<CrewFields>,
    },
    /// Delete a crew.
    Delete {
        /// The `crewId` that tumpel crew list prints.
        crew_id: String,
    },
}

#[derive(Args)]
struct CrewFields {
    /// The crew name, unique in the tenant.
    #[arg(long, required = false, required_unless_present = "given")]
    name: String,
    /// The `personaId` the crew's foreman sessions run; tumpel persona list prints it.
    #[arg(long, required = false, required_unless_present = "given")]
    foreman_persona_id: String,
    /// A member as `<personaId>,<model>,<description>`, such as `<personaId>,claude-sonnet-5-5,Small UI fixes; cheap and fast`. Leave the model empty, as in `<personaId>,,Small UI fixes`, to run the model in the persona's harness settings, then the harness's own default. Repeat it for each member, in the order the crew offers them.
    #[arg(
        long,
        value_name = "PERSONA_ID,MODEL,DESCRIPTION",
        required = false,
        required_unless_present = "given"
    )]
    member: Vec<String>,
    /// The `arbiterId` of the arbiter that picks the member for a task. Left out, the foreman picks.
    #[arg(long)]
    arbiter_id: Option<String>,
}

#[derive(Subcommand)]
enum EventsCommand {
    /// Wait for the first event that matches, print it and exit; exit with an error when none happens in time.
    Wait {
        /// Start after this eventId, from an earlier event or wait; leave it out to wait for events from now on.
        #[arg(long)]
        after_event_id: Option<i64>,
        /// Keep events of this type, such as `TurnCompleted`; repeat it for several types.
        #[arg(long)]
        event: Vec<crate::api::types::TenantEventType>,
        /// Keep events of this session, by the sessionId or name tumpel session list prints; repeat it for several sessions.
        #[arg(long)]
        session_id: Vec<String>,
        /// Keep events of this turn, by the turnId tumpel turn send prints.
        #[arg(long)]
        turn_id: Option<String>,
        /// The most seconds to wait in all.
        #[arg(long)]
        timeout_seconds: u64,
    },
    /// Print every event that matches as one JSON line, as it happens, until you stop the command.
    Follow {
        /// Start after this eventId, so a restarted follow misses nothing; leave it out to follow from now on.
        #[arg(long)]
        after_event_id: Option<i64>,
        /// Keep events of this type, such as `SessionIdle`; repeat it for several types.
        #[arg(long)]
        event: Vec<crate::api::types::TenantEventType>,
        /// Keep events of this session, by the sessionId or name tumpel session list prints; repeat it for several sessions.
        #[arg(long)]
        session_id: Vec<String>,
    },
}

#[derive(Subcommand)]
enum SubscriptionSettingsCommand {
    /// Print the events a subscription gets when its create leaves `--event` out.
    Get,
    /// Replace the default events. Subscriptions that exist keep their own.
    Set {
        /// An event that sends a turn, such as `TurnFailed`; repeat it for each event of the new list.
        #[arg(long = "event", value_name = "EVENT", required = true)]
        event: Vec<String>,
    },
}

#[derive(Subcommand)]
enum SubscriptionCommand {
    /// Create an Active subscription: each listed event of a crew session, one that carries every crew tag, sends the session a turn with the plan and the goal.
    Create {
        /// The sessionId or name tumpel session list prints; its harness must take a goal.
        #[arg(long)]
        session_id: String,
        /// The plan, sent at the top of every turn.
        #[arg(long)]
        prompt: String,
        /// When the work is done; the session completes the subscription once this holds.
        #[arg(long)]
        goal: String,
        /// An event that sends a turn, such as `TurnCompleted`; repeat it for each event. Left out, the subscription gets the list tumpel subscription-settings get prints.
        #[arg(long = "event", value_name = "EVENT")]
        event: Vec<String>,
        /// A tag every crew session carries, such as team:payments; repeat it for each tag, up to 16.
        #[arg(long = "crew-tag", value_name = "TAG")]
        crew_tag: Vec<String>,
        /// When the subscription ends, such as 2026-11-21T12:00:00Z.
        #[arg(long)]
        expires_at: String,
    },
    /// List the tenant's subscriptions.
    List {
        /// Only the subscriptions of this session.
        #[arg(long)]
        session_id: Option<String>,
        /// Only subscriptions in this state: Active, Paused or Ended.
        #[arg(long)]
        state: Option<String>,
    },
    /// Show one subscription with its failure counts and why it is Paused or Ended.
    Get {
        /// The subscriptionId tumpel subscription list prints.
        subscription_id: String,
    },
    /// Pause a subscription with a note for whoever resumes it; its events wait until a resume.
    Pause {
        /// The subscriptionId tumpel subscription list prints.
        subscription_id: String,
        /// The note, such as the decision it waits for.
        #[arg(long)]
        message: String,
    },
    /// Resume a Paused subscription; the events that waited reach the session.
    Resume {
        /// The subscriptionId tumpel subscription list prints.
        subscription_id: String,
    },
    /// Delete a subscription and cancel its waiting turn.
    Delete {
        /// The subscriptionId tumpel subscription list prints.
        subscription_id: String,
    },
    /// End a subscription because its goal holds, and cancel its waiting turn.
    Complete {
        /// The subscriptionId tumpel subscription list prints.
        subscription_id: String,
    },
}

#[derive(Subcommand)]
enum TurnCommand {
    /// Send a session its next prompt; while another turn of it runs, the new turn waits and starts when the turns before it end.
    Send {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
        /// The prompt.
        #[arg(long)]
        prompt: String,
        /// When the work is done: the harness keeps working until this holds. See tumpel harness list for which harnesses take a goal.
        #[arg(long)]
        goal: Option<String>,
        /// The model this turn and the session's later turns run; left out, the session keeps its model.
        #[arg(long)]
        model: Option<String>,
    },
    /// Show one turn with the image its box boots.
    Get {
        /// The turnId tumpel turn list prints.
        turn_id: String,
    },
    /// List a session's turns, oldest first.
    List {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// Cancel a turn that waits behind another turn of its session: it fails Cancelled, and the turns behind it keep their order.
    Cancel {
        /// The turnId tumpel turn send prints.
        turn_id: String,
    },
    /// Send a prompt into a running turn: the harness reads it after its next tool call, or before it would end the turn, and keeps working inside the same turn.
    Steer {
        /// The turnId tumpel turn send prints.
        turn_id: String,
        /// The prompt.
        #[arg(long)]
        prompt: String,
    },
    /// List a turn's steers, oldest first, with whether the harness took each one: Pending, Delivered, or ended with the turn.
    ListSteers {
        /// The turnId tumpel turn send prints.
        turn_id: String,
    },
    /// Show why a Failed turn failed.
    Failure {
        /// The turnId tumpel turn list prints.
        turn_id: String,
    },
}

#[derive(Subcommand)]
enum TranscriptCommand {
    /// Print what the harness wrote in a turn, one JSONL line per line.
    Read {
        /// The turnId tumpel turn list prints.
        turn_id: String,
        #[command(flatten)]
        read: TranscriptArgs,
    },
}

#[derive(Args)]
struct TranscriptArgs {
    /// Keep printing new lines as they arrive, until the transcript reads finished.
    #[arg(long)]
    follow: bool,
    /// Start after this lineSeq, the cursor of an earlier read.
    #[arg(long, default_value_t = 0)]
    after: i64,
    /// The most lines to print in total; reads page by page until it has them.
    #[arg(long)]
    limit: Option<NonZeroU32>,
    /// The most bytes one read returns, cut on a line boundary; 32768 when left out.
    #[arg(long)]
    max_bytes: Option<NonZeroU32>,
    /// Print the assistant's text and one line per tool call, and token, cost or error reports, without tool output; only a harness that tumpel harness list shows with compactTranscript has a compact form.
    #[arg(long)]
    compact: bool,
}

#[derive(Subcommand)]
enum SnapshotCommand {
    /// List a session's snapshots in order, each stored or failed with its reason.
    List {
        /// The sessionId or name tumpel session list prints.
        session_id: String,
    },
    /// Show one snapshot: its stored size, or why it was not stored.
    Get {
        /// The snapshotId tumpel snapshot list prints.
        snapshot_id: String,
    },
}

#[derive(Args)]
struct MetricWindowArgs {
    /// The start of the window, ISO 8601 with an offset, such as 2026-11-16T00:00:00+02:00; Day buckets start at midnight in its offset.
    #[arg(long)]
    from: String,
    /// The end of the window, ISO 8601 with an offset, after --from.
    #[arg(long)]
    to: String,
    /// Keep series whose dimension has this value, as dimension:value; repeat one dimension for OR, different dimensions for AND.
    #[arg(long)]
    filter: Vec<String>,
}

#[derive(Subcommand)]
enum MetricsCommand {
    /// List every metric with series seen in the window, with its dimensions and their values.
    Catalog {
        #[command(flatten)]
        window: MetricWindowArgs,
    },
    /// Show a metric's buckets in the window: count, sum, min, max, p50, p90 and p99.
    Query {
        /// The metric name tumpel metrics catalog prints, such as turn.cost.
        metric: String,
        #[command(flatten)]
        window: MetricWindowArgs,
        /// The bucket size: Minute, Hour or Day.
        #[arg(long)]
        bucket: String,
        /// A dimension to group by; repeat it for a second.
        #[arg(long)]
        group_by: Vec<String>,
    },
    /// List the turns behind a Turn metric in the window, oldest first unless --order says otherwise, a page at a time.
    Turns {
        /// The metric name tumpel metrics catalog prints, such as turn.cost.
        metric: String,
        #[command(flatten)]
        window: MetricWindowArgs,
        /// Keep the points of this session alone, by its sessionId or name.
        #[arg(long)]
        session_id: Option<String>,
        /// The order of the turns: oldest first, newest first or highest value first; left out, `CreatedAscending`.
        #[arg(long, value_name = "CreatedAscending|CreatedDescending|ValueDescending")]
        order: Option<String>,
        /// The cursor the previous page printed; pass it with the same --order.
        #[arg(long)]
        cursor: Option<String>,
    },
}

#[derive(Subcommand)]
enum OauthGrantCommand {
    /// List the OAuth clients that hold a live token for you in this tenant.
    List,
    /// Revoke one of your OAuth grants; every token of the grant stops working at once.
    Revoke {
        /// The `grantId` that tumpel oauth-grant list prints.
        grant_id: String,
    },
}

#[derive(Subcommand)]
enum ConnectionCommand {
    /// List one row per connection kind with its state and, once connected, its account.
    List,
}

#[derive(Subcommand)]
enum OpenrouterCommand {
    /// Start an authorization for a secret set: prints it with the `authorizeUrl` to open; OpenRouter sends the browser back to the control plane, which stores the key as `OPENROUTER_API_KEY`.
    Authorize {
        /// The `secretSetId` that tumpel secret-set list prints.
        #[arg(long)]
        secret_set_id: String,
    },
    /// Show one OpenRouter authorization you started: `AwaitingCallback`, `Exchanging`, `Completed` or `Failed` with its reason; the key is never shown.
    GetAuthorization {
        /// The `openRouterAuthorizationId` that tumpel openrouter authorize printed.
        open_router_authorization_id: String,
    },
}

#[derive(Subcommand)]
enum MistralCommand {
    /// Start a Mistral sign-in for a secret set (Owner only): prints it with the `signInUrl` to open; once you approve it on Mistral, the control plane stores the key as `MISTRAL_API_KEY` and replaces a pasted one.
    SignIn {
        /// The `secretSetId` that tumpel secret-set list prints.
        #[arg(long)]
        secret_set_id: String,
    },
    /// Show one Mistral sign-in you started and move it forward: `AwaitingSignIn`, `Exchanging`, `Completed` or `Failed` with its reason; the key is never shown.
    GetSignIn {
        /// The `mistralSignInId` that tumpel mistral sign-in printed.
        mistral_sign_in_id: String,
    },
}

#[derive(Subcommand)]
enum VibeCommand {
    /// Start a session with its first prompt on a persona that runs Mistral Vibe; takes the flags of tumpel session start.
    Start(SessionStartArgs),
}

#[derive(Subcommand)]
enum PrebuildConfigurationCommand {
    /// Onboard a repository: store its configuration and start its first prebuild.
    Create {
        /// The GitHub repository, as `https://github.com/owner/name`.
        #[arg(long)]
        repository: String,
        /// The branch to build from; left out, the repository's default branch.
        #[arg(long)]
        branch: Option<String>,
        /// A `secretSetId` the prebuild's setup commands read; repeat it for each secret set.
        #[arg(long = "secret-set-id", value_name = "SECRET_SET_ID")]
        secret_set_id: Vec<String>,
        /// Build again after each push to the branch that changes the cache key files.
        #[arg(long)]
        automatic_builds: bool,
        /// Build again when a release brings a new base image.
        #[arg(long)]
        rebuild_on_base_image_change: bool,
    },
    /// List the tenant's prebuild configurations, or the one of a repository.
    List {
        /// The GitHub repository, as `https://github.com/owner/name`.
        #[arg(long)]
        repository: Option<String>,
    },
    /// Show one configuration with its status and, when it fails, the reason and the failed key.
    Get {
        /// The `prebuildConfigurationId` that tumpel prebuild-configuration list prints.
        prebuild_configuration_id: String,
    },
    /// Change a configuration's branch, secret sets or build settings (Owner only); everything left out stays.
    Update {
        /// The `prebuildConfigurationId` that tumpel prebuild-configuration list prints.
        prebuild_configuration_id: String,
        /// The branch to build from.
        #[arg(long)]
        branch: Option<String>,
        /// A `secretSetId` that replaces the configuration's secret sets; repeat it for each secret set.
        #[arg(
            long = "secret-set-id",
            value_name = "SECRET_SET_ID",
            conflicts_with = "no_secret_sets"
        )]
        secret_set_id: Vec<String>,
        /// Remove every secret set from the configuration.
        #[arg(long)]
        no_secret_sets: bool,
        /// Build again after each push to the branch that changes the cache key files.
        #[arg(long, value_name = "true|false")]
        automatic_builds: Option<bool>,
        /// Build again when a release brings a new base image.
        #[arg(long, value_name = "true|false")]
        rebuild_on_base_image_change: Option<bool>,
    },
    /// Set a configuration Active to build now, or Inactive to pause its builds (Owner only).
    SetStatus {
        /// The `prebuildConfigurationId` that tumpel prebuild-configuration list prints.
        prebuild_configuration_id: String,
        /// Active or Inactive.
        #[arg(long, value_name = "Active|Inactive")]
        status: String,
    },
    /// Offboard a repository: delete its configuration and every prebuild of it (Owner only).
    Delete {
        /// The `prebuildConfigurationId` that tumpel prebuild-configuration list prints.
        prebuild_configuration_id: String,
    },
}

#[derive(Subcommand)]
enum PrebuildSettingsCommand {
    /// Print the tenant's prebuild limits.
    Get,
    /// Change the tenant's prebuild limits; a limit left out stays.
    Set {
        /// Failed builds in a row that move a configuration to Failed.
        #[arg(long)]
        failure_limit: Option<String>,
        /// Newest base images Tumpel keeps for the tenant's prebuilds.
        #[arg(long)]
        kept_base_images: Option<String>,
        /// Secret sets one configuration can attach.
        #[arg(long)]
        max_secret_sets: Option<String>,
    },
}

#[derive(Subcommand)]
enum PrebuildCommand {
    /// List the prebuilds of one repository, or of every repository when left out, newest first.
    List {
        /// The GitHub repository, as `https://github.com/owner/name`.
        #[arg(long)]
        repository: Option<String>,
        /// Keep only the prebuilds in this state, such as Done or Failed.
        #[arg(long)]
        state: Option<String>,
    },
    /// Show one prebuild.
    Get {
        /// The prebuildId tumpel prebuild list prints.
        prebuild_id: String,
    },
    /// Show why a Failed prebuild failed: the phase and its fix.
    Failure {
        /// The prebuildId tumpel prebuild list prints.
        prebuild_id: String,
    },
    /// Show what a prebuild would run: the commands in order, containerEnv, the key files, the input digest and what a build would refuse.
    Preview {
        /// The GitHub repository, as `https://github.com/owner/name`.
        #[arg(long)]
        repository: String,
        /// The branch to read; left out, the repository's default branch.
        #[arg(long)]
        branch: Option<String>,
        /// A devcontainer.json to preview in place of the branch's own.
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum PrebuildTemplateCommand {
    /// List every template with its versions, newest first, and the toolchains each version pins.
    List,
    /// Show one template version with its devcontainer.json.
    Get {
        /// The template, such as `npm`, `rust` or `python`.
        #[arg(long)]
        template: String,
        /// The version tumpel prebuild-template list prints.
        #[arg(long)]
        version: String,
    },
    /// Open a pull request that adds a template version's devcontainer.json to a branch of a repository.
    OpenPullRequest {
        /// The GitHub repository, as `https://github.com/owner/name`.
        #[arg(long)]
        repository: String,
        /// The template, such as `npm`, `rust` or `python`.
        #[arg(long)]
        template: String,
        /// The version tumpel prebuild-template list prints.
        #[arg(long)]
        version: String,
        /// The branch the pull request targets; left out, the repository's default branch.
        #[arg(long)]
        branch: Option<String>,
        /// Replace the branch's devcontainer.json; without it a branch that holds one is refused.
        #[arg(long)]
        replace: bool,
    },
}

#[derive(Subcommand)]
enum ClaudeSetupCommand {
    /// Start a sign-in. Read the setup with get until it shows the sign-in URL.
    Start {
        /// The `secretSetId` tumpel secret-set list prints.
        secret_set_id: String,
        /// The harness to sign in to. Defaults to `ClaudeCode`.
        #[arg(long, value_parser = ["ClaudeCode", "Codex", "Antigravity"])]
        harness: Option<String>,
    },
    /// Show the running Claude setup of one secret set, if any, to resume it.
    List {
        /// The `secretSetId` tumpel secret-set list prints.
        secret_set_id: String,
    },
    /// Show one Claude setup: its sign-in URL while it waits for the code, then the member it wrote or why it failed.
    Get {
        /// The `claudeSetupId` tumpel claude-setup start printed.
        claude_setup_id: String,
    },
    /// Send the code the sign-in page showed, read from stdin, to the setup's box once.
    SubmitCode {
        /// The `claudeSetupId` tumpel claude-setup start printed.
        claude_setup_id: String,
        /// Read the code from stdin; the code is a secret and is never taken as an argument.
        #[arg(long)]
        stdin: bool,
    },
}

#[derive(Subcommand)]
enum GithubCommand {
    /// Print the URL where a person installs the GitHub App on one more account or organization for your tenant.
    Start,
    /// Show whether the stage has a GitHub App.
    Get,
    /// List every GitHub account or organization your tenant connected, with the repositories each covers.
    List,
    /// Remove one installation from your tenant; uninstall the App on GitHub as well.
    Delete {
        /// The installationId tumpel github list prints.
        installation_id: String,
    },
    /// List the repositories every installation of your tenant covers.
    ListRepositories,
    /// List the open issues of a repository an installation covers, most recently updated first.
    ListIssues {
        /// The owner tumpel github list-repositories prints, such as `acme`.
        owner: String,
        /// The repository name tumpel github list-repositories prints, such as `app`.
        name: String,
    },
}

#[derive(Subcommand)]
enum DevicesCommand {
    /// List every device signed in as you.
    List,
    /// Sign a device out; its token stops working at once.
    Revoke {
        /// The deviceId that tumpel devices list prints.
        device_id: String,
    },
}

fn host_name() -> String {
    hostname::get()
        .ok()
        .and_then(|name| name.into_string().ok())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "tumpel cli".to_string())
}

trait ProblemText: std::fmt::Debug {
    fn text(&self) -> String;
    fn is_unrecognised(&self) -> bool;
}

impl ProblemText for Problem {
    fn is_unrecognised(&self) -> bool {
        matches!(self.code, crate::api::types::ProblemCode::Unrecognised(_))
    }

    fn text(&self) -> String {
        format!("{}: {}. {}", self.title, self.detail, self.fix)
    }
}

impl ProblemText for EventProblem {
    fn is_unrecognised(&self) -> bool {
        match self {
            Self::EventCursorExpiredProblem(_) => false,
            Self::Unrecognised(_) => true,
            Self::Problem(problem) => problem.is_unrecognised(),
        }
    }

    fn text(&self) -> String {
        match self {
            Self::EventCursorExpiredProblem(problem) => {
                format!("{}: {}. {}", problem.title, problem.detail, problem.fix)
            }
            Self::Problem(problem) => problem.text(),
            Self::Unrecognised(_) => {
                "the server sent a problem this CLI does not recognise; update the CLI".to_string()
            }
        }
    }
}

impl ProblemText for OAuthError {
    fn is_unrecognised(&self) -> bool {
        matches!(self.error, OAuthErrorCode::Unrecognised(_))
    }

    fn text(&self) -> String {
        self.error_description.to_string()
    }
}

fn problem_text(problem: &Problem) -> String {
    problem.text()
}

fn sensitive_header(value: &str, name: &str) -> Result<reqwest::header::HeaderValue> {
    let mut header = reqwest::header::HeaderValue::from_str(value)
        .map_err(|_| anyhow::anyhow!("{name} holds characters a header cannot carry; set it from the tofu output"))?;
    header.set_sensitive(true);
    Ok(header)
}

fn proof_tenant_id(client_id: &str) -> Result<crate::api::types::EntityId> {
    let hex = bundle::sha256(format!("tenant:{client_id}").as_bytes());
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
    .parse()
    .map_err(|error| anyhow::anyhow!("the proof tenant id is no entity id: {error}"))
}

async fn approve_with_service_token(endpoint: &str, proof: &CliProofCredentials, user_code: &str) -> Result<()> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        "cf-access-client-id",
        sensitive_header(&proof.client_id, "TUMPEL_PROOF_CLIENT_ID")?,
    );
    headers.insert(
        "cf-access-client-secret",
        sensitive_header(&proof.client_secret, "TUMPEL_PROOF_CLIENT_SECRET")?,
    );
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(REQUEST_LIMIT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("building the HTTP client")?;
    let decision = DeviceApproval {
        user_code: sessions::parsed("code", user_code)?,
        tenant_id: proof_tenant_id(&proof.client_id)?,
    };
    answered(
        Client::new_with_client(endpoint, http)
            .device_flow_approve(&decision)
            .await,
        || format!("{endpoint}/v1/device/approve with the proof's service token"),
    )?;
    Ok(())
}

async fn login(endpoint: Option<String>, name: Option<String>) -> Result<()> {
    let proof = config::proof_credentials()?;
    let Some(endpoint) = endpoint
        .map(|value| value.trim_end_matches('/').to_string())
        .or(config::endpoint()?)
    else {
        bail!("pass --endpoint https://<your tumpel host>");
    };
    let client = Client::new(&endpoint).context("building the HTTP client")?;
    let device_name = name.unwrap_or_else(host_name);
    let request = DeviceCodeRequest {
        device_name: device_name
            .clone()
            .try_into()
            .map_err(|error| anyhow::anyhow!("--name {device_name:?} is not a device name: {error}"))?,
    };
    let started = match response(client.device_flow_start(&request).await, || {
        format!("{endpoint}/v1/device/code")
    })?
    .recognised()?
    {
        Ok(started) => started,
        Err(refusal) => {
            bail!("{endpoint} refused the sign-in: {}", refusal.error_description)
        }
    };
    match &proof {
        Some(proof) => {
            approve_with_service_token(&endpoint, proof, &started.user_code).await?;
            eprintln!("approved the code {} with the proof's service token", started.user_code);
        }
        None => eprintln!(
            "Open {} and enter the code {}\n(or open {})",
            started.verification_uri, started.user_code, started.verification_uri_complete
        ),
    }
    let deadline = Instant::now() + Duration::from_secs(started.expires_in.get().into());
    let mut interval = Duration::from_secs(started.interval.get().into());
    let poll = DeviceTokenRequest {
        device_code: started.device_code.clone(),
        grant_type: DeviceTokenRequestGrantType::UrnIetfParamsOauthGrantTypeDeviceCode,
    };
    loop {
        tokio::time::sleep(interval).await;
        if Instant::now() >= deadline {
            bail!("the code expired before it was approved; run tumpel login again");
        }
        match response(client.device_flow_token(&poll).await, || {
            format!("{endpoint}/v1/device/token")
        })?
        .recognised()?
        {
            Ok(granted) => {
                if matches!(granted.token_type, DeviceTokenTokenType::Unrecognised(_)) {
                    return Err(unrecognised_response(&endpoint).into());
                }
                let token = granted
                    .access_token
                    .to_string()
                    .try_into()
                    .map_err(|error| anyhow::anyhow!("the control plane issued an empty token: {error}"))?;
                let path = config::save_login(&CliCredentials {
                    endpoint: sessions::parsed("--endpoint", &endpoint)?,
                    token,
                })?;
                eprintln!("signed in; wrote {}", path.display());
                return Ok(());
            }
            Err(refusal) => match refusal.error {
                OAuthErrorCode::AuthorizationPending => {}
                OAuthErrorCode::SlowDown => interval += Duration::from_secs(5),
                OAuthErrorCode::AccessDenied => bail!("the sign-in was denied in the browser"),
                OAuthErrorCode::ExpiredToken => {
                    bail!("the code expired before it was approved; run tumpel login again")
                }
                _ => bail!("the device login failed: {}", refusal.error_description),
            },
        }
    }
}

const REQUEST_LIMIT: Duration = Duration::from_secs(15);
const SLOW_REQUEST_LIMIT: Duration = Duration::from_secs(45);

fn signed_in() -> Result<(CliCredentials, Client)> {
    signed_in_within(REQUEST_LIMIT)
}

fn signed_in_within(limit: Duration) -> Result<(CliCredentials, Client)> {
    let credentials = config::load_credentials()?;
    let mut headers = reqwest::header::HeaderMap::new();
    let mut authorization = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", *credentials.token))
        .context("the stored token is not a valid header value; run tumpel login")?;
    authorization.set_sensitive(true);
    headers.insert(reqwest::header::AUTHORIZATION, authorization);
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(limit)
        .build()
        .context("building the HTTP client")?;
    let client = Client::new_with_client(&credentials.endpoint, http);
    Ok((credentials, client))
}

fn newer_cli_version<'a>(running: &str, released: impl IntoIterator<Item = &'a str>) -> Result<Option<Version>> {
    let running = Version::parse(running).context("the running CLI version is invalid; reinstall the CLI")?;
    let mut latest: Option<Version> = None;
    for raw in released {
        let candidate = Version::parse(raw).with_context(|| {
            format!(
                "the current release carries invalid CLI version {raw:?}; ask the operator to publish a valid release"
            )
        })?;
        if latest.as_ref().is_none_or(|held| candidate > *held) {
            latest = Some(candidate);
        }
    }
    Ok(latest.filter(|latest| latest > &running))
}

async fn warn_on_version_skew() -> Result<()> {
    let running = env!("TUMPEL_RELEASE_VERSION");
    if running.starts_with("0.0.0-") {
        return Ok(());
    }
    let (credentials, client) = signed_in()?;
    let current = answered(client.releases_current().await, || {
        format!("{}/v1/releases/current", credentials.endpoint)
    })?;
    let latest = newer_cli_version(running, current.clis.iter().map(|cli| cli.cli_version.as_ref()))?;
    let Some(latest) = latest else {
        return Ok(());
    };
    eprintln!(
        "tumpel {running} is out of date; install {latest} with: curl -fsSL {}/v1/releases/install.sh | sh",
        credentials.endpoint
    );
    Ok(())
}

const UNRECOGNISED_RESPONSE_EXIT: u8 = 3;
const USAGE_EXIT: u8 = 2;

#[derive(Debug)]
struct UsageError(String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}
static UPDATE_MESSAGE_PRINTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
struct UnrecognisedResponse(String);

impl std::fmt::Display for UnrecognisedResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the server sent a response this CLI doesn't recognise, please update the CLI: curl -fsSL {}/v1/releases/install.sh | sh", self.0)
    }
}

impl std::error::Error for UnrecognisedResponse {}

fn unrecognised_response(call: &str) -> UnrecognisedResponse {
    UnrecognisedResponse(
        call.split_once("/v1/")
            .map_or(call, |(endpoint, _)| endpoint)
            .trim_end_matches('/')
            .to_string(),
    )
}

fn update_message(response: &UnrecognisedResponse) {
    if !UPDATE_MESSAGE_PRINTED.swap(true, Ordering::Relaxed) {
        eprintln!("{response}");
    }
}

enum ApiResponse<T, P> {
    Answer(T),
    Refusal(P),
    Unrecognised(UnrecognisedResponse, Option<serde_json::Value>),
}

impl<T, P: ProblemText> ApiResponse<T, P> {
    fn recognised(self) -> Result<Result<T, P>> {
        match self {
            Self::Answer(answer) => Ok(Ok(answer)),
            Self::Refusal(problem) => Ok(Err(problem)),
            Self::Unrecognised(response, _) => Err(response.into()),
        }
    }

    fn required(self) -> Result<T> {
        self.recognised()?
            .map_err(|problem| anyhow::anyhow!("{}", problem.text()))
    }
}

impl<T: Serialize, P: ProblemText> ApiResponse<T, P> {
    fn shown(self) -> Result<serde_json::Value> {
        match self {
            Self::Unrecognised(response, Some(value)) => {
                update_message(&response);
                Ok(value)
            }
            response => Ok(serde_json::to_value(response.required()?)?),
        }
    }
}

fn response<T: crate::api::ContainsUnrecognised, P: ProblemText + Send + Sync + 'static>(
    outcome: Result<ResponseValue<T>, Error<P>>,
    call: impl FnOnce() -> String,
) -> Result<ApiResponse<T, P>> {
    match outcome {
        Ok(answer) => {
            if answer.contains_unrecognised() {
                update_message(&unrecognised_response(&call()));
            }
            Ok(ApiResponse::Answer(answer.into_inner()))
        }
        Err(Error::ErrorResponse(problem)) if !problem.is_unrecognised() => {
            Ok(ApiResponse::Refusal(problem.into_inner()))
        }
        Err(Error::InvalidResponsePayload(body, _)) => {
            let printable = match serde_json::from_slice(&body) {
                Ok(value) if problem_fields(&value).is_none() => Some(value),
                Ok(_) | Err(_) => None,
            };
            Ok(ApiResponse::Unrecognised(unrecognised_response(&call()), printable))
        }
        Err(Error::ErrorResponse(_) | Error::UnexpectedResponse(_)) => {
            Ok(ApiResponse::Unrecognised(unrecognised_response(&call()), None))
        }
        Err(error) => Err(error).with_context(|| format!("calling {}", call())),
    }
}

fn answered<T: crate::api::ContainsUnrecognised, P: ProblemText + Send + Sync + 'static>(
    outcome: Result<ResponseValue<T>, Error<P>>,
    call: impl FnOnce() -> String,
) -> Result<T> {
    response(outcome, call)?.required()
}

fn shown<T: Serialize + crate::api::ContainsUnrecognised, P: ProblemText + Send + Sync + 'static>(
    outcome: Result<ResponseValue<T>, Error<P>>,
    call: impl FnOnce() -> String,
) -> Result<serde_json::Value> {
    response(outcome, call)?.shown()
}

fn problem_fields(value: &serde_json::Value) -> Option<String> {
    let field = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
    Some(format!("{}: {}. {}", field("title")?, field("detail")?, field("fix")?))
}

fn print_json(value: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

async fn whoami() -> Result<()> {
    let (credentials, client) = signed_in()?;
    let whoami = shown(client.identity_whoami().await, || {
        format!("{}/v1/whoami", credentials.endpoint)
    })?;
    print_json(&whoami)
}

async fn devices(command: DevicesCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        DevicesCommand::List => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/devices"), async |after| {
                client.devices_list(after, None, None, None, None).await
            })
            .await?,
        ),
        DevicesCommand::Revoke { device_id } => {
            let id = device_id
                .clone()
                .try_into()
                .map_err(|error| anyhow::anyhow!("{device_id:?} is not a device id: {error}"))?;
            answered(client.devices_revoke(&id).await, || {
                format!("{endpoint}/v1/devices/{device_id}")
            })?;
            eprintln!("revoked {device_id}");
            Ok(())
        }
    }
}

async fn host(command: HostCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        HostCommand::MintToken { expires_in } => {
            let body = EnrolmentTokenMint {
                expires_in_seconds: expires_in,
            };
            let minted = answered(client.enrolment_tokens_mint(&body).await, || {
                format!("{endpoint}/v1/enrolment-tokens")
            })?;
            println!("{}", minted.token);
            eprintln!(
                "The token on stdout enrols one host until {}, and is shown only now.\nOn the new x86_64 host, run this with the token on stdin; it downloads the supervisor, installs it and enrols the host:\n  {}\nFor example: tumpel host mint-token | ssh <host> '{}'",
                minted.enrolment_token.expires_at.to_rfc3339(),
                minted.install_command,
                minted.install_command
            );
            Ok(())
        }
        HostCommand::ListTokens => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/enrolment-tokens"), async |after| {
                client.enrolment_tokens_list(after, None, None, None).await
            })
            .await?,
        ),
        HostCommand::RevokeToken { enrolment_token_id } => {
            let id = sessions::id("enrolment_token_id", &enrolment_token_id)?;
            answered(client.enrolment_tokens_revoke(&id).await, || {
                format!("{endpoint}/v1/enrolment-tokens/{enrolment_token_id}")
            })?;
            eprintln!("revoked {enrolment_token_id}");
            Ok(())
        }
        HostCommand::List => resources::host_list(&client).await,
        HostCommand::ListUsage => print_json(
            &crate::list_pages::read(&format!("{endpoint}/v1/hosts/usage"), async |after| {
                client.hosts_list_usage(after, None, None, None).await
            })
            .await?,
        ),
        HostCommand::Get { host_id } => resources::host_get(&client, host_id).await,
        HostCommand::SetLabels { host_id, labels } => resources::host_set_labels(host_id, labels).await,
        HostCommand::PatchLabels { host_id, add, remove } => resources::host_patch_labels(host_id, add, remove).await,
        HostCommand::Patch {
            host_id,
            name,
            memory_oversubscription_percent,
            disk_oversubscription_percent,
            placement,
        } => {
            resources::host_patch(
                &client,
                host_id,
                name,
                memory_oversubscription_percent,
                disk_oversubscription_percent,
                placement,
            )
            .await
        }
        HostCommand::Revoke { host_id } => {
            let id = host_id
                .clone()
                .try_into()
                .map_err(|error| anyhow::anyhow!("{host_id:?} is not a host id: {error}"))?;
            print_json(&shown(client.hosts_revoke(&id).await, || {
                format!("{endpoint}/v1/hosts/{host_id}/revoke")
            })?)
        }
        HostCommand::Remove { host_id } => {
            let id = resources::entity_id(&host_id, "host")?;
            eprint!("Remove host {host_id}? It is revoked, then deleted with its tokens, usage and labels. [y/N] ");
            let mut answer = String::new();
            std::io::stdin()
                .read_line(&mut answer)
                .context("reading the answer to the remove question from stdin")?;
            if !answer.ends_with('\n') || !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                bail!("host {host_id} was not removed; answer y to remove it");
            }
            answered(client.hosts_remove(&id).await, || {
                format!("{endpoint}/v1/hosts/{host_id}")
            })?;
            eprintln!("removed host {host_id}");
            Ok(())
        }
    }
}

async fn release(command: ReleaseCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        ReleaseCommand::Current => print_json(&shown(client.releases_current().await, || {
            format!("{endpoint}/v1/releases/current")
        })?),
    }
}

async fn github(command: GithubCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        GithubCommand::Start => {
            let started = answered(client.git_hub_connections_start(None, None).await, || {
                format!("{endpoint}/v1/github-connection/start")
            })?;
            println!("{}", started.install_url);
            eprintln!(
                "Open that URL in a browser signed in to Cloudflare Access as you, and install the App before {}.",
                started.expires_at.to_rfc3339()
            );
            Ok(())
        }
        GithubCommand::Get => print_json(&shown(client.git_hub_connections_get().await, || {
            format!("{endpoint}/v1/github-connection")
        })?),
        GithubCommand::List => print_json(
            &crate::list_pages::read(
                &format!("{endpoint}/v1/github-connection/installations"),
                async |after| {
                    client
                        .git_hub_connections_list(None, after, None, None, None, None)
                        .await
                },
            )
            .await?,
        ),
        GithubCommand::Delete { installation_id } => {
            let installation = sessions::parsed("installation_id", &installation_id)?;
            answered(client.git_hub_connections_delete(&installation).await, || {
                format!("{endpoint}/v1/github-connection/installations/{installation_id}")
            })?;
            eprintln!(
                "removed GitHub App installation {installation_id}; uninstall the App on GitHub to remove it there too"
            );
            Ok(())
        }
        GithubCommand::ListRepositories => print_json(
            &crate::list_pages::read(
                &format!("{endpoint}/v1/github-connection/repositories"),
                async |after| {
                    client
                        .git_hub_connections_list_repositories(after, None, None, None, None, None)
                        .await
                },
            )
            .await?,
        ),
        GithubCommand::ListIssues { owner, name } => {
            let login = sessions::parsed("owner", &owner)?;
            let repository = sessions::parsed("name", &name)?;
            print_json(
                &crate::list_pages::read(
                    &format!("{endpoint}/v1/github-connection/repositories/{owner}/{name}/issues"),
                    async |after| {
                        client
                            .git_hub_connections_list_issues(&login, &repository, after, None, None, None, None)
                            .await
                    },
                )
                .await?,
            )
        }
    }
}

async fn tenant_config(command: ConfigCommand) -> Result<()> {
    match command {
        ConfigCommand::Validate { file } => {
            let config = tenant_config::parse(&file)?;
            bundle::read(&file, &config)?;
            eprintln!(
                "{} matches the TenantConfig schema and every persona file it names is readable",
                file.display()
            );
            Ok(())
        }
        ConfigCommand::Plan { file } => {
            let (_, client) = signed_in()?;
            tenant_config::print_plan(&tenant_config::plan(&client, &file, |name| std::env::var(name).ok()).await?);
            Ok(())
        }
        ConfigCommand::Apply { file } => {
            let (_, client) = signed_in()?;
            let applied = tenant_config::apply(&client, &file, |name| std::env::var(name).ok()).await?;
            tenant_config::print_plan(&applied);
            eprintln!("applied {} changes", applied.changes.len());
            Ok(())
        }
        ConfigCommand::Get { path } => config_path::get(&path).await,
        ConfigCommand::Set { path, value, stdin } => config_path::set(&path, value, stdin).await,
        ConfigCommand::Delete { path } => config_path::delete(&path).await,
        ConfigCommand::Init { file } => {
            let (credentials, client) = signed_in()?;
            let live = tenant_config::live(&client).await?;
            let mut config = tenant_config::starter(&live, &credentials.endpoint)?;
            config.session_lifecycle = lifecycle::exported(&client).await?;
            tenant_config::write_new(&file, &config)?;
            eprintln!(
                "wrote {}; export the environment variables its secret sets name, and put each persona file's bytes at the from path it names, before tumpel config apply",
                file.display()
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("tumpel: starting the async runtime failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = runtime.block_on(async {
        let local = matches!(
            &cli.command,
            Command::Login { .. }
                | Command::Config {
                    command: ConfigCommand::Validate { .. }
                }
        );
        if !local {
            match warn_on_version_skew().await {
                Ok(()) => {}
                Err(error) if error.is::<UnrecognisedResponse>() => return Err(error),
                Err(error) => {
                    eprintln!("tumpel: checking for a CLI update failed: {error:#}; the command will continue");
                }
            }
        }
        match cli.command {
            Command::Login { endpoint, name } => login(endpoint, name).await,
            Command::Whoami => whoami().await,
            Command::Tenants => members::tenants().await,
            Command::Member { command } => members::member(command).await,
            Command::Invitation { command } => members::invitation(command).await,
            Command::Devices { command } => devices(command).await,
            Command::Host { command } => host(command).await,
            Command::Limits { command } => limits::limits(command).await,
            Command::DeploymentLimits { command } => limits::deployment_limits(command).await,
            Command::SessionLifecycle { command } => lifecycle::lifecycle(command).await,
            Command::SubscriptionSettings { command } => subscriptions::settings(command).await,
            Command::Harness { command } => resources::harnesses(command).await,
            Command::Release { command } => release(command).await,
            Command::Persona { command } => resources::personas(command).await,
            Command::Arbiter { command } => arbiters::arbiter(command).await,
            Command::Ruling { command } => arbiters::ruling(command).await,
            Command::Connector { command } => connectors::connector(command).await,
            Command::SecretSet { command } => resources::secret_sets(command).await,
            Command::Github { command } => github(command).await,
            Command::Config { command } => tenant_config(command).await,
            Command::Session { command } => sessions::session(command).await,
            Command::Crew { command } => crews::crew(command).await,
            Command::Subscription { command } => subscriptions::subscription(command).await,
            Command::Trigger { command } => triggers::trigger(command).await,
            Command::Turn { command } => sessions::turn(command).await,
            Command::Events { command } => events::events(command).await,
            Command::Transcript { command } => sessions::transcript(command).await,
            Command::Snapshot { command } => sessions::snapshot(command).await,
            Command::Metrics { command } => metrics::metrics(command).await,
            Command::PrebuildConfiguration { command } => prebuilds::prebuild_configuration(command).await,
            Command::PrebuildSettings { command } => prebuilds::prebuild_settings(command).await,
            Command::Prebuild { command } => prebuilds::prebuild(command).await,
            Command::PrebuildTemplate { command } => prebuilds::prebuild_template(command).await,
            Command::ClaudeSetup { command } => claude_setups::claude_setup(command).await,
            Command::Openrouter { command } => openrouter::openrouter(command).await,
            Command::Mistral { command } => mistral::mistral(command).await,
            Command::Vibe { command } => sessions::vibe(command).await,
            Command::OauthGrant { command } => connections::oauth_grant(command).await,
            Command::Connection { command } => connections::connection(command).await,
        }
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Some(response) = error.downcast_ref::<UnrecognisedResponse>() {
                update_message(response);
                return ExitCode::from(UNRECOGNISED_RESPONSE_EXIT);
            }
            if let Some(refusal) = error.downcast_ref::<UsageError>() {
                eprintln!("tumpel: {refusal}");
                return ExitCode::from(USAGE_EXIT);
            }
            eprintln!("tumpel: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::Whoami;

    #[test]
    fn every_command_parses_without_a_clashing_flag_or_group() {
        <Cli as clap::CommandFactory>::command().debug_assert();
    }

    #[test]
    fn prints_an_answer_that_lacks_a_field_this_cli_expects() {
        let body = r#"{"tenant":{"tenantId":"7d0f0b8e-0000-4000-8000-000000000001"}}"#;
        let error = serde_json::from_str::<Whoami>(body).unwrap_err();
        let outcome: Result<ResponseValue<Whoami>, Error<Problem>> =
            Err(Error::InvalidResponsePayload(body.as_bytes().to_vec().into(), error));
        assert_eq!(
            shown(outcome, String::new).unwrap(),
            serde_json::json!({"tenant": {"tenantId": "7d0f0b8e-0000-4000-8000-000000000001"}})
        );
    }

    #[test]
    fn prints_scalar_answers_this_cli_cannot_decode() {
        for body in ["null", r#""future response""#, "42", "true", "false"] {
            let error = serde_json::from_str::<Whoami>(body).unwrap_err();
            let outcome: Result<ResponseValue<Whoami>, Error<Problem>> =
                Err(Error::InvalidResponsePayload(body.as_bytes().to_vec().into(), error));
            assert_eq!(
                shown(outcome, String::new).unwrap(),
                serde_json::from_str::<serde_json::Value>(body).unwrap()
            );
        }
    }

    #[test]
    fn fails_on_a_problem_this_cli_cannot_decode() {
        let body =
            r#"{"code":"HostRetired","title":"Host retired","detail":"The host left the pool","fix":"Enrol it again"}"#;
        let error = serde_json::from_str::<Whoami>(body).unwrap_err();
        let outcome: Result<ResponseValue<Whoami>, Error<Problem>> =
            Err(Error::InvalidResponsePayload(body.as_bytes().to_vec().into(), error));
        assert_eq!(
            shown(outcome, || "https://example.test/v1/whoami".to_string()).unwrap_err().to_string(),
            "the server sent a response this CLI doesn't recognise, please update the CLI: curl -fsSL https://example.test/v1/releases/install.sh | sh"
        );
    }

    #[test]
    fn required_responses_stop_on_printable_but_undecodable_answers() {
        let outcome: ApiResponse<(), Problem> = ApiResponse::Unrecognised(
            unrecognised_response("https://example.test/v1/device/token"),
            Some(serde_json::json!({"access_token": {"future": true}})),
        );
        let error = outcome.required().unwrap_err();
        assert!(error.is::<UnrecognisedResponse>());
        assert_eq!(error.to_string(), "the server sent a response this CLI doesn't recognise, please update the CLI: curl -fsSL https://example.test/v1/releases/install.sh | sh");
    }

    #[test]
    fn unreadable_payloads_stop_with_the_update_instruction() {
        let body = b"not JSON";
        let outcome: Result<ResponseValue<()>, Error<Problem>> = Err(Error::InvalidResponsePayload(
            body.to_vec().into(),
            serde_json::from_slice::<()>(body).unwrap_err(),
        ));
        let error = response(outcome, || "https://example.test/v1/sessions".to_string())
            .unwrap()
            .shown()
            .unwrap_err();
        assert!(error.is::<UnrecognisedResponse>());
    }

    #[test]
    fn unknown_refusals_stop_with_the_update_instruction() {
        let outcome: Result<ResponseValue<()>, Error<Problem>> = Err(Error::ErrorResponse(ResponseValue::new(
            Problem {
                code: crate::api::types::ProblemCode::Unrecognised("FutureRefusal".to_string()),
                title: "Future refusal".parse().unwrap(),
                detail: "future detail".parse().unwrap(),
                fix: "future fix".parse().unwrap(),
            },
            reqwest::StatusCode::BAD_REQUEST,
            reqwest::header::HeaderMap::new(),
        )));
        let error = response(outcome, || "https://example.test/v1/sessions".to_string())
            .unwrap()
            .recognised()
            .unwrap_err();
        assert!(error.is::<UnrecognisedResponse>());
    }

    #[test]
    fn known_refusals_keep_their_explanation() {
        let outcome: ApiResponse<(), Problem> = ApiResponse::Refusal(Problem {
            code: crate::api::types::ProblemCode::GitHubAppPermissionMissing,
            title: "Permission missing".parse().unwrap(),
            detail: "cannot read the repository".parse().unwrap(),
            fix: "grant access".parse().unwrap(),
        });
        assert_eq!(
            outcome.required().unwrap_err().to_string(),
            "Permission missing: cannot read the repository. grant access"
        );
    }

    #[test]
    fn known_answers_keep_their_value() {
        let outcome: Result<ResponseValue<bool>, Error<Problem>> = Ok(ResponseValue::new(
            true,
            reqwest::StatusCode::OK,
            reqwest::header::HeaderMap::new(),
        ));
        assert_eq!(
            response(outcome, || panic!("a known answer needs no update instruction"))
                .unwrap()
                .shown()
                .unwrap(),
            serde_json::json!(true)
        );
    }

    fn parses(args: &[&str]) -> bool {
        Cli::try_parse_from(["tumpel"].into_iter().chain(args.iter().copied())).is_ok()
    }

    const PERSONA: [&str; 9] = [
        "persona",
        "create",
        "--name",
        "dev",
        "--harness",
        "ClaudeCode",
        "--secret-set-id",
        "5a8c0b0e-0000-4000-8000-000000000001",
        "--persona-file=a=b",
    ];

    #[test]
    fn persona_create_needs_connectors_or_an_explicit_none() {
        assert!(!parses(&PERSONA));
        assert!(parses(&[&PERSONA[..], &["--no-connectors"]].concat()));
        assert!(parses(
            &[&PERSONA[..], &["--connector", "a", "--connector", "b"]].concat()
        ));
        assert!(!parses(
            &[&PERSONA[..], &["--connector", "a", "--no-connectors"]].concat()
        ));
    }

    #[test]
    fn persona_create_takes_a_file_alone() {
        assert!(parses(&["persona", "create", "--file", "f.json"]));
        assert!(!parses(&["persona", "create", "--file", "f.json", "--connector", "a"]));
        assert!(!parses(&[
            "persona",
            "create",
            "--file",
            "f.json",
            "--idle-seconds",
            "30"
        ]));
    }

    #[test]
    fn events_wait_and_follow_take_several_sessions() {
        assert!(parses(&[
            "events",
            "wait",
            "--timeout-seconds",
            "5",
            "--session-id",
            "s1",
            "--session-id",
            "s2"
        ]));
        assert!(parses(&[
            "events",
            "follow",
            "--session-id",
            "s1",
            "--session-id",
            "s2"
        ]));
    }

    #[test]
    fn trigger_create_takes_a_file_alone() {
        assert!(parses(&["trigger", "create", "--file", "trigger.json"]));
    }

    #[test]
    fn version_skew_uses_semver_order_and_ignores_older_or_equal_releases() {
        assert_eq!(
            newer_cli_version("0.3.0", ["0.3.0", "0.4.0-rc.1", "0.3.9"]).unwrap(),
            Some(Version::parse("0.4.0-rc.1").unwrap())
        );
        assert_eq!(newer_cli_version("1.0.0", ["1.0.0-rc.44"]).unwrap(), None);
        assert_eq!(newer_cli_version("1.0.0-rc.44", ["1.0.0-rc.44"]).unwrap(), None);
        assert!(newer_cli_version("0.3.0", ["not-a-version"]).is_err());
    }

    #[test]
    fn persona_update_takes_tumpel_mcp_as_a_change_and_conflicts_with_a_file() {
        for value in ["true", "false"] {
            assert!(parses(&["persona", "update", "p1", "--tumpel-mcp", value]));
        }
        assert!(!parses(&["persona", "update", "p1", "--tumpel-mcp"]));
        assert!(!parses(&["persona", "update", "p1", "--tumpel-mcp", "yes"]));
        assert!(!parses(&[
            "persona",
            "update",
            "p1",
            "--file",
            "f.json",
            "--tumpel-mcp",
            "false"
        ]));
    }

    #[test]
    fn persona_update_takes_connectors_alone_or_an_explicit_none() {
        assert!(parses(&["persona", "update", "p1", "--connector", "a"]));
        assert!(parses(&["persona", "update", "p1", "--no-connectors"]));
        assert!(!parses(&[
            "persona",
            "update",
            "p1",
            "--connector",
            "a",
            "--no-connectors"
        ]));
        assert!(!parses(&[
            "persona",
            "update",
            "p1",
            "--file",
            "f.json",
            "--no-connectors"
        ]));
    }

    #[test]
    fn a_connector_secret_is_never_an_argument() {
        assert!(parses(&["connector", "set-token", "c1", "--stdin"]));
        assert!(!parses(&["connector", "set-token", "c1", "--token", "secret"]));
        assert!(!parses(&["connector", "set-token", "c1", "secret"]));
    }
}
