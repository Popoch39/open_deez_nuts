# Security policy

## Supported versions

`odn` has no releases yet: only the latest commit on `main` is supported.
Please check that a problem still happens there before reporting it.

## Reporting a vulnerability

**Do not open a public issue.** Report it privately through
[GitHub's private vulnerability reporting](https://github.com/Popoch39/open_deez_nuts/security/advisories/new).

Please include:

- what the problem is and what an attacker could do with it,
- the steps or a minimal proof of concept to reproduce it,
- the commit you tested.

**Never include a real ARL, the stream decryption key or any other secret in
a report**, even a private one. Redact them.

You should get a first answer within a week. Once a fix is merged, the
advisory is published and you are credited unless you ask otherwise.

## In scope

- Leaks of the Listener's ARL (logs, error messages, files readable by other
  users, requests sent somewhere other than Deezer).
- Audio written to disk, against
  [ADR 0001](docs/adr/0001-streaming-only-no-offline-audio.md).
- The stream decryption key ending up in the repository or in a release.
- Anything that lets a free account sign in, or that skips Listen reports or
  rate limiting ([ADR 0002](docs/adr/0002-private-deezer-api-under-guardrails.md)).
- Memory-safety or crash bugs reachable from data Deezer sends.

## Out of scope

- Problems in Deezer's own services: report them to Deezer.
- Using `odn` to get around Deezer's terms of use, which the project does not
  support.
