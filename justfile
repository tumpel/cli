default:
    @just --list

fix:
    cargo fmt

comments-check:
    node npm-scripts/comments-check.mjs

secrets-check:
    node npm-scripts/secrets-check.mjs

scripts-test:
    node --test --test-timeout=30000 npm-scripts/*.test.mjs

fmt-check:
    cargo fmt --check

check: comments-check secrets-check scripts-test fmt-check
