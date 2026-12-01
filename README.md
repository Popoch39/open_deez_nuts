<div align="center">

# odn

**A terminal music player for paying Deezer subscribers, written in Rust.**

Search the catalogue, open an Artist or an Album, and keep listening: when the
Queue runs out, a Mix picks up where it ended.

![odn playing a Track, with its Cover, a seek bar and the Visualizer](docs/screenshots/visualizer.gif)

</div>

> [!WARNING]
> **Unofficial.** This project is not affiliated with, endorsed by, or
> connected to Deezer in any way. It relies on Deezer's private web API, which
> Deezer can change or block at any time (see
> [ADR 0002](docs/adr/0002-private-deezer-api-under-guardrails.md)).
>
> **A paid Deezer subscription is required.** Free accounts are refused.

## Features

- **Search as you type**: Tracks, Artists and Albums in one list, with the
  selected result's Cover or Picture in a preview panel beside it.
- **Artists and Albums**: open an Artist for their Top Tracks and Albums, open
  an Album for its Tracks, play from any of them, or start a whole Artist.
- **Mix**: when the Queue runs out, Deezer's Mix seeded by the last Track
  takes over, so the music never stops.
- **Covers drawn in the terminal**, with the interface's accent colour taken
  from the Cover being played.
- **Visualizer**: a live spectrum of the audio the player itself produces.
- **Up to FLAC quality**, streamed only: no audio is ever written to disk
  ([ADR 0001](docs/adr/0001-streaming-only-no-offline-audio.md)).
- **Every Listen is reported to Deezer**, so it counts in your history and
  towards rights-holder payouts.
- **Keyboard only**, with the keys available at any moment listed at the
  bottom of the screen.
- **Media Controls**: the desktop's media keys, media widget and lock screen
  pause, resume and skip Tracks without going back to the terminal, and show
  the Track being played (MPRIS, on Linux desktops with a session bus).

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/search.png" alt="The search popup listing Tracks, with the selected Track's Cover in the preview panel"></td>
    <td width="50%"><img src="docs/screenshots/artist.png" alt="An opened Artist: their Top Tracks and Albums, with their Picture"></td>
  </tr>
  <tr>
    <td align="center"><b>Search</b>: results update as you type</td>
    <td align="center"><b>Artist</b>: Top Tracks and Albums</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/album.png" alt="An opened Album listing its Tracks, the one playing marked"></td>
    <td><img src="docs/screenshots/queue.png" alt="The Queue popup over the playback screen"></td>
  </tr>
  <tr>
    <td align="center"><b>Album</b>: its Tracks in order</td>
    <td align="center"><b>Queue</b>: what plays next</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/playback.png" alt="The playback screen in purple, the accent of a purple Cover"></td>
    <td><img src="docs/screenshots/playback_blue.png" alt="The playback screen in blue, the accent of a silver Cover"></td>
  </tr>
  <tr>
    <td align="center" colspan="2"><b>Now Playing</b>: the accent follows the Cover</td>
  </tr>
</table>

## Prerequisites

- A terminal with true colour support. Covers are sharpest in a terminal with
  an image protocol (Kitty, WezTerm, Ghostty, foot…); elsewhere they are drawn
  with half blocks.
