# Parity with 0.8.1

Each Rust module, and where it stands. **Done** means ported with its tests, and compared with the Rust version where its answers can be printed. **Open** means ported, but with a fault or a weaker test that is still there, and the row says which. Whoever fixes it sets the row back. A module's own differences are in `README.md`. What only Windows or macOS has is checked there by the program in `checks`, not by `blood test`.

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
| `time.rs` | 8 | Done, as `log.now` in `daemon`: the core has no clock |
| `title.rs` | 1578 | Done |
| `ts.rs` | 115 | Not needed: the web app uses the core itself |
| `units.rs` | 266 | Done |
| `watching.rs` | 538 | Done |
| `words.rs` | 33 | Done |

## search

| Module | Lines | State |
|---|---:|---|
| `assemble.rs` | 349 | Done |
| `cache.rs` | 164 | Done |
| `catalog.rs` | 752 | Done |
| `catalog/anilist.rs` | 143 | Done |
| `catalog/cinemeta.rs` | 353 | Done |
| `catalog/wikidata.rs` | 246 | Done |
| `classify.rs` | 157 | Done |
| `dates.rs` | 37 | Done |
| `http.rs` | 327 | Done |
| `imdb.rs` | 218 | Done |
| `indexers.rs` | 413 | Done |
| `lib.rs` | 484 | Done |
| `metainfo.rs` | 184 | Done |
| `observation.rs` | 244 | Done |
| `rank.rs` | 489 | Done |
| `redirect.rs` | 142 | Done |
| `sources/academic.rs` | 129 | Done |
| `sources/apibay.rs` | 126 | Done |
| `sources/archive_org.rs` | 548 | Done |
| `sources/archlinux.rs` | 94 | Done |
| `sources/debian.rs` | 39 | Done |
| `sources/hashes.rs` | 115 | Done |
| `sources/knaben.rs` | 130 | Done |
| `sources/listing.rs` | 231 | Done |
| `sources/mod.rs` | 401 | Done |
| `sources/nyaa.rs` | 92 | Done |
| `sources/pages.rs` | 87 | Done |
| `sources/rss.rs` | 147 | Done |
| `sources/torznab.rs` | 166 | Done |
| `sources/ubuntu.rs` | 98 | Done |
| `store.rs` | 194 | Done |
| `subtitles.rs` | 277 | Done |
| `subtitles/opensubtitles.rs` | 105 | Done |
| `terms.rs` | 221 | Done |
| `web_seeds.rs` | 49 | Done |

## daemon

