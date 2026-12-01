# Full playback through Deezer's private API, under five guardrails

Deezer's official API only serves 30-second previews, new application registration is suspended, and the developer terms forbid on-demand streaming applications, so there is no sanctioned way to build this player. We use Deezer's private web API (sign-in with the Listener's ARL, the internal gateway, encrypted media streams) for the four things the public API cannot do: sign-in, Mix, audio, and reporting Listens. Everything else (search, Top Tracks, Albums, Covers) goes through the official public API to keep the private surface as small as possible.

This is done knowingly: it is outside Deezer's developer terms, Deezer can break or block it at any time, and the legal status of decrypting the streams is not settled. The guardrails below are what keep the project a player for paying subscribers rather than a ripping tool.

## Guardrails

1. The decryption key is never in the repository. It is fetched at runtime from Deezer's web player and checked against a fingerprint, or supplied by the Listener in their configuration.
2. No audio is ever written to disk (ADR 0001).
3. Every Listen is reported to Deezer, so rights holders are paid as they would be by an official client.
4. Requests to Deezer are rate-limited.
5. Only paying Deezer accounts can sign in; free accounts are refused.

## Considered Options

- **Official API only**: previews only, so not a music player.
- **Wrapping the official desktop app**: reimplements nothing, but is not a terminal player.
- **Depending on the `deezer-client` crate**: faster start, but a six-week-old crate would handle the Listener's ARL and its source could not be audited at decision time. We write the Deezer layer ourselves.

## Consequences

- The README states that the project is unofficial, unaffiliated with Deezer, and requires a paid subscription.
- A change on Deezer's side can stop playback for everyone until the Deezer layer is updated.
