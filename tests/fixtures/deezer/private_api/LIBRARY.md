# Library gateway calls

What Deezer's web player sends for the Library (Favorites and Playlists), recorded on
www.deezer.com with a signed-in Deezer Premium account on 2026-12-01, and the fixtures that
replay it. Shared conventions (endpoint, `api_token`, reply envelope) are those of the other
private API fixtures in this folder.

Every call is `POST /ajax/gw-light.php?method=<method>&input=3&api_version=1.0&api_token=<checkForm>`
with a JSON body and the `arl`/`sid` cookies. The web player also adds a random `cid` query
parameter; the gateway does not need it. Replies are `{"error": [] | {CODE: message}, "results": ...}`.
Numbers are often strings (ids, `DURATION`).

## Sanitizing and trimming

- `api_token` is `FAKE_API_TOKEN`, every `TRACK_TOKEN` is `FAKE_TRACK_TOKEN`, preview URLs keep
  `hdnea=REDACTED`, and the Listen answer is `FAKE_LISTEN_RESULT_TOKEN`.
- The Listener is `USER_ID` `1000000001`, as in `account_paid.json`. Their Favorites playlist id
  (`LOVEDTRACKS_ID`) is the fake `9876543210`, now also in `account_paid.json`. Owners of followed
  Playlists are `2000000001` and `2000000002`, named `Creator`.
- Tracks keep only `SNG_ID, SNG_TITLE, VERSION, ART_ID, ART_NAME, ALB_ID, ALB_TITLE, ALB_PICTURE,
  DURATION, DATE_ADD, STATUS, RIGHTS, MEDIA, TRACK_TOKEN, TRACK_TOKEN_EXPIRE, FALLBACK, __TYPE__`
  (when present). Counts and totals match the trimmed lists.
- `_omitted_keys` lists the keys dropped from a recorded object, as in `account_paid.json`.

## Session refused

Any call with an invalid or expired `api_token` gets HTTP 200 with
`{"error": {"VALID_TOKEN_REQUIRED": "Invalid CSRF token"}}`: replay
`gw_error_invalid_api_token.json` for every call below.

## Favorites: ids

- Method: `song.getFavoriteIds`
- Body: `{"start": 0, "nb": 10000}`. The web player adds `"checksum": "<md5>"` from its cache; when
  nothing changed, `results` is the plain string `"Not modified"` instead of an object. Sending no
  checksum always gets the full list.
- Results: `{data: [{SNG_ID, DATE_FAVORITE (unix seconds), __TYPE__: "song"}], count, total,
  filtered_count, checksum, playlist_id}`. `playlist_id` is the Favorites playlist id
  (= `LOVEDTRACKS_ID`).
- Paging: none; `nb: 10000` returns every id in one call.
- Order: **oldest first** (ascending `DATE_FAVORITE`). Sort by `DATE_FAVORITE` descending to list
  the newest first.
- Fixtures: `song_get_favorite_ids.json` (45 ids: the 40 oldest and the 5 newest of a recorded
  list of 343, so loading them takes two `song.getListData` batches);
  `song_get_favorite_ids_empty.json` (derived, not recorded: no Favorites).

## Favorites: Tracks

- Method: `song.getListData`
- Body: `{"sng_ids": ["<id>", ...]}`, ids as strings.
- Paging: client-side. The web player splits the ids into **batches of 40**, in
  `song.getFavoriteIds` order (343 ids gave 8 x 40 + 23).
- Results: `{data: [Track], count, total, filtered_count}`; `count` and `total` are the batch
  size, not the size of the Favorites. `data` follows the order of `sng_ids`.
- Fixtures: `song_get_list_data_favorites_batch1.json` (the first 40 ids of
  `song_get_favorite_ids.json`), `song_get_list_data_favorites_batch2.json` (the last 5). Batch 1
  holds `1544617202`, which is only playable through its `FALLBACK`.

## Playlists

- Method: `deezer.pageProfile` (the web player's Library page itself uses the GraphQL endpoint
  `pipe.deezer.com`, with a JWT rather than the ARL session; this gateway call reads the same
  Playlists with the ARL session alone).
- Body: `{"USER_ID": "<Listener id>", "tab": "playlists", "nb": 40}`. The Listener id is
  `USER.USER_ID` from `deezer.getUserData`.
- Results: `{DATA: {USER: {...}, ...}, TAB: {playlists: {data, count, total}, playlists_suggest,
  top_playlists}}`. Each Playlist: `PLAYLIST_ID, TITLE, NB_SONG (number), PLAYLIST_PICTURE,
  PICTURE_TYPE, PARENT_USER_ID, PARENT_USERNAME, STATUS, TYPE, DATE_ADD`, plus `DATE_FAVORITE` on
  followed ones and `DATE_CREATE`/`DATE_MOD` on created ones.
- Created and followed Playlists come mixed: created ones have `PARENT_USER_ID` equal to the
  Listener id and no `PARENT_USERNAME`.
