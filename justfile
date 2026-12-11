default:
    @just --list

fix:
    cargo fmt

comments-check:
    node npm-scripts/comments-check.mjs

secrets-check:
    node npm-scripts/secrets-check.mjs

fmt-check:
    cargo fmt --check

check: comments-check secrets-check fmt-check
