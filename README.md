<p align="center"><img src="doc/assets/mascot.svg" alt="The tumpel salamander" width="160"></p>

# tumpel

The command line client for tumpel. It signs a terminal in to a control plane, applies a tenant config and drives sessions, hosts and connections through the public API.

## Install

Your control plane serves an install script that installs the CLI version it runs:

```sh
curl -fsSL https://<your tumpel host>/v1/releases/install.sh | sh
```

Each release on GitHub carries a static Linux binary, `tumpel-x86_64-linux`, and its `.sha256`, at `https://github.com/tumpel/cli/releases/download/v<version>/tumpel-x86_64-linux`.

## Releases

Only a change to the crate makes a new version: its sources, `Cargo.toml`, `Cargo.lock` or the build script. Docs, tests, CI and the Claude Code plugin never do. The conventional commits that changed those files since the latest stable tag pick the next version: a breaking change bumps major, `feat` bumps minor, and `fix` or `perf` bumps patch. Other types ride along with the next release.

- Release candidate: a push to `main` with such a change publishes the GitHub pre-release `vX.Y.Z-rc.N` with the binary, where `N` counts the commits since the latest stable tag.
- Stable release: a person runs the `promote` workflow and names one release candidate. It tags that commit `vX.Y.Z` and publishes the GitHub release as Latest. To ship several changes together, merge them and promote the last release candidate.

A failed run is rerun as it is and releases the same version: a rerun reuses the stable tag and finishes a draft release, and a published release is never overwritten.

## Sign in

```sh
tumpel login --endpoint https://<your tumpel host>
tumpel whoami
```

`tumpel --help` lists every command.

## Sessions

Pass `--spine-item <URL>` to `tumpel session start` to link the session to a tracker item. Use an HTTPS URL of at most 2,048 bytes with no username or password.

Each session has a `sessionId`, a UUID, and a friendly name of two lower-case words joined by one space, such as `wise owl`. The control plane draws the name at random when the session starts. No two sessions of a tenant that are not archived share a name. An archived session loses its name, and a later session may take it. A session without a name shows its `sessionId` in its place.

`tumpel session list`, `tumpel session get`, `tumpel session view` and `tumpel session start` print the session JSON on stdout and, on stderr, one line per session with its name beside its `sessionId`:

```text
wise owl (b7b0a2d1-e289-4871-bf74-580468420203)
```

Every command that takes a `sessionId` also takes the name. A name matches without regard to case. Quote it, because it contains a space:

```sh
tumpel session get "wise owl"
tumpel turn send "Wise Owl" --prompt "Run the tests"
```

Pass `--box-memory-mib` to `tumpel session start` or `tumpel session start-from-issue` when the work needs more or less memory than the persona gives. Change it later with `tumpel session patch`. `boxMemoryMib` in the session JSON is the memory of the next box:

```sh
tumpel session patch "wise owl" --box-memory-mib 6144
```

A box that is already up keeps its memory, so the change starts with the session's next box. To use it at once, stop the session, then send the next turn. A Queued session gets it for its first box.

To choose a number, list the turns of a day that used the most memory, in MiB and highest first. Leave room above it, because the number leaves out the file cache:

```sh
tumpel metrics turns turn.memory.used --from 2026-12-23T00:00:00+01:00 --to 2026-12-24T00:00:00+01:00 --order ValueDescending
```

When a turn ran out of memory because its box was full, that number is about the size of the box, not what the work needed. Give the next box clearly more with `tumpel session patch`, stop the session, then send the turn again.

Follow a crew by its tag. `tumpel session statuses` prints what each open session does now, its latest turn and how many turns wait. `tumpel session view` prints one session with the first 20 of its turns, snapshots, credential handovers, failed stops and triggers, and the conditions set on it:

```sh
tumpel session statuses --tag crew:docs
tumpel session view "wise owl"
```

`tumpel session set-wake-triggers` makes a session wait for events, such as the checks of a pull request. Write the triggers to a file:

```json
{
  "triggers": [
    {
      "source": {
        "kind": "GitHub",
        "event": "check_suite",
        "conditions": [
          { "field": "action", "values": ["completed"] },
          { "field": "check_suite.head_sha", "values": ["<sha>"] }
        ]
      },
      "prompt": "The checks ended with {{check_suite.conclusion}}. Read the pull request and act on it."
    }
  ]
}
```

Set them under a name for the thing the session waits for. The file replaces every trigger the session holds under that name, all or none. An empty `triggers` list removes them:

