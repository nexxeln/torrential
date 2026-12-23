# Parity with 0.8.1

Each Rust module, and where it stands. **Done** means ported with its tests, and compared with the Rust version where its answers can be printed. A module's own differences are in `README.md`.

## core

| Module | Lines | State |
|---|---:|---|
| `cast.rs` | 293 | Done |
| `catalog.rs` | 400 | Done |
| `cut.rs` | 77 | Done |
| `device.rs` | 56 | Done |
| `error.rs` | 284 | Done |
| `filetype.rs` | 188 | Done |
| `id.rs` | 306 | Done |
| `indexer.rs` | 119 | Done |
| `job.rs` | 343 | Done |
| `language.rs` | 449 | Done |
| `lib.rs` | 41 | Done |
| `name.rs` | 38 | Done |
| `preferences.rs` | 120 | Done |
| `profile.rs` | 621 | Done |
| `protocol.rs` | 882 | Done |
| `quality.rs` | 152 | Done |
| `release.rs` | 405 | Done |
| `target.rs` | 163 | Done |
| `text.rs` | 93 | Done |
| `time.rs` | 8 | To do: the core has no clock, so this goes to the engine |
| `title.rs` | 1578 | Done |
| `ts.rs` | 115 | Not needed: the web app uses the core itself |
| `units.rs` | 266 | Done |
| `watching.rs` | 538 | Done |
| `words.rs` | 33 | Done |

## search

| Module | Lines | State |
|---|---:|---|
| `assemble.rs` | 349 | To do |
| `cache.rs` | 164 | To do |
| `catalog.rs` | 752 | To do |
| `catalog/anilist.rs` | 143 | To do |
| `catalog/cinemeta.rs` | 353 | To do |
| `catalog/wikidata.rs` | 246 | To do |
| `classify.rs` | 157 | To do |
| `dates.rs` | 37 | To do |
| `http.rs` | 327 | To do |
| `imdb.rs` | 218 | To do |
| `indexers.rs` | 413 | To do |
| `lib.rs` | 484 | To do |
| `metainfo.rs` | 184 | To do |
| `observation.rs` | 244 | To do |
| `rank.rs` | 489 | To do |
| `redirect.rs` | 142 | To do |
| `sources/academic.rs` | 129 | To do |
| `sources/apibay.rs` | 126 | To do |
| `sources/archive_org.rs` | 548 | To do |
| `sources/archlinux.rs` | 94 | To do |
| `sources/debian.rs` | 39 | To do |
| `sources/hashes.rs` | 115 | To do |
| `sources/knaben.rs` | 130 | To do |
| `sources/listing.rs` | 231 | To do |
| `sources/mod.rs` | 401 | To do |
| `sources/nyaa.rs` | 92 | To do |
| `sources/pages.rs` | 87 | To do |
| `sources/rss.rs` | 147 | To do |
| `sources/torznab.rs` | 166 | To do |
| `sources/ubuntu.rs` | 98 | To do |
| `store.rs` | 194 | To do |
| `subtitles.rs` | 277 | To do |
| `subtitles/opensubtitles.rs` | 105 | To do |
| `terms.rs` | 221 | To do |
| `web_seeds.rs` | 49 | To do |

## daemon

