default:
    @just --list

fix:
    cargo fmt

comments-check:
    node npm-scripts/comments-check.mjs

secrets-check:
    node npm-scripts/secrets-check.mjs

clippy:
    cargo clippy --profile ci --all-targets -- -D warnings

fmt-check:
    cargo fmt --check

check: comments-check secrets-check clippy fmt-check

test:
    cargo test --profile ci