- A [Nerd Font](https://www.nerdfonts.com/) set as the terminal font. Icons
  have no ASCII fallback.
- To build from source only: a Rust toolchain (`cargo`) and the ALSA headers
  (`alsa-lib` / `libasound2-dev`).
- Linux is the only tested platform.

## Install

### Prebuilt binary (Linux x86_64 and aarch64)

```sh
curl -fsSL https://raw.githubusercontent.com/Popoch39/open_deez_nuts/main/install.sh | sh
```

The script downloads the latest release, checks its SHA-256 and installs `odn`
to `~/.local/bin`. If that directory is not in your `PATH`, it says so: add
`export PATH="$HOME/.local/bin:$PATH"` to your shell's configuration.

The binary needs the ALSA library at runtime (`alsa-lib` / `libasound2`),
installed on almost every desktop Linux.

To install elsewhere or a given version, pass these to `sh`:

| Variable | Default | Example |
| --- | --- | --- |
| `ODN_INSTALL_DIR` | `~/.local/bin` | `ODN_INSTALL_DIR=~/bin` |
| `ODN_VERSION` | the latest release | `ODN_VERSION=v0.1.0` |

```sh
curl -fsSL https://raw.githubusercontent.com/Popoch39/open_deez_nuts/main/install.sh | ODN_INSTALL_DIR=~/bin sh
```

The script never uses `sudo`: for a system directory such as
`/usr/local/bin`, pipe it to `sudo env ODN_INSTALL_DIR=/usr/local/bin sh`.

To update, run the same command again. To uninstall, delete the binary
(`rm ~/.local/bin/odn`), and `~/.local/share/odn` and `~/.config/odn` with it
to forget the ARL and the settings.

The archives and their checksums are also on the
[releases page](https://github.com/Popoch39/open_deez_nuts/releases).

### From source

On other platforms or architectures, build it with Cargo, which needs a Rust
toolchain and the ALSA headers (`alsa-lib` / `libasound2-dev`):

```sh
cargo install --git https://github.com/Popoch39/open_deez_nuts odn
```

Then run `odn`.

## Signing in

<img src="docs/screenshots/sign_in.png" alt="The sign-in screen asking for an ARL" width="60%" align="right">

On first launch `odn` asks for your ARL, the cookie Deezer keeps your session
in: sign in at deezer.com in a browser, open its developer tools, then
Storage › Cookies › `https://www.deezer.com`, and copy the value of the
cookie named `arl`.

The ARL is stored in `$XDG_DATA_HOME/odn/arl` (by default
`~/.local/share/odn/arl`), readable only by you and apart from the
configuration. To sign in without storing it, set `ODN_ARL` instead.
`odn logout` deletes the stored ARL.

<br clear="right">

## Keys

| Key | Action |
| --- | --- |
| `/` | Open the search |
| `Space` | Pause or resume |
| `←` `→` / `h` `l` | Seek backward or forward |
| `n` / `p` | Next or previous Track |
| `+` / `-` | Volume up or down |
| `u` | Show the Queue |
| `q` | Quit |

In the search popup:

| Key | Action |
| --- | --- |
| `↑` `↓` (`j` `k` in the results) | Select |
| `Enter` | Play a Track, open an Artist or an Album |
| `s` | Start the opened Artist |
| `Tab` | Switch between the field and the results |
| `Esc` | Back, or close |

## Searching

Results update as you type, once typing pauses. To stay well clear of what
Deezer tolerates (a third-party client was reported blocked after a few
hundred searches a day), `odn` sends at most 10 catalogue requests every
10 seconds and at most 300 searches in any 24 hours. A search is one query
sent, whatever it finds; opening an Artist or an Album does not count. Once
the 300 are used, the search popup says when the next search becomes
available and sends nothing until then.

So that the count carries over between launches, the times of the searches
sent in the last 24 hours, and nothing else (no query, nothing about your
account), are kept in `$XDG_DATA_HOME/odn/searches` (by default
`~/.local/share/odn/searches`), readable only by you.

## Configuration

`odn` works without any configuration. The optional file is
`$XDG_CONFIG_HOME/odn/config.toml` (by default `~/.config/odn/config.toml`);
it never holds the ARL, so it can be shared safely.

```toml
# The best quality to play Tracks in: "flac" (the default), "mp3_320" or "mp3_128".
max_quality = "mp3_320"
```

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Pushing a tag `vX.Y.Z` matching the version in `Cargo.toml` builds the Linux
binaries and publishes them as a GitHub release.

The tests never reach Deezer and need no ARL: they drive the application
headlessly against recorded responses in `tests/fixtures/deezer/`.

The words used across the code and the docs (Listener, Track, Listen, Mix,
Queue, Cover…) are defined in [GLOSSARY.md](GLOSSARY.md), and the decisions
behind the project are in [`docs/adr/`](docs/adr/).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately, as
described in [SECURITY.md](SECURITY.md).

## Licence

MIT, see [LICENSE](LICENSE).
