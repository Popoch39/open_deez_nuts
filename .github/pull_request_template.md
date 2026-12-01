## What and why

<!-- What this pull request changes, and the problem it solves. -->

Closes #

## How it was tested

<!-- New or changed tests, and anything checked by hand in the app. -->

## Checklist

- [ ] `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked` pass
- [ ] Tests need neither the network nor an ARL
- [ ] The [ADR 0002](https://github.com/Popoch39/open_deez_nuts/blob/main/docs/adr/0002-private-deezer-api-under-guardrails.md) guardrails still hold (no decryption key in the repo, no audio on disk, every Listen reported, requests rate-limited, paying accounts only)
- [ ] Code, comments and docs are in English and use the [GLOSSARY.md](https://github.com/Popoch39/open_deez_nuts/blob/main/GLOSSARY.md) terms