| Module | Lines | State |
|---|---:|---|
| `config.rs` | 1466 | Done |
| `daemon/admission.rs` | 397 | Done |
| `daemon/book.rs` | 450 | Done |
| `daemon/cast/didl.rs` | 107 | Done |
| `daemon/cast/mod.rs` | 1389 | Done |
| `daemon/cast/ssdp.rs` | 239 | Done |
| `daemon/cast/upnp.rs` | 376 | Done |
| `daemon/cast/xml.rs` | 155 | Done |
| `daemon/ctx.rs` | 57 | Done |
| `daemon/db.rs` | 300 | Done |
| `daemon/detector.rs` | 75 | Done |
| `daemon/devices/mod.rs` | 679 | Done |
| `daemon/downloads.rs` | 487 | Done |
| `daemon/engine_port.rs` | 241 | Done |
| `daemon/fake/engine.rs` | 589 | Done |
| `daemon/fake/fixture.rs` | 462 | Done |
| `daemon/fake/mod.rs` | 14 | Done |
| `daemon/fake/search.rs` | 206 | Done |
| `daemon/files.rs` | 171 | Done |
| `daemon/http.rs` | 1360 | Done |
| `daemon/indexers.rs` | 283 | Done |
| `daemon/libtorrent.rs` | 866 | Done, in `torrents` |
| `daemon/magnet.rs` | 113 | Done |
| `daemon/media/ffmpeg.rs` | 308 | Done |
| `daemon/media/mod.rs` | 211 | Done |
| `daemon/media/thumbnail.rs` | 85 | Done |
| `daemon/media/tracks.rs` | 533 | Done |
| `daemon/metainfo.rs` | 85 | Done |
| `daemon/mod.rs` | 485 | Done, in `run.blood` |
| `daemon/names.rs` | 271 | Done |
| `daemon/owner.rs` | 2115 | Done |
| `daemon/owner/deleter.rs` | 1139 | Done. Left: two tests of macOS that mount a disk image with hdiutil |
| `daemon/owner/holds.rs` | 124 | Done |
| `daemon/owner/plays.rs` | 586 | Done. The tests' `older_play_leaving` waits for more than 2 GiB, where 0.8.1's waits for at least 2 GiB: at exactly 2 GiB the older play fits beside the newer one, and rightly stays |
| `daemon/owner/reach.rs` | 213 | Done |
| `daemon/owner/streams.rs` | 370 | Done |
| `daemon/owner/trash.rs` | 713 | Done |
| `daemon/playing.rs` | 141 | Done |
| `daemon/resolve.rs` | 149 | Done |
| `daemon/search_port.rs` | 68 | Done |
| `daemon/server.rs` | 297 | Done |
| `daemon/shelf.rs` | 278 | Done |
| `daemon/store.rs` | 907 | Done |
| `daemon/subtitle_port.rs` | 109 | Done |
| `daemon/switch.rs` | 247 | Done |
| `daemon/titles/attempt.rs` | 803 | Done |
| `daemon/titles/catalog_port.rs` | 304 | Done |
| `daemon/titles/follow.rs` | 184 | Done |
| `daemon/titles/mod.rs` | 551 | Done |
| `daemon/titles/watching.rs` | 120 | Done |
| `daemon/web/assets.rs` | 78 | Done |
| `daemon/web/cast.rs` | 88 | Done |
| `daemon/web/devices.rs` | 159 | Done |
| `daemon/web/mod.rs` | 476 | Done |
| `daemon/web/online.rs` | 145 | Done |
| `daemon/web/play.rs` | 68 | Done |
| `daemon/web/titles.rs` | 408 | Done |
| `daemon/web/watch.rs` | 165 | Done |
| `daemon/web/wire.rs` | 102 | Not needed: it writes TypeScript types, and the web app is not TypeScript |
| `disk.rs` | 330 | Done |
| `env.rs` | 260 | Done |
| `env/hooks.rs` | 53 | Done |
| `exit.rs` | 78 | Done |
| `ffmpeg/fetch.rs` | 1013 | Done |
| `ffmpeg/mod.rs` | 245 | Done; the Windows parts ran in Wine only |
| `folder.rs` | 37 | Done |
| `folder/unix.rs` | 186 | Done, in `host` |
| `folder/windows.rs` | 218 | Done, in `host`; ran in Wine only |
| `fsutil.rs` | 159 | Done |
| `lib.rs` | 23 | Not needed: it lists the modules |
| `log.rs` | 18 | Done |
| `machine.rs` | 205 | Done |
| `paths.rs` | 296 | Done |
| `playback/media.rs` | 228 | Done |
| `playback/mod.rs` | 6 | Done |
| `playback/stream.rs` | 382 | Done |
| `playback/subtitle.rs` | 179 | Done |
| `player.rs` | 480 | Done; the Windows parts ran in Wine only |
| `process.rs` | 110 | Done; the Windows parts ran in Wine only |
| `qr.rs` | 10 | Done |
| `selection.rs` | 29 | Done |
| `service.rs` | 581 | Done; the Windows parts ran in Wine only |
| `update/mod.rs` | 277 | Done |
| `update/release.rs` | 645 | Done |
| `wire.rs` | 357 | Done |

## torrential

