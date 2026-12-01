# Open Deez Nuts

A terminal music player for Deezer Premium subscribers: search the Deezer catalogue, start a Track, and keep listening.

## Language

**Listener**:
The person using the player, signed in with their own paying Deezer account.
_Avoid_: User, subscriber, customer

**ARL**:
The long-lived credential of a Deezer account session, which the Listener supplies to sign in.
_Avoid_: Token, cookie, password, API key

**Listen**:
One play of a Track, reported to Deezer so that it counts in the Listener's history and towards rights-holder payouts.
_Avoid_: Play count, scrobble, stream

**Track**:
A single recording in the Deezer catalogue, and the only thing that can be played.
_Avoid_: Song, title, music

**Artist**:
A performer or group that Tracks and Albums in the Deezer catalogue are credited to.
_Avoid_: Band, author

**Album**:
An ordered set of Tracks released together by an Artist.
_Avoid_: Release, record

**Cover**:
The artwork image of an Album, shown for the Track being played.
_Avoid_: Artwork, album art, thumbnail

**Picture**:
The photo of an Artist, shown at the head of their page and drawn the way a Cover is.
_Avoid_: Image, avatar, header image

**Top Tracks**:
An Artist's most popular Tracks as ranked by Deezer; what plays when an Artist is started.
_Avoid_: Best of, hits

**Queue**:
The ordered Tracks scheduled to play after the current one: the rest of an Album, the rest of an Artist's Top Tracks, or the upcoming Tracks of a Mix.
_Avoid_: Playlist, up next, tracklist

**Mix**:
An open-ended sequence of Tracks that Deezer selects as similar to a seed Track. It takes over whenever the Queue runs out, seeded by the last Track played.
_Avoid_: Radio, autoplay, flow, playlist

**Playlist**:
A list of Tracks curated by a Deezer user. Not part of the product; named only to keep it distinct from a Mix.

**Visualizer**:
A live spectrum display of the audio the player itself is producing, not of the system's audio output.
_Avoid_: Cava, equalizer, spectrum analyzer

**Media Controls**:
The desktop's own playback controls (keyboard media keys, the desktop's media widget, the lock screen) that pause, resume and skip Tracks without going back to the terminal, and show the Track being played.
_Avoid_: MPRIS, media keys, remote