| Module | Lines | State |
|---|---:|---|
| `config.rs` | 1466 | To do |
| `daemon/admission.rs` | 397 | To do |
| `daemon/book.rs` | 450 | To do |
| `daemon/cast/didl.rs` | 107 | Done |
| `daemon/cast/mod.rs` | 1389 | To do |
| `daemon/cast/ssdp.rs` | 239 | Done |
| `daemon/cast/upnp.rs` | 376 | Done |
| `daemon/cast/xml.rs` | 155 | Done |
| `daemon/ctx.rs` | 57 | To do |
| `daemon/db.rs` | 300 | To do |
| `daemon/detector.rs` | 75 | To do |
| `daemon/devices/mod.rs` | 679 | Done |
| `daemon/downloads.rs` | 487 | To do |
| `daemon/engine_port.rs` | 241 | To do |
| `daemon/fake/engine.rs` | 589 | To do |
| `daemon/fake/fixture.rs` | 462 | To do |
| `daemon/fake/mod.rs` | 14 | To do |
| `daemon/fake/search.rs` | 206 | To do |
| `daemon/files.rs` | 171 | To do |
| `daemon/http.rs` | 1360 | To do |
| `daemon/indexers.rs` | 283 | To do |
| `daemon/libtorrent.rs` | 866 | To do |
| `daemon/magnet.rs` | 113 | To do |
| `daemon/media/ffmpeg.rs` | 308 | Done |
| `daemon/media/mod.rs` | 211 | In part: without what asks the engine |
| `daemon/media/thumbnail.rs` | 85 | In part: without what asks the engine |
| `daemon/media/tracks.rs` | 533 | Done |
| `daemon/metainfo.rs` | 85 | To do |
| `daemon/mod.rs` | 485 | To do |
| `daemon/names.rs` | 271 | Done |
| `daemon/owner.rs` | 2115 | To do |
| `daemon/owner/deleter.rs` | 1139 | To do |
| `daemon/owner/holds.rs` | 124 | To do |
| `daemon/owner/plays.rs` | 586 | To do |
| `daemon/owner/reach.rs` | 213 | To do |
| `daemon/owner/streams.rs` | 370 | To do |
| `daemon/owner/trash.rs` | 713 | To do |
| `daemon/playing.rs` | 141 | To do |
| `daemon/resolve.rs` | 149 | To do |
| `daemon/search_port.rs` | 68 | To do |
| `daemon/server.rs` | 297 | To do |
| `daemon/shelf.rs` | 278 | To do |
| `daemon/store.rs` | 907 | To do |
| `daemon/subtitle_port.rs` | 109 | To do |
| `daemon/switch.rs` | 247 | To do |
| `daemon/titles/attempt.rs` | 803 | To do |
| `daemon/titles/catalog_port.rs` | 304 | To do |
| `daemon/titles/follow.rs` | 184 | To do |
| `daemon/titles/mod.rs` | 551 | To do |
| `daemon/titles/watching.rs` | 120 | To do |
| `daemon/web/assets.rs` | 78 | To do |
| `daemon/web/cast.rs` | 88 | To do |
| `daemon/web/devices.rs` | 159 | To do |
| `daemon/web/mod.rs` | 476 | To do |
| `daemon/web/online.rs` | 145 | To do |
| `daemon/web/play.rs` | 68 | To do |
| `daemon/web/titles.rs` | 408 | To do |
| `daemon/web/watch.rs` | 165 | To do |
| `daemon/web/wire.rs` | 102 | To do |
| `disk.rs` | 330 | To do |
| `env.rs` | 260 | To do |
| `env/hooks.rs` | 53 | To do |
| `exit.rs` | 78 | To do |
| `ffmpeg/fetch.rs` | 1013 | To do |
| `ffmpeg/mod.rs` | 245 | Done, without the Windows parts |
| `folder.rs` | 37 | To do |
| `folder/unix.rs` | 186 | To do |
| `folder/windows.rs` | 218 | To do |
| `fsutil.rs` | 159 | To do |
| `lib.rs` | 23 | To do |
| `log.rs` | 18 | To do |
| `machine.rs` | 205 | Done |
| `paths.rs` | 296 | To do |
| `playback/media.rs` | 228 | Done |
| `playback/mod.rs` | 6 | Done |
| `playback/stream.rs` | 382 | Done |
| `playback/subtitle.rs` | 179 | Done |
| `player.rs` | 480 | Done, without the Windows parts |
| `process.rs` | 110 | Done, without the Windows parts |
| `qr.rs` | 10 | Done |
| `selection.rs` | 29 | To do |
| `service.rs` | 581 | Done, without the Windows parts |
| `update/mod.rs` | 277 | Done |
| `update/release.rs` | 645 | To do |
| `wire.rs` | 357 | To do |