```sh
tumpel session set-wake-triggers "wise owl" pr-123 --file triggers.json
```

`tumpel session set-smart-subscriptions` lets a session with an active subscription choose what wakes it. It sets conditions on a session that one of its own turns started and that carries the crew tags of the subscription. Write up to 10 conditions to a file:

```json
{
  "conditions": [
    { "judge": "Arbiter", "arbiterId": "<arbiterId>", "condition": "The goal is met." },
    { "judge": "Regex", "pattern": "https://github\\.com/\\S+/pull/\\d+" }
  ]
}
```

Run the command inside a turn of the session that waits. It takes the started session, here `calm crow`:

```sh
tumpel session set-smart-subscriptions "calm crow" --file conditions.json
tumpel session view "calm crow"
```

After every finished turn of `calm crow`, each condition gets the verdict yes, no or unsure. A yes or an unsure wakes the waiting session with the verdicts. When every verdict is no, the finished turn does not wake it. It always wakes when `calm crow` fails, or stops and nothing starts it again. A subscription that lists `TurnCompleted` still wakes it after every finished turn, so leave that event out.

An `Arbiter` condition is one sentence that an arbiter of `tumpel arbiter list` answers with yes or no. The prompt and the goal of the judged session and the end of its transcript go to the model of that arbiter. A `Regex` condition matches the last answer of the finished turn. Its pattern uses RE2 syntax, which has no lookahead, lookbehind or backreferences.

The file replaces every condition set on that session, all or none. An empty `conditions` list removes them.

## Limits

Every limit has a soft and a hard value. Passing the soft value refuses nothing and leaves a signal. Past the hard value the control plane refuses the request. `tumpel limits get` prints the limits of your tenant. Its `signals` list names who passed a soft limit lately, with which calls or with how many wake-up triggers.

An Owner changes the limits of the tenant. Write only the limits to change to a file. Each one is complete, and a limit you leave out keeps its value:

```json
{
  "writes": {
    "soft": { "perMinute": 20, "burst": 50 },
    "hard": { "perMinute": 40, "burst": 90 }
  }
}
```

```sh
tumpel limits set --file limits.json
tumpel limits reset
```

A `usage` list replaces every usage budget of the tenant. It must name each budget of the ceiling, or of the Free preset for a Free tenant. Start from the `usage` list under `limits` that `tumpel limits get` prints. `tumpel limits reset` drops the tenant's own limits.

Two limits count the wake-up triggers that exist: `wakeTriggersPerSession` for one session and `wakeTriggersPerTenant` for all sessions of the tenant together. Schedule triggers do not count. Each value is a number from 1 to 1,000, and a file can hold one of the two or both:

```json
{
  "wakeTriggersPerSession": { "soft": 12, "hard": 20 },
  "wakeTriggersPerTenant": { "soft": 60, "hard": 100 }
}
```

A lower limit removes no trigger. A deployment that cannot change these two limits leaves them out of what `tumpel limits get` and `tumpel deployment-limits get` print.

Everyone reads the presets and the ceiling of the deployment with `tumpel deployment-limits get`. An operator changes them with `tumpel deployment-limits set --file`. That file holds the same limits under `free`, `configured` or `ceiling`. An operator is an Owner of the tenant that runs the deployment, signed in to that tenant. `tumpel whoami` shows `operator`.

## Prebuilds

A prebuild installs a repository's dependencies ahead of its sessions. Onboard a repository once. Tumpel then builds the branch, and with `--automatic-builds` it builds again after each push that changes the cache key files:

```sh
tumpel prebuild preview --repository https://github.com/acme/app --branch main
tumpel prebuild-configuration create --repository https://github.com/acme/app --branch main --automatic-builds
```

When the branch holds no devcontainer.json, pick a template and open a pull request that adds it:

```sh
tumpel prebuild-template list
tumpel prebuild-template open-pull-request --repository https://github.com/acme/app --template npm --version 1 --branch main
```

An Owner sets a configuration Inactive to pause it, or Active to build now, with `tumpel prebuild-configuration set-status`.

While a configuration fails, a new session of its repository is refused with the reason and the fix. Pass `--no-prebuild` to `tumpel session start` or `tumpel session start-from-issue` to start it on the plain base image. `tumpel session get` shows whether the session's box booted a prebuild: `Hit` when the install was skipped, `Miss` when it ran on top, and `None` with the reason when there was no prebuild.

## Mistral Vibe

A persona on the `MistralAgent` harness runs Mistral Vibe. Its secret set must hold `MISTRAL_API_KEY`.

