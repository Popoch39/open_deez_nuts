# Contributing to odn

Thanks for wanting to help. `odn` is a small, unofficial terminal player for
paying Deezer subscribers; contributions that keep it lean and respectful of
Deezer's service are very welcome.

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Bugs and ideas** go in [GitHub Issues](https://github.com/Popoch39/open_deez_nuts/issues/new/choose),
  using the matching template. Search first: it may already be reported.
- **Security problems** (a leaked ARL, the decryption key ending up somewhere
  it should not, …) must not be reported in a public issue: see
  [SECURITY.md](SECURITY.md).
- For anything bigger than a small fix, open an issue first so we can agree on
  the approach before you spend time on it.

## The guardrails

Every change must keep the five guardrails of
[ADR 0002](docs/adr/0002-private-deezer-api-under-guardrails.md). Pull requests
that break one of them will not be merged:

1. The stream decryption key is never committed to the repository.
2. No audio is ever written to disk ([ADR 0001](docs/adr/0001-streaming-only-no-offline-audio.md)).
3. Every Listen is reported to Deezer.
4. Requests to Deezer are rate-limited.
5. Only paying accounts can sign in.

Prefer Deezer's public API; add to the private API surface only for what the
public one cannot do.

## Setting up

You need a Rust toolchain and, on Linux, the ALSA headers (`libasound2-dev`
on Debian/Ubuntu, `alsa-lib` on Arch) because `cpal` links against them.

```sh
git clone https://github.com/Popoch39/open_deez_nuts
cd open_deez_nuts
cargo run
```

Running the app needs the ARL of a paid Deezer account. The tests do not.

## Checks

CI runs these, in this order; run them before opening a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

CI runs the tests with no network access. A test must never reach the real
Deezer or need an ARL: the application tests in `tests/app/` drive the real
`App` headlessly against recorded responses in `tests/fixtures/deezer/`.

## Writing code

- **English only**: identifiers, comments, tests, commit messages and docs.
- **Use the domain words** from [GLOSSARY.md](GLOSSARY.md) (Listener, Track,
  Listen, Mix, Queue, Cover, …) and avoid the ones it lists under _Avoid_.
- **Keep the layering**: `deezer`, `player` and `queue` never depend on the
  UI. `tests/module_boundaries.rs` checks it.
- **Never block the UI**: network work runs on the tokio runtime and reports
  back as a `Completion`.
- **Fix a bug test-first**: a failing test that reproduces it, then the fix.
- **Name tests as sentences** describing the behaviour, e.g.
  `the_deezer_fixture_server_answers_unknown_routes_with_not_found`.
- **Comments say why**, not what.
- Keep the diff focused: no unrelated refactors, and ask in the issue before
  adding a dependency.

## Pull requests

- One topic per pull request, branched from `main`.
- Commit messages are short and in the imperative, describing the behaviour
  ("Cap searches at 300 a day, counted across launches").
- Link the issue the pull request closes (`Closes #123`).
- Fill in the pull request template; CI must be green.

## Licence

By contributing, you agree that your contributions are licensed under the
[MIT licence](LICENSE) of the project.