## torrential

| Module | Lines | State |
|---|---:|---|
| `cli.rs` | 808 | Done |
| `client/changes.rs` | 86 | To do |
| `client/connect.rs` | 502 | To do |
| `client/devices.rs` | 196 | To do |
| `client/doctor/mod.rs` | 251 | To do |
| `client/doctor/probe.rs` | 70 | To do |
| `client/engine.rs` | 186 | To do |
| `client/files.rs` | 121 | To do |
| `client/get.rs` | 159 | To do |
| `client/indexers.rs` | 125 | To do |
| `client/launch.rs` | 248 | To do |
| `client/mod.rs` | 282 | To do |
| `client/play.rs` | 452 | To do |
| `client/pull.rs` | 419 | To do |
| `client/remote.rs` | 214 | To do |
| `client/rows.rs` | 148 | To do |
| `client/search.rs` | 98 | To do |
| `client/server.rs` | 149 | To do |
| `client/setup.rs` | 134 | To do |
| `client/skill.rs` | 130 | Done |
| `client/status.rs` | 110 | To do |
| `client/titles/mod.rs` | 229 | To do |
| `client/titles/view.rs` | 291 | To do |
| `client/tui.rs` | 208 | To do |
| `client/tv.rs` | 238 | To do |
| `client/update.rs` | 121 | To do |
| `client/wait.rs` | 555 | To do |
| `client/web.rs` | 38 | To do |
| `completions.rs` | 54 | Done, except that no download IDs come until the connection to the engine is here |
| `main.rs` | 162 | Started: help, usage errors, `schema`, `completions` |
| `output/format.rs` | 119 | Done |
| `output/mod.rs` | 368 | Done |
| `output/theme.rs` | 44 | Done |
| `schema.rs` | 232 | Done |
| `skill.rs` | 647 | Done, without the Windows parts |

## tui

| Module | Lines | State |
|---|---:|---|
| `backend.rs` | 59 | To do |
| `format.rs` | 252 | To do |
| `layout.rs` | 237 | To do |
| `lib.rs` | 18 | To do |
| `runtime.rs` | 307 | To do |
| `state.rs` | 520 | To do |
| `theme.rs` | 114 | To do |
| `titles/mod.rs` | 489 | To do |
| `titles/view.rs` | 442 | To do |
| `tree.rs` | 318 | To do |
| `update.rs` | 1078 | To do |
| `view.rs` | 1186 | To do |

## engine

| Module | Lines | State |
|---|---:|---|
| `alert.rs` | 115 | In the engine library, nexxeln/btorrent |
| `bridge.rs` | 486 | In the engine library, nexxeln/btorrent |
| `config.rs` | 184 | In the engine library, nexxeln/btorrent |
| `create.rs` | 50 | In the engine library, nexxeln/btorrent |
| `error.rs` | 82 | In the engine library, nexxeln/btorrent |
| `lib.rs` | 41 | In the engine library, nexxeln/btorrent |
| `port.rs` | 79 | In the engine library, nexxeln/btorrent |
| `session.rs` | 280 | In the engine library, nexxeln/btorrent |
| `torrent.rs` | 343 | In the engine library, nexxeln/btorrent |

## web

