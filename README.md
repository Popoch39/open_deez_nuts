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

## Signing in

On first launch `odn` asks for your ARL, the cookie Deezer keeps your session
in: sign in at deezer.com in a browser, open its developer tools, then
Storage › Cookies › `https://www.deezer.com`, and copy the value of the
cookie named `arl`.

The ARL is stored in `$XDG_DATA_HOME/odn/arl` (by default
`~/.local/share/odn/arl`), readable only by you and apart from the
configuration. To sign in without storing it, set `ODN_ARL` instead.
`odn logout` deletes the stored ARL.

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