- The Favorites playlist is **not** in the list (it shows only in `top_playlists`, omitted here), and
  neither is a followed Playlist that was deleted.
- Cover: `PLAYLIST_PICTURE` is an md5, served at
  `https://cdn-images.dzcdn.net/images/<PICTURE_TYPE>/<md5>/<size>x<size>-000000-80-0-0.jpg`
  (`PICTURE_TYPE` is `playlist` or `cover`).
- Paging: `nb` (and presumably `start`); untested, the account had 14 Playlists.
- Fixtures: `page_profile_playlists.json` (5 of the 14: three created, one of them empty, and two
  followed, one with each `PICTURE_TYPE`; `9382099262` is the Playlist of
  `playlist_get_songs.json`); `page_profile_playlists_empty.json` (derived, not recorded: no
  Playlists).

## Playlist Tracks

- Method: `playlist.getSongs`, what the web player sends when playback of a Playlist starts.
- Body: `{"playlist_id": "<id>", "start": 0, "nb": 10000}`.
- Results: `{data: [Track], count, total, filtered_count, checksum}`; Tracks also carry `DATE_ADD`
  (when added to the Playlist), `STATUS` and, when needed, `FALLBACK`.
- Paging: none needed; a 366-Track Playlist came back whole (`count` = `total` = 366).
- Fixture: `playlist_get_songs.json` (4 of the 366 Tracks of `9382099262`).

`deezer.pagePlaylist` (body `{"playlist_id", "start", "nb": 40, "lang", "tab": 0, "tags": true,
"header": true}`, results `{DATA, SONGS: {data, count, total, filtered_count, checksum}, ...}`) is
what the Playlist page uses to show Tracks 40 at a time (`start` += 40, stop when
`start + count >= total`). It is not used, so it has no fixture.

### Unavailable Tracks

A Track is playable when its `RIGHTS` has any `*_AVAILABLE: true`. Otherwise, when it has a
`FALLBACK` (a whole Track, with its own `SNG_ID`, `RIGHTS` and `TRACK_TOKEN`), the web player
plays the fallback and does not grey the row out. With neither, the Track is unavailable. In
`playlist_get_songs.json`:

| SNG_ID      | Track                                     | RIGHTS     | FALLBACK    | MEDIA     | STATUS |
|-------------|-------------------------------------------|------------|-------------|-----------|--------|
| `2503274`   | The Logical Song                          | available  | none        | preview   | 1      |
| `477950852` | Another Brick In The Wall, Pt. 2          | `{}`       | `116914284` | `[]`      | 3      |
| `2509817`   | Video Killed The Radio Star               | available  | none        | preview   | 1      |
| `911477942` | Désolé pour hier soir XXV (unavailable)   | `{}`       | none        | `[]`      | 3      |

The unavailable Track still has a `TRACK_TOKEN`, so a token does not mean playable. `STATUS` is
not the marker: 11 of the recorded Tracks with a `FALLBACK` have `STATUS` 1, and
`deezer.pagePlaylist` omits `STATUS`. An empty `MEDIA` (no preview) is not the marker either.
The unavailable Track's `ALB_PICTURE` is `d41d8cd98f00b204e9800998ecf8427e`, the md5 of nothing:
it has no Cover.

## Marking and unmarking a Favorite

- Methods: `song.addFavorites` and `song.removeFavorites` (plural, a list of ids).
- Body: `{"IDS": ["<SNG_ID>"], "CTXT": {"id": <context id>, "t": "<context type>"}}`, with the same
  context values as a Listen (below).
- Results: `{"checksum": "outdated"}` for both. After adding, the web player refreshes the row with
  `song.getListData` for that one id.
- Fixtures: `song_add_favorites.json` and `song_remove_favorites.json`, as `{request, response}`
  like `listen_report.json`. Refused session: `gw_error_invalid_api_token.json`.

## Listen context

`log.listen` is the call of `listen_report.json`; only `params.ctxt` changes for the Library:

- From a Playlist: `{"t": "playlist_page", "id": <playlist id as a number>}`.
- From the Favorites: `{"t": "playlist_page", "id": "<LOVEDTRACKS_ID as a string>"}`. There is no
  dedicated Favorites type: they are reported as their playlist.

The web player also sends `ctxt.c` (`"queue_index=<n>"`), `dev`, `timestamp` and `next_media`;
the fixtures drop them as `listen_report.json` does. Fixtures: `listen_report_playlist.json`,
`listen_report_favorites.json` (their `stream_id` is a placeholder).

## Recorded by hand

These replies were not sent by the web player itself: they were sent from inside the page with
the same session and the exact body the web player uses.

- `song.getFavoriteIds` without a checksum (the web player sent its cached one and got
  `"Not modified"`): source of `song_get_favorite_ids.json`.
- `deezer.pageProfile` (the web player uses GraphQL there): source of
  `page_profile_playlists.json`.
- `deezer.pagePlaylist` beyond the second page (no fixture).

`playlist.getSongs`, `song.getListData`, `song.addFavorites`, `song.removeFavorites` and
`log.listen` were sent by the web player.
