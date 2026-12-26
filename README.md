# Drewh Movies

A self-hosted fork of [Torrential](https://github.com/nexxeln/torrential) for a
Linux seedbox. The development stack runs the existing player alongside Jellyfin.
Web access requires an enabled local account linked by Jellyfin ID. Only the
initial administrator is provisioned automatically. Use **Account** to create
members and set [resource limits](docs/auth-testing.md#resource-limits).
**Library** manages private Jellyfin imports and shared downloads.

## Local development

Requires Git, Make, Python 3.9+, and Docker with a recent Compose v2+ and BuildKit
on macOS or Linux. Start the local Docker engine first. The build installs the
pinned Blood toolchain and LLVM 20 inside Docker.

```sh
make dev
make status
```

`make dev` initializes `vendor/btorrent`, builds the current checkout, waits for
Drewh Movies and Jellyfin to be healthy, and prints their local URLs.
Open Drewh Movies and sign in with the linked Jellyfin account.

Local builds use Blood's unoptimized development profile. BuildKit keeps
separate WebAssembly and native compiler caches for each workspace. The
first build after Docker evicts a cache will take longer. Use a release
build for runtime performance measurements.

`make test` reuses compiled objects in a workspace-specific Docker volume
and runs the tests every time. `make reset CONFIRM=1` also removes this
volume, along with **all local data** listed below.

On first startup, `make dev` completes Jellyfin's setup wizard and creates the
administrator **`drew`**. Read the random initial password with
`cat .dev/jellyfin-admin-password`. This owner-only file stays outside both
containers. You can delete it after saving or changing the password. Subsequent
starts leave configured Jellyfin accounts alone. A full reset generates a new
password on the next start. Choose `/media` for a test library.

`make dev` runs `torrential admin bootstrap drew` inside the Movies container
after the engine migrates its database. The first link is by Jellyfin ID.
The command is safe to repeat for the same account and refuses to replace it.
Creating a new Jellyfin user with the same name does not restore access.
See the [manual authentication test guide](docs/auth-testing.md).

| Command | Effect in this workspace |
| --- | --- |
| `make dev` | Start or rebuild the stack after editing source |
| `make dev COMPOSE_PROFILES=prowlarr` | Also start Prowlarr, reachable internally at `http://prowlarr:9696` |
| `make status` | Print the current URLs and storage path |
| `make auth-test` | Test sign-in and session management in an isolated stack using the image built by `make dev` |
| `make isolation-test` | Test two users sharing a download in a disposable stack using the image built by `make dev` |
| `make phase-test PHASE=9` | Exercise provisioning, local torrents, playback, cleanup and resource limits with Chrome and `uv` |
| `make logs` | Follow the service logs |
| `make test` | Check the Blood packages and run application tests in Linux |
| `make jellyfin-test` | Test authentication, permissions, media and revocation against a disposable Jellyfin |
| `make jellyfin-status` | Check Jellyfin health and privileged API access |
| `make jellyfin-users` | List users, administrator roles and disabled accounts |
| `make jellyfin-libraries` | List library IDs, names and paths |
| `make smoke` | Check running services, hardlinks, and read-only Jellyfin access |
| `make down` | Remove the containers and network, keeping data |
| `make reset CONFIRM=1` | Stop and delete this workspace's state volume and `.dev/`, including downloads |

### Jellyfin connection

`make dev` provisions one Jellyfin API key per workspace and verifies it from
the Movies container. The key is stored in `.dev/secrets/jellyfin-key` with
owner-only permissions. Movies mounts the directory read-only. If the key is
revoked and you have changed the admin password, supply the current password
through `DREWH_JELLYFIN_PASSWORD` for one `make dev` run.

If you customized `.dev/data/config/config.yaml` before this integration,
add the following block yourself. Startup only upgrades the original defaults.

```yaml
jellyfin:
  url: http://jellyfin:8096
  api_key_env: JELLYFIN_API_KEY
  library_path: /media
```

`url` is the internal server address. The optional `public_url` is reserved
for browser links. The CLI reads `JELLYFIN_API_KEY` or the file named by
`JELLYFIN_API_KEY_FILE` (the Compose default). Inside the Movies container,
run `torrential jellyfin status`, `torrential jellyfin users`, or
`torrential jellyfin libraries`. Each accepts `--json`.

### Parallel JJ workspaces

Run `make dev` from each workspace root, including fresh `jj workspace add`
checkouts. The resolved checkout path determines the Compose project, image
names, and browser hostnames. Docker assigns loopback ports, which can change
after container recreation. Use the printed `*.localhost` URLs in a browser
that supports them (e.g. Chrome) to keep session cookies separate across stacks.
Use `make down` before moving or forgetting a workspace.

The engine's SQLite database lives in a project-specific Docker volume at
`/data/state` so locking works on macOS. The app sees the ignored `.dev/data`
at `/data`, including `config/config.yaml`, `downloads/` and `libraries/`. This
single mount permits hardlinks. Jellyfin sees only `libraries/` at `/media`
read-only and writes to its own `.dev/jellyfin/` directories. The containers
use Docker's private project network. Keep these development services local.

## Local release rehearsal

See [Deploy and recover Drewh Movies](docs/deployment.md). Run `make phase-test
PHASE=10` for the cumulative media and browser tests followed by the optimized
release rehearsal. `make release-test` runs just the HTTPS and recovery checks.
Both use disposable stacks. The release build creates a versioned local image.

For production, see the [Appbox deployment plan](docs/appbox.md) and
[single-node Swarm stack](deploy/stack.yml) for Movies, Jellyfin and Caddy.

## Upstream documentation

The remaining instructions are historical reference for Torrential. Use
`make dev` for this fork or `make release-image` for the deployment above.
The original pairing, installers, published images, and update service do
not apply to Drewh Movies.

<h1 align="center">torrential</h1>

<p align="center">Find films and shows, and watch them on your computer, phone, or TV while they download.</p>

<p align="center">
  <img src="docs/home.webp" alt="The web app's home page on a Mac, with two titles to continue watching and four saved titles" width="560">
  <img src="docs/home-phone.webp" alt="The same home page on a phone" width="226">
</p>

## Install

On macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/nexxeln/torrential/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/nexxeln/torrential/main/install.ps1 | iex
```

The script puts one file at `~/.local/bin/torrential`, or `%LOCALAPPDATA%\Programs\torrential` on Windows. torrential runs on macOS 14 or later on Apple silicon, on 64-bit Linux, and on 64-bit Windows 10 or later.

The engine starts at login and keeps running, so your phone and TV can always reach it. It resumes downloads after a restart and installs updates when nothing is playing. To stop it starting at login, run `torrential engine uninstall`.

<details>
<summary>Build from source</summary>

torrential is written in [Blood](https://github.com/anomalyco/blood). These commands build it on Ubuntu 24.04 with an Intel Haswell, AMD Zen or newer processor. The last one puts it at `~/.local/bin/torrential`:

```sh
sudo apt-get install -y git curl clang-20 lld-20 llvm-20
curl -fsSL https://github.com/anomalyco/blood/raw/v0.0.19/tools/install/install.sh | sh -s -- --version 0.0.19
export PATH="$HOME/.blood/bin:/usr/lib/llvm-20/bin:$PATH" BLOOD_CC=clang-20

git clone https://github.com/nexxeln/torrential
cd torrential
git submodule update --init vendor/btorrent
blood pkg fetch
pkg/wasm/build.sh target/web && pkg/assets/embed.sh target/web
mkdir -p ~/.local/bin && blood build cli.main --release -o ~/.local/bin/torrential
```

With Nix, run `nix develop` in the cloned folder in place of the `apt-get` and `export` lines. There is no Nix package yet. [pkg/README.md](pkg/README.md) says how to make a release build and run the tests.

</details>

## Run it on a server

On a Linux server, NAS, or seedbox, install with `--server`:

```sh
curl -fsSL https://raw.githubusercontent.com/nexxeln/torrential/main/install.sh | sh -s -- --server
```

The engine then starts when the machine boots, with no one logged in, and listens on the network. The command ends with a QR code and a link that pair your first phone or computer. Paired devices reach the server from any network, and anyone else gets only the pairing page. `torrential server uninstall` turns this off.

Or run it in Docker, for amd64 and arm64. It needs the host's network to name its address in the pairing link and to find TVs, and it keeps settings, state and downloads in `/data`:

```sh
mkdir -p ~/torrential
docker run -d --name torrential --network host --restart unless-stopped \
  --user "$(id -u):$(id -g)" -v ~/torrential:/data ghcr.io/nexxeln/torrential
docker exec torrential torrential devices add
```

Templates for [Unraid](docker/unraid/torrential.xml) and [TrueNAS](docker/truenas/torrential.yaml) set the same up. A newer image updates it. Its config file is `/data/config/config.yaml`.

To watch away from home, install [Tailscale](https://tailscale.com) on the server and on your devices. The pairing link and QR code then use the server's tailnet name, which works from any network with no port opened. With a domain of your own, put [Caddy](https://caddyserver.com) in front, which gets the HTTPS certificate, and set `public_address` in the config file so pairing links use it:

```
tv.example.com {
	reverse_proxy 127.0.0.1:47919
}
```

## Watch on your computer

```sh
torrential web
```

Search by name. Each film or show is one card, not a list of torrents. Press Play. torrential picks a torrent in the language the film or show was made in that suits the screen you watch on, and moves to the next one if it does not start. To change it while you watch, on this screen or on a TV, choose Switch source: the new one goes on from the same place. While you watch, the film gets the bandwidth before other downloads.

What you play goes to a folder that only torrential uses, capped at 20 GiB. When it fills, torrential deletes the plays you watched longest ago, but never the film you watched last or a title you saved. When you remove a download you started yourself, its files go to the Trash, or the Recycle Bin on Windows.

torrential converts MKV files and surround sound for the browser with [ffmpeg](https://ffmpeg.org), and fetches ffmpeg the first time a file needs it.

## Add a phone or a TV

<p align="center">
  <img src="docs/add-device.webp" alt="The Devices page on the Mac, with a QR code, the address mac-mini.local:47919, a six-digit code, and one paired iPhone" width="800">
</p>

On your computer, open **Devices** and choose **Add a device**, or run `torrential devices add`. On a phone, scan the QR code. On a TV, open the address in its browser and enter the code. The device needs no account and stores nothing. The web app works with a touch screen and with a TV remote. A device you did not add sees the pairing page and nothing else.

## Play on TV

<p align="center">
  <img src="docs/play-on-tv.webp" alt="Night of the Living Dead on a phone, with the Play on TV list showing an LG TV and a Samsung TV" width="280">
</p>

LG, Samsung, Sony, and most other smart TVs play over DLNA. On a title page, on your computer or a phone you added, choose **Play on TV** and pick the TV. The phone then works as the remote. torrential sends the TV only copies in a format it plays.

```sh
torrential tv                    # list the TVs on the home network
torrential tv play tt0063350     # play a film on the TV
torrential tv seek 1:02:30       # or pause, resume, volume, and stop
```

## In your terminal

Run `torrential` to open the terminal UI on what you were watching and the titles you saved. Press `/` to find a film or a show, and Enter to open or play it in IINA, mpv, or VLC. Press `d` to see your downloads.

Or run the commands yourself:

```sh
torrential titles night of the living dead   # find a film or a show
torrential play tt0063350                    # watch it in IINA, mpv, or VLC
torrential play tt1748166 s01e02             # or one episode
torrential get tt0063350                     # download it to keep

torrential search arch linux iso             # or search every torrent
torrential get 9b5212 --files '*.iso'        # and download only the files you want
torrential status                            # list your downloads
```

`torrential --help` lists the rest. Every command takes `--json`.

## Private and local trackers

To search a tracker torrential lacks, such as a private one or one in your language, run [Prowlarr](https://prowlarr.com) or [Jackett](https://github.com/Jackett/Jackett), add the tracker there, then give torrential its address and API key:

```sh
torrential indexers add http://localhost:9696 --key <api key>   # adds every tracker you set up in Prowlarr
torrential indexers                                             # whether each answers, and what it carries
```

Search, titles and Play then use those trackers too, also when the engine runs on a server. Jackett's address works the same way, and so does any Torznab feed. The key is kept in `config.yaml`, which only you can read.

## With your agent

```sh
torrential skill install
```

The skill teaches Claude Code, Codex, Gemini CLI, Cursor, and other agents to use torrential. Then ask in plain words, such as "play Night of the Living Dead on the TV" or "download the latest Arch Linux ISO".

## Settings

`torrential setup` shows the screen torrential found on your computer and lets you change it. Films and shows play in the language they were made in. To always get another one when a source has it, run `torrential setup --language hindi`. Film and show details come from Cinemeta and IMDb, and the language each was made in comes from Wikidata, which is asked by the title's IMDb ID. An anime's other names, such as its romaji title, come from AniList, so releases named that way are found. Set everything else in `~/.config/torrential/config.yaml`, or `%LOCALAPPDATA%\torrential\config\config.yaml` on Windows:

```yaml
downloads:
  dir: ~/Downloads/torrents   # default: a torrential folder in Downloads
plays:
  max: 50GiB                  # what plays may take up, default 20GiB
player: mpv                   # for torrential play: iina, mpv, vlc, or a path
subtitles:
  online: false               # do not look for subtitles online
catalog:
  online: false               # do not look up films and shows online
ffmpeg:
  fetch: false                # do not fetch ffmpeg when it is not installed
updates: notify               # say when a new version is out instead of installing it, or off
torrent_interface: wg0        # Linux and macOS: peers, trackers and the DHT use only this network
                              # interface, such as a VPN's, and wait while it is down
public_address: https://tv.example.com  # the address pairing links use, such as a domain in front of a server
```

## It never seeds

torrential never uploads a piece, and a download stops as soon as it finishes. It puts lawful sources such as archive.org first among equal matches. Download only what you have the right to.

## License

MIT. See [LICENSE](LICENSE).