| Module | Lines | State |
|---|---:|---|
| `cli.rs` | 808 | Open: the test "help and the docs name the values the code uses" leaves out four of the eight checks: "or 50 GiB" in the help of `get --max-size` and in SKILL.md, and the 100 seconds of `wait` in both |
| `client/changes.rs` | 86 | Done |
| `client/connect.rs` | 502 | Done |
| `client/devices.rs` | 196 | Done |
| `client/doctor/mod.rs` | 251 | Done |
| `client/doctor/probe.rs` | 70 | Done |
| `client/engine.rs` | 186 | Open: on Windows `engine uninstall` leaves the engine running, where 0.8.1 stops it once the task is gone |
| `client/files.rs` | 121 | Done |
| `client/get.rs` | 159 | Done |
| `client/indexers.rs` | 125 | Done |
| `client/launch.rs` | 248 | Open: when `/dev/fd` cannot be listed, descriptors above 1023 stay open, where 0.8.1 goes to the limit, at most 65,536. The test of inherited descriptors allows 60 s, not 5 s. Also: the Windows parts ran in Wine only |
| `client/mod.rs` | 282 | Done |
| `client/play.rs` | 452 | Done |
| `client/pull.rs` | 419 | Done |
| `client/remote.rs` | 214 | Done |
| `client/rows.rs` | 148 | Done |
| `client/search.rs` | 98 | Done |
| `client/server.rs` | 149 | Done |
| `client/setup.rs` | 134 | Done |
| `client/skill.rs` | 130 | Done |
| `client/status.rs` | 110 | Done |
| `client/titles/mod.rs` | 229 | Done |
| `client/titles/view.rs` | 291 | Done |
| `client/tui.rs` | 208 | Done; the Windows parts ran in Wine only |
| `client/tv.rs` | 238 | Done |
| `client/update.rs` | 121 | Done |
| `client/wait.rs` | 555 | Done |
| `client/web.rs` | 38 | Done |
| `completions.rs` | 54 | Done |
| `main.rs` | 162 | Done; the Windows parts ran in Wine only |
| `output/format.rs` | 119 | Done |
| `output/mod.rs` | 368 | Open: on Windows, where `TERM` is seldom set, no colour, spinner or bar shows. 0.8.1 shows them unless `TERM` is `dumb`, and asks an older console to take colours |
| `output/theme.rs` | 44 | Done |
| `schema.rs` | 232 | Open: the test of the flags does not check that the flag with `done` and `metadata` is `--until` |
| `skill.rs` | 647 | Open: the test of a second install counts the files, where 0.8.1 compares the whole tree. Also: the Windows parts ran in Wine only |

## tui

| Module | Lines | State |
|---|---:|---|
| `backend.rs` | 59 | Done |
| `format.rs` | 252 | Done |
| `layout.rs` | 237 | Done |
| `lib.rs` | 18 | Done |
| `runtime.rs` | 307 | Done |
| `state.rs` | 520 | Done |
| `theme.rs` | 114 | Done |
| `titles/mod.rs` | 489 | Done |
| `titles/view.rs` | 442 | Done |
| `tree.rs` | 318 | Done |
| `update.rs` | 1078 | Done |
| `view.rs` | 1186 | Done |

## engine

| Module | Lines | State |
|---|---:|---|
| `alert.rs` | 115 | Done by the engine library, nexxeln/btorrent |
| `bridge.rs` | 486 | Not needed: it is the bridge to libtorrent's C++ |
| `config.rs` | 184 | Done by the engine library, nexxeln/btorrent, with torrential's settings in `torrents/engine.blood` |
| `create.rs` | 50 | Done by the engine library, nexxeln/btorrent |
| `error.rs` | 82 | Done, in `torrents/torrents.blood` |
| `lib.rs` | 41 | Done: how a system names files is in `daemon/disk.blood` |
| `port.rs` | 79 | Done by the engine library, nexxeln/btorrent. Left: a test of Windows that needs a UDP port Windows keeps for itself |
| `session.rs` | 280 | Open: with btorrent at df83b2e the program does not build for macOS or Windows. The patch that mends it is not in btorrent yet. Otherwise done by the engine library, nexxeln/btorrent. It has no upload policy that serves peers, which torrential never uses |
| `torrent.rs` | 343 | Open: a hybrid torrent added by its magnet can finish before its v2 piece layers arrive, and paused at that moment its torrent file lacks them. Otherwise done by the engine library, nexxeln/btorrent |

## web