Sign in to Mistral to store the key without copying it. Only an Owner starts a sign-in:

```sh
tumpel mistral sign-in --secret-set-id <secretSetId>
```

Open the `signInUrl` it prints and approve the sign-in on Mistral before `expiresAt`. Then read the sign-in until it is `Completed` or `Failed`. Each read moves it forward:

```sh
tumpel mistral get-sign-in <mistralSignInId>
```

The control plane stores the key as `MISTRAL_API_KEY` and replaces a key you pasted before. The key is never shown. To paste a key instead, pipe it on stdin:

```sh
tumpel secret-set set-member api-key <secretSetId> --name MISTRAL_API_KEY --provider Mistral --stdin < mistral-key.txt
```

Create a persona on that secret set. Add `--tumpel-mcp` so a subscribed session can call tumpel tools:

```sh
tumpel persona create --name vibe --harness MistralAgent --secret-set-id <secretSetId> --no-connectors --tumpel-mcp
```

`tumpel vibe start` takes the flags of `tumpel session start`. It reads the persona first and exits with code 2, without starting a session, when the persona does not run Mistral Vibe. Leave `--model` out to run the model in the persona's harness settings, then the harness's own default. To name one, pass `mistral-large-4-0` or `mistral-medium-3.5`:

```sh
tumpel vibe start --persona-id <personaId> --repository https://github.com/owner/name \
  --model mistral-medium-3.5 --prompt "Fix the failing test" --tag team:vibe
```

Give the session a subscription to keep it working through events of its crew:

```sh
tumpel subscription create --session-id "wise owl" --prompt "Review each pull request the crew opens" \
  --goal "Every crew pull request is reviewed" --event TurnCompleted --crew-tag team:vibe \
  --expires-at 2026-12-31T00:00:00Z
```

Leave `--event` out to give the subscription the default events of your tenant. Everyone reads them with `tumpel subscription-settings get`. An Owner replaces the whole list, and subscriptions that exist keep their own:

```sh
tumpel subscription-settings set --event QuestionAsked --event SubscriptionEnded --event StartRefused
```

An active subscription always hears that a turn or a session of its crew failed, that a session of its crew stopped and nothing starts it again, and that a trigger could not wake one. No event list switches these off.

Name a crew a foreman hands work to. Each `--member` is a persona, a model and the line that says what work it is for. Leave the model empty to run the persona's own. Left out, `--arbiter-id` lets the foreman pick the member itself:

```sh
tumpel crew create --name web --foreman-persona-id <personaId> \
  --member "<personaId>,claude-sonnet-5-5,Small UI fixes; cheap and fast" \
  --member "<personaId>,claude-opus-5-5,Hard bugs and refactors" \
  --member "<personaId>,,Docs"
```

## Arbiters

An arbiter is a decision model that answers one question about a state by picking one of your choices. It runs no session and no box. Its API key is an ApiKey member of a secret set. A key that `tumpel openrouter authorize` stores works as it is, with the OpenRouter provider. To paste a TypeSafe key instead, pipe it on stdin:

```sh
tumpel secret-set set-member api-key <secretSetId> --name TYPESAFE_API_KEY --provider TypeSafe --stdin < typesafe-key.txt
tumpel arbiter create --name judge --provider TypeSafe --model jev-latest --secret-set-id <secretSetId>
```

Ask it a question. Pass `--state-file` for a long state, or `--file` with a `RulingRequest` JSON file:

```sh
tumpel arbiter rule <arbiterId> --question "Should the turn run again?" --state "The box ran out of memory" \
  --choice "retry=The failure is transient" --choice "leave=The failure is in the code"
```

Once you know how the work went, record whether you followed the ruling:

```sh
tumpel ruling outcome <rulingId> --followed --result Succeeded --note "The retry passed"
```

## Claude Code plugin

The `tumpel` plugin tells Claude Code when a turn ends, a session goes idle or a host goes offline. It runs `tumpel events follow` for the whole session, so install the CLI and sign in first. Add it from Claude Code:

```text
/plugin marketplace add tumpel/cli
/plugin install tumpel@tumpel
```

The plugin starts in interactive sessions only.

## Development

Install [just](https://github.com/casey/just) and run `just check` to check comments, secrets and formatting. Push a branch and read the Rust check results on the pull request.

## Licence

Apache-2.0. See `LICENSE` and `NOTICE`.

## Server compatibility

The CLI prints one update message when the server sends a response it does not recognise. Printable JSON still appears on stdout. When the command cannot continue, it exits with code 3; other command failures use code 1 and argument errors use code 2.
