# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Rust skills

Always load the Rust skills before writing or reviewing Rust in this repo: `rust-best-practices` for any Rust change, and `rust-async-patterns` as well whenever the change touches tokio, the background requests to Deezer, or anything crossing threads (player, media download, completions).

## Commands

What CI runs (`.github/workflows/ci.yml`), in order:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

- One test: `cargo test --test app <name_substring>` for the application tests (e.g. `cargo test --test app search::`), `cargo test --test <file> <name>` for the other files in `tests/` (`spectrum`, `stream_decryption`, `module_boundaries`, …).
- Building needs the ALSA headers (`libasound2-dev` / `alsa-lib`): `cpal` links against them.
- CI runs the tests in a network namespace with only loopback, so a test that reaches the real Deezer fails there. Tests must never need the network or an ARL.
- Run the app: `cargo run` (needs a paid Deezer ARL, prompted on first launch or via `ODN_ARL`); `cargo run -- logout` deletes the stored ARL.

## Releases

Users install the prebuilt binaries (`install.sh`, fed by `.github/workflows/release.yml`), so every change to the shipped app must reach a release, without being asked:

- A branch that changes what users get (code under `src/`, `Cargo.toml` dependencies, `install.sh`) bumps `version` in `Cargo.toml` following semver (patch for fixes, minor for features while in 0.x), then runs `cargo check` so `Cargo.lock` follows. Docs, tests or CI alone need no bump.
- Once it is merged into `main`, tag the merge commit and push the tag: `git tag vX.Y.Z origin/main && git push origin vX.Y.Z`. The tag must equal the `Cargo.toml` version, or the workflow fails.
- Then check the Release run (`gh run watch`) and that the release lists both `odn-*-linux-gnu.tar.gz` archives with their `.sha256` and `install.sh`.

## Architecture

`odn` is a single crate: a library (`src/lib.rs`) plus a thin binary (`src/main.rs`) that wires the real services and runs the frame loop.

- **Layering.** `deezer`, `player`, `queue` and `media_controls` must never depend on the UI (no `crate::ui`, no `ratatui`), so a daemon can be split out later. `tests/module_boundaries.rs` enforces this by scanning the sources.
- **`ui::App` is the hub.** It owns every piece of state and is driven by three calls from the main loop: `handle_event` (keys, paste), `update` (apply finished background work, feed the player, schedule requests) and `render`. The loop paces frames at 120 Hz.
- **No blocking in the UI.** Network work is spawned on a tokio runtime (`Services::runtime`) and reports back through an `std::sync::mpsc` channel of `Completion` values that `update` drains. Stale results are dropped by id (`LoadId`, `SearchId`, `QueueId`), so a later action overtakes an earlier one.
- **`Services`** (`src/ui/app.rs`) is the seam for everything external: clock, Deezer, player, runtime, stores, config path, image picker, Media Controls. `main.rs` wires the real ones; the test harness swaps in fixtures. Time always comes from the injected `Clock`, never `Instant::now()` directly in app logic, so tests can drive it.
- **Deezer layer** (`src/deezer/`): public API for search, Albums, Artists, Top Tracks, Covers; private API only for sign-in, Mix, media, Listen reports and the Library (Favorites and Playlists, which the public API cannot reach without OAuth) (ADR 0002). Requests are rate-limited (`rate_limit.rs`) and searches are capped per day (`src/search_cap.rs`, persisted). The stream decryption key is fetched from Deezer's web player at runtime and checked against a fingerprint, or supplied in config; it must never be committed.
- **Audio path:** `deezer` downloads and decrypts into `media::Media`, an in-memory growing buffer that playback can start reading before the download ends; `player` decodes it (symphonia), feeds an `AudioSink` (`SoundCard` via cpal in production) and exposes what is being heard for the Visualizer. Audio is never written to disk (ADR 0001).
- **Persistence** is limited to the config file (`src/config.rs`) and the files under `$XDG_DATA_HOME/odn/` (`arl`, volume, search times), created owner-only.
- **UI**: Tokyo Night true-colour palette in `src/ui/theme.rs` (reuse its constants and helpers); Nerd Font icons in `src/ui/icons.rs`, no ASCII fallback; the accent colour is derived from the current Cover (`accent.rs`).

## Tests

- `tests/app/` is one test binary (`main.rs` lists the modules; add a new feature module there). It drives the real `App` headlessly (`tests/app/support/`): key events in, `ratatui` `TestBackend` buffer out, a `ManualClock`, a local `FixtureServer` replaying recorded Deezer responses from `tests/fixtures/deezer/` and recording requests, and a `MemorySink` capturing audio. Synthetic media is generated in `support/media.rs`.
- Tests are named as sentences describing behaviour (`the_deezer_fixture_server_answers_unknown_routes_with_not_found`).

## Guardrails (ADR 0002)

Changes must keep all five: decryption key never in the repo, no audio on disk, every Listen reported to Deezer, requests rate-limited, only paying accounts can sign in. Prefer the public API; add to the private API surface only for what the public one cannot do.

## Agent skills

### Issue tracker

Issues live in GitHub Issues for `Popoch39/open_deez_nuts` (via `gh`). See `docs/agents/issue-tracker.md`.

### Triage labels

Default vocabulary: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`. Use the glossary's terms (Listener, Track, Listen, Mix, Queue, Cover, …) in code, comments and tests, and avoid the words it lists under _Avoid_.
