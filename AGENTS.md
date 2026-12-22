# Agent rules

Always follow `rules/errors.md` and `rules/coding-standards.md`.

- When writing Rust, follow `rules/rust.md`.
- When writing or changing a test, follow `rules/tests.md`.
- When committing or opening a pull request, follow `rules/commits-and-prs.md`.
- When writing text a user reads, docs, an issue or a PR body, follow `rules/writing.md`.
- Decode a response the CLI only prints with `shown`, so an answer from an older control plane that lacks a newer field still prints.
- The build generates the API client and types with progenitor from the `openapi.json` of one tumpel/protocol release, pinned by version and sha256 digest in `build.rs`. Move to a newer release by changing both.

## Commands

- Never run `cargo build`, `cargo test`, `cargo clippy` or `cargo check` locally, including through recipes. Push your branch, let CI run Rust checks in a release profile, and read the results on the pull request.
- `just check` checks comments, secrets and formatting, and runs the script tests. `just fix` formats.
- Releases are mechanical; never bump the version in `Cargo.toml`, tag or publish by hand. A merge to `main` that changes a shipped file publishes a GitHub pre-release `vX.Y.Z-rc.N`, versioned from the conventional commit types (breaking major, `feat` minor, `fix` and `perf` patch). Only the manual `promote` workflow ships a release candidate as the stable GitHub release `vX.Y.Z`. A rerun releases the same version.

## Server compatibility

Route every API result through the shared response adapter. The server can return values this CLI does not know. Never panic or show a raw decode error for an unknown enum, field shape, status or body. Print the update message and the endpoint's install command once per invocation. Keep working when the response can still be displayed; otherwise exit with code 3. The adapter checks every decoded answer, and a command fails on an unrecognised value only when it uses that value to build a write or cannot read the page.