| Module | Lines | State |
|---|---:|---|
| `api.ts` | 522 | To do |
| `cast/CastBar.tsx` | 194 | To do |
| `cast/CastButton.tsx` | 234 | To do |
| `cast/CastSources.tsx` | 78 | To do |
| `cast/casts.ts` | 68 | To do |
| `devices/DevicesPage.tsx` | 187 | To do |
| `downloads/DownloadsPage.tsx` | 174 | To do |
| `downloads/trashed.ts` | 13 | To do |
| `home/Home.tsx` | 232 | To do |
| `lib/format.ts` | 95 | To do |
| `lib/jobs.ts` | 91 | To do |
| `lib/language.ts` | 92 | To do |
| `lib/mac.ts` | 23 | To do |
| `lib/pieces.ts` | 34 | To do |
| `lib/release.ts` | 74 | To do |
| `lib/remote.ts` | 238 | To do |
| `lib/storage.ts` | 127 | To do |
| `lib/tv.ts` | 60 | To do |
| `lib/useLatest.ts` | 22 | To do |
| `lib/video.ts` | 24 | To do |
| `main.tsx` | 53 | To do |
| `player/Chrome.tsx` | 334 | To do |
| `player/Controls.tsx` | 171 | To do |
| `player/FeedbackLayer.tsx` | 48 | To do |
| `player/FilesPanel.tsx` | 83 | To do |
| `player/Menu.tsx` | 187 | To do |
| `player/Playback.tsx` | 802 | To do |
| `player/Player.tsx` | 117 | To do |
| `player/SeekBar.tsx` | 244 | To do |
| `player/Settings.tsx` | 227 | To do |
| `player/Shortcuts.tsx` | 53 | To do |
| `player/SourcesPanel.tsx` | 29 | To do |
| `player/Stats.tsx` | 66 | To do |
| `player/SubtitleLayer.tsx` | 161 | To do |
| `player/TimeLabel.tsx` | 53 | To do |
| `player/TitlePlayer.tsx` | 493 | To do |
| `player/TitleScreens.tsx` | 185 | To do |
| `player/actions.ts` | 117 | To do |
| `player/audio.ts` | 24 | To do |
| `player/context.ts` | 39 | To do |
| `player/cues.ts` | 89 | To do |
| `player/downloaded.ts` | 63 | To do |
| `player/feedback.ts` | 54 | To do |
| `player/ffmpeg.ts` | 47 | To do |
| `player/frame.ts` | 27 | To do |
| `player/keys.ts` | 144 | To do |
| `player/page.ts` | 16 | To do |
| `player/plan.ts` | 88 | To do |
| `player/prime.ts` | 59 | To do |
| `player/recovery.ts` | 74 | To do |
| `player/saving.ts` | 40 | To do |
| `player/session.ts` | 70 | To do |
| `player/source.ts` | 414 | To do |
| `player/switching.ts` | 76 | To do |
| `player/system.ts` | 90 | To do |
| `player/thumbnails.ts` | 49 | To do |
| `player/titleSession.ts` | 136 | To do |
| `player/tracks.ts` | 216 | To do |
| `player/video.ts` | 97 | To do |
| `player/vtt.ts` | 124 | To do |
| `router.tsx` | 150 | To do |
| `search/Recent.tsx` | 131 | To do |
| `search/ResultRow.tsx` | 155 | To do |
| `search/SearchField.tsx` | 146 | To do |
| `search/SearchPage.tsx` | 170 | To do |
| `search/useSearch.ts` | 53 | To do |
| `titles/Episodes.tsx` | 117 | To do |
| `titles/Logo.tsx` | 102 | To do |
| `titles/Picture.tsx` | 85 | To do |
| `titles/SourceChoices.tsx` | 83 | To do |
| `titles/Sources.tsx` | 104 | To do |
| `titles/TitleGrid.tsx` | 80 | To do |
| `titles/TitlePage.tsx` | 198 | To do |
| `titles/useTitle.ts` | 32 | To do |
| `titles/useTitles.ts` | 48 | To do |
| `titles/words.ts` | 50 | To do |
| `ui/Button.tsx` | 29 | To do |
| `ui/Chip.tsx` | 15 | To do |
| `ui/ControlButton.tsx` | 14 | To do |
| `ui/Header.tsx` | 53 | To do |
| `ui/Meter.tsx` | 21 | To do |
| `ui/Spinner.tsx` | 9 | To do |
| `ui/UpdateNotice.tsx` | 72 | To do |
| `wire.ts` | 630 | To do |
