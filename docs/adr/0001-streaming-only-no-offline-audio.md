# Streaming only: no downloads, no offline cache

The player only streams: audio is decoded in memory and never written to disk, and the only things persisted are configuration and the login session. Downloads and an offline cache are ruled out permanently, not just deferred past v1. The project is published openly and aimed at paying Deezer subscribers, and keeping audio off disk is the line that separates a player from a ripping tool, which is what keeps the project defensible towards Deezer and rights holders.

## Consequences

- No offline listening, by design.
- Any prebuffering of upcoming Tracks has to stay in memory.