| Module | Lines | State |
|---|---:|---|
| `api.ts` | 522 | Done |
| `cast/CastBar.tsx` | 194 | Done |
| `cast/CastButton.tsx` | 234 | Done |
| `cast/CastSources.tsx` | 78 | Done |
| `cast/casts.ts` | 68 | Done |
| `devices/DevicesPage.tsx` | 187 | Done |
| `downloads/DownloadsPage.tsx` | 174 | Done |
| `downloads/trashed.ts` | 13 | Done |
| `home/Home.tsx` | 232 | Done |
| `lib/format.ts` | 95 | Done |
| `lib/jobs.ts` | 91 | Done |
| `lib/language.ts` | 92 | Done |
| `lib/mac.ts` | 23 | Done |
| `lib/pieces.ts` | 34 | Done |
| `lib/release.ts` | 74 | Done |
| `lib/remote.ts` | 238 | Done |
| `lib/storage.ts` | 127 | Open: with site data blocked in the browser every page is empty, because `js_get` in `wasm/boot.js` lets the error of `localStorage` through |
| `lib/tv.ts` | 60 | Done |
| `lib/useLatest.ts` | 22 | Done |
| `lib/video.ts` | 24 | Done |
| `main.tsx` | 53 | Done |
| `player/Chrome.tsx` | 334 | Done |
| `player/Controls.tsx` | 171 | Done |
| `player/FeedbackLayer.tsx` | 48 | Done |
| `player/FilesPanel.tsx` | 83 | Done |
| `player/Menu.tsx` | 187 | Done |
| `player/Playback.tsx` | 802 | Done |
| `player/Player.tsx` | 117 | Done |
| `player/SeekBar.tsx` | 244 | Done |
| `player/Settings.tsx` | 227 | Done |
| `player/Shortcuts.tsx` | 53 | Done |
| `player/SourcesPanel.tsx` | 29 | Done |
| `player/Stats.tsx` | 66 | Done |
| `player/SubtitleLayer.tsx` | 161 | Done |
| `player/TimeLabel.tsx` | 53 | Done |
| `player/TitlePlayer.tsx` | 493 | Open: a language chosen while another source is fetched is not the one made ready, and choosing the source it is already switching to starts the switch again |
| `player/TitleScreens.tsx` | 185 | Done |
| `player/actions.ts` | 117 | Done |
| `player/audio.ts` | 24 | Done |
| `player/context.ts` | 39 | Done |
| `player/cues.ts` | 89 | Done |
| `player/downloaded.ts` | 63 | Done |
| `player/feedback.ts` | 54 | Done |
| `player/ffmpeg.ts` | 47 | Done |
| `player/frame.ts` | 27 | Done |
| `player/keys.ts` | 144 | Open: the three tests of Back and Escape check only the command, not that the player leaves once or whether the browser's own action is stopped |
| `player/page.ts` | 16 | Done |
| `player/plan.ts` | 88 | Done |
| `player/prime.ts` | 59 | Open: when the engine refuses the read that readies a source, its own reason shows in place of "Cannot reach the torrential engine." |
| `player/recovery.ts` | 74 | Done |
| `player/saving.ts` | 40 | Done |
| `player/session.ts` | 70 | Done |
| `player/source.ts` | 414 | Open: when `appendBuffer` fails for a reason other than room, the browser's message is only the hint, and a stream that fails within 150 ms of a seek keeps its error on the page |
| `player/switching.ts` | 76 | Done |
| `player/system.ts` | 90 | Done |
| `player/thumbnails.ts` | 49 | Done |
| `player/titleSession.ts` | 136 | Done |
| `player/tracks.ts` | 216 | Done |
| `player/video.ts` | 97 | Done |
| `player/vtt.ts` | 124 | Done |
| `router.tsx` | 150 | Open: `/watch/<ref>?file=abc` plays file 0, where 0.8.1 lets the engine choose |
| `search/Recent.tsx` | 131 | Done |
| `search/ResultRow.tsx` | 155 | Done |
| `search/SearchField.tsx` | 146 | Done |
| `search/SearchPage.tsx` | 170 | Done |
| `search/useSearch.ts` | 53 | Done |
| `titles/Episodes.tsx` | 117 | Done |
| `titles/Logo.tsx` | 102 | Done |
| `titles/Picture.tsx` | 85 | Done |
| `titles/SourceChoices.tsx` | 83 | Done |
| `titles/Sources.tsx` | 104 | Done |
| `titles/TitleGrid.tsx` | 80 | Done |
| `titles/TitlePage.tsx` | 198 | Done |
| `titles/useTitle.ts` | 32 | Done |
| `titles/useTitles.ts` | 48 | Done |
| `titles/words.ts` | 50 | Done |
| `ui/Button.tsx` | 29 | Done |
| `ui/Chip.tsx` | 15 | Done |
| `ui/ControlButton.tsx` | 14 | Done |
| `ui/Header.tsx` | 53 | Done |
| `ui/Meter.tsx` | 21 | Done |
| `ui/Spinner.tsx` | 9 | Done |
| `ui/UpdateNotice.tsx` | 72 | Done |
| `wire.ts` | 630 | Not needed: `web/api.blood` declares what the app reads |
