# odn

A terminal music player for paying Deezer subscribers, written in Rust.

> **Unofficial.** This project is not affiliated with, endorsed by, or
> connected to Deezer in any way. It relies on Deezer's private web API, which
> Deezer can change or block at any time (see
> [ADR 0002](docs/adr/0002-private-deezer-api-under-guardrails.md)).
>
> **A paid Deezer subscription is required.** Free accounts are refused.

`odn` only streams: no audio is ever written to disk
([ADR 0001](docs/adr/0001-streaming-only-no-offline-audio.md)), and every
Listen is reported to Deezer.

## Prerequisites

- A terminal with true colour support.
- A [Nerd Font](https://www.nerdfonts.com/) set as the terminal font. Icons
  have no ASCII fallback.
- A Rust toolchain (`cargo`).
- Linux is the only tested platform.

## Install

```sh
cargo install --git https://github.com/Popoch39/open_deez_nuts odn
```

Then run `odn`.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests never reach Deezer and need no ARL: they drive the application
headlessly against recorded responses in `tests/fixtures/deezer/`.

## Licence

MIT, see [LICENSE](LICENSE).
