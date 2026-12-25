# torrential in Blood

The rewrite of torrential 0.8.1 in [Blood](https://github.com/anomalyco/blood). It does what 0.8.1 does, bugs included: no new features, no redesign. `PARITY.md` lists what is done. The Rust crates and the web app stay in the tree as the reference until everything is ported.

## Set up

```sh
curl -fsSL https://github.com/anomalyco/blood/raw/v0.0.19/tools/install/install.sh | sh -s -- --version 0.0.19
sudo apt-get install -y clang-20 lld-20 llvm-20
export PATH="$HOME/.blood/bin:$PATH" BLOOD_CC=clang-20
git submodule update --init vendor/btorrent
blood pkg fetch
pkg/check.sh && blood test core
```

`vendor/btorrent` is the torrent engine, a library of its own. `pkg/check.sh` checks every package here. A bare `blood check` also checks btorrent's own tests, and refuses some that only its workspace can check.

`workspace.blood` pins the version of Blood. `ld.lld` and `wasm-ld` on the path must be version 20.

## The web app

```sh
pkg/wasm/build.sh /tmp/web && pkg/assets/embed.sh /tmp/web
blood build cli.main -o torrential
```

The first command writes the built web app into a folder, each asset named by a hash of its content. It makes the code a seventh smaller where `wasm-opt` is on the path, and says so where it is not. `pkg/release.sh` stops without it. It comes with Binaryen, here version 134: `npm install -g binaryen@134.0.0`, or the archive on [its releases page](https://github.com/WebAssembly/binaryen/releases/tag/version_134). The second has the next build of the program carry it. `pkg/web/assets/app.css` is compiled by Tailwind and committed, so neither needs npm. `pkg/web/app.css` says how to compile it again after a change of classes.

## A release

```sh
pkg/release.sh                              # this machine: a Mac, or either Linux
pkg/release.sh aarch64-unknown-linux-musl   # the other Linux, from here
pkg/release.sh windows                      # dist/windows, for release.ps1 on a Windows machine
```

The archives have the names and contents of 0.8.1's, and `THIRD-PARTY-NOTICES` beside them, so `install.sh`, `install.ps1` and the `Dockerfile` take them as they are. The Linux builds need Docker, for Alpine's musl. Blood links Windows programs with a C runtime a fresh Windows may lack, so `release.sh` stops at LLVM IR there and `release.ps1` links with the static one.

The Linux builds are compiled for size, except the functions in `pkg/order/fast`, which take most of an engine's time and are compiled for speed. They come from `perf record` over launches, listings, searches, a download and serving it. The builds also put the functions an engine runs first in the program, so that Linux loads those and not most of the file. That list is `pkg/order/functions`. After large changes, record it again with `python3 pkg/order/record.py PROGRAM`, where PROGRAM is the release build made with `BLOOD_KEEP_SYMS=1`. Releases carry no source lines (`--strip-blame`), so an error trace of one names no place in the code; a plain `blood build` does.

The Windows program carries the root certificates Mozilla trusts for web servers, `pkg/host/mozilla.pem`, because a new Windows stores only a few of its own. Before a release, `python3 pkg/host/mozilla.py` writes the list anew, with what the archive says of its licence. It leaves out the roots Mozilla trusts only up to a date and those Blood cannot read, and names them.

`blood test` runs only on the system it tests. `pkg/checks` is a program that checks what only Windows or macOS has, and `pkg/checks/windows.ps1` and `pkg/checks/macos.sh` run it with the rest of what has to be tried there.

## Packages

| Package | What it holds |
|---|---|
| `core` | Types and rules every part shares, and the messages between the engine and its clients. No files, clock, or network. |
| `fetch` | The HTTP client. |
| `search` | Search sources, the title catalogue, subtitles, ranking. |
| `samples` | Programs that ask the live services: what each source answers, what a title's search keeps, and recording fixtures. `replay` and `bench` time a search without the network. |
| `torrents` | The engine's orders done by btorrent. |
| `host` | The few system calls Blood's standard library lacks, and folders held open: Linux, macOS and Windows. |
| `daemon` | The engine process: downloads and their state, the HTTP server, casting, playing films and shows, ffmpeg, updates, the login service. |
| `cli` | The command line, and the program itself in `cli.main`. |
| `assets` | The built web app, which the program carries. |
| `tui` | The terminal UI. |
| `checks` | A program that checks the Windows and macOS parts on their own system. |
| `web`, `wasm` | The web app, and its WebAssembly build. |

## Against 0.8.1

```sh
pkg/release.sh && pkg/bench/run.sh
```

It downloads, plays and rests with real torrents, from libtorrent seeds on the same machine, in turns with the released 0.8.1, and prints one table of speed, CPU and memory with the target of each row. It needs Linux, and about two hours for everything. `--only` picks parts and `--runs` how often. There is no network delay between the peers, so the times are of the program's own work.

## Tests

```sh
blood test pkg/daemon                 # one package; -k TEXT picks tests by name
pkg/daemon/home-tests.sh              # the tests that need a home network with a TV in it
pkg/ported-tests.py                   # every test of 0.8.1 has its counterpart, or a reason it has none
```

The tests in `pkg/cli/tests` run a built program, the one `TORRENTIAL_PROGRAM` names. Without it they pass and check nothing. They take 0.8.1 as well as this port, which is how to see that a test asks for what 0.8.1 does. Two of them need a home network, so give them one:

```sh
blood build cli.main -o /tmp/torrential
unshare -rn sh -c 'ip link set lo up && ip addr add 192.168.1.23/24 dev lo scope global &&
  BLOOD_NO_VERDICT_CACHE=1 TORRENTIAL_PROGRAM=/tmp/torrential blood test pkg/cli/tests'
```

Give them a copy of the program, since the tests of updates replace it. `BLOOD_NO_VERDICT_CACHE=1` runs a test again that passed before with another program.

The tests read recordings and expected answers under `crates/`, so those folders have to stay as long as the tests read them there.

## Conventions

- **Core's types are the wire types.** Use them as they are. If one lacks something, add it to `core` in a commit of its own, with a test.
- **JSON is byte for byte what serde wrote.** Derive `core.Wire` where the shape allows it. It takes the attributes of `std.Json` and reads, writes and refuses the same, with one reader for all types where `std.Json` writes out each in full, which came to 1.1 MB of the program. Where the shape does not allow it, write a private `…Wire` struct and convert, as `core/job.blood` does. A type written by the thousand writes its members one by one, which copies nothing. `core/json_tests.blood` holds `core.Wire` to `std.Json`.
- **The words of an enum live in its JSON**, once. `core.codec.word` and `core.codec.of_word` give them.
- **Quote what a person typed with `core.text.quoted`**, which writes what Rust's `{:?}` writes.
- **The outside world is a service** (`needs { … }`), so that tests give a fake one. Nothing reads the clock or the network in passing.
- **Comments say why**, in `///` on declarations. Port the ones in the Rust source that still hold.
- **Every Rust test is ported**, next to the code as `…_tests.blood`. A test of a table keeps the whole table.
- **Every reader of data from the network has a fuzz test.**
- Conventional commits, small, straight to the `blood` branch after `git pull --rebase`.

## Traps

- A constant array of tuples of strings is copied whole at each use. Use a `match`, or an array of plain strings passed as a view.
- `s[a..b]` is a view: `.clone()` it to keep it. There is no `.unwrap()`: `x.get()?` in a test.
- `match (try f()) { .Ok(v) => …, .Err(e) => … }` needs the parentheses. A call that can fail in two ways has to be read into an `Option`: `let n: Option<u64> = try std.text.parse_u64(s)`.
- `.Some(x)` and `.None` need a type from around them: annotate the `let`.
- `@core.Wire(omit_empty: true)` does not take a `bool`: use an `Option<bool>`.
- `@core.Wire(flatten: true)` takes a struct, not an enum. `@core.Wire(tag: "type")` on an enum writes serde's tagged form, and a flattened struct inside a variant works.
- A `Vec` has no `unwrap`, `iter` or `extend_from_slice`: use comprehensions, `for`, `push_bytes`, `find_index`.
- `Map` and `Set` hash without a seed. For keys that strangers choose, use `std.SecureMap`.
- `Task.cancel` cancels the task's whole `scope`, siblings and the scope's own body included. Give a task that ends alone a scope of its own, and cancel last in it.
- Text built one character at a time, and words copied out of a name, made the title rules slower than Rust. Find where a run ends and push or keep the slice: a `Vec<view str>` holds words without a copy, as `core.name.word_views` gives them.
- An `Option` member needs no default to be left out of the JSON that is read.
- `blood build X` builds what `X` reaches, so it can pass while `pkg/check.sh` refuses something else. Run both.

Compare with the Rust version whenever the code has an answer that can be printed: feed both the same inputs, damaged ones too, and compare every line. The core was checked this way on 45,650 release names and 21,641 JSON documents.

- An `extern` for one system must be called under `if std.os.target() is .X { … }`. An early `return` or a call that fails on the other systems does not keep it out of their build.
- On Windows a connection that has written keeps the whole database locked until it closes. The parts of the engine share one there: `daemon.Connections`.

## Known differences from 0.8.1

These are meant to stay, or wait for Blood or a library. Faults and weaker tests that someone still has to mend are the rows of `PARITY.md` that say Open.

- The core refuses or accepts a few damaged JSON documents that serde did not, all of them documents neither version writes: an enum given by its number, a struct given as an array, an error's `details` with no member, a download with a broken `finished_at` or `error` that its state does not use, a search's `anime` given as null, a key's origin with extra members or as `{"config":null}`.
- A search sent with `"anime": false` comes back with that member. 0.8.1 left it out. No torrential client sends it, since both versions leave a false one out when they write a search themselves.
- Unusual addresses read as `std.url` reads them. A `^` in a path is written `%5E`. A `\` straight after the port of a tracker that is not on the web is refused. A host name with capital letters outside ASCII gets another `xn--` name. A path with a part such as `b|` before `..` loses that part.
- Search asks over HTTP/1.1, with a connection for each request under way, where 0.8.1 also spoke HTTP/2. Every new HTTPS connection makes a whole TLS handshake, where 0.8.1 could take up an earlier session.
- A crash inside a source ends the engine, where 0.8.1 reported "the source adapter crashed" and went on.
- A `.torrent` file a listing leads to, whose hashing finishes first, does not come first: hashed results keep the order of the listing.
- A request body the web app's API cannot read is refused with the same status and code, but the reason after "the request body is not the JSON this route takes:" is worded by `std.json`, not serde.
- The web app refuses an answer of the engine that lacks a field or holds an unknown word. The original checked nothing. The engine writes neither.
- A state database whose file ends inside its last page, or with some kinds of damage inside an index, does not start the engine. 0.8.1 started, and met the damage later or never. The reason given for a damaged page is SQLite's general one, "database disk image is malformed", where 0.8.1 also named the page.
- In Chromium 94, which TVs of 2023 have, the web app stays blank: the browser refuses WebAssembly under the page's policy. The original opened there without its styles, as that browser has no cascade layers. In Chromium 108, which TVs of 2024 have, both work.
- On Windows, a player that is a console program gets a console window of its own, a file in use can read as "Access is denied.", and an error's code is the most common one of its kind.
- The engine keeps fewer connections open at once: 97 event streams to the web app at last count, where 0.8.1 kept 700. Up to 64 of those places can be held by devices that are not paired.
- The web app's page allows WebAssembly: its Content-Security-Policy has `'wasm-unsafe-eval'`, which the original had no need of.
- When a rule of the database refuses a change, the error ends with "constraint failed". SQLite named the rule, or gave the words of the trigger that refused it, which `bsqlite` does not keep.
- Before it migrates a database, the engine copies the file, where 0.8.1 had SQLite write a new one. At each start it reads the whole file as it opens it and checks the tables' rules, where 0.8.1 ran SQLite's `quick_check`.
- When the note about a file going to the Trash cannot be written because of an invalid argument, the reason given is that the disk cannot move the file in one step. 0.8.1 gave the system's words.
- The engine's address for `torrential connect` may hold letters from any language, but rare ones are not folded as the original did: `①.com` stays as typed where 0.8.1 read `1.com`, and a broken `xn--` name is tried where 0.8.1 refused it.
- A DNS server that never answers holds a request past its time limit, and past a cancel, until the system's own lookup gives up. In one try with a limit of 2 s that took 20 s, where 0.8.1 stopped at 2 s.
- A proxy whose own address starts with `https://` is refused with an error. 0.8.1 could use one.
- An HTTPS server that sends a CA certificate whose basicConstraints is not marked critical is refused, and a root in the system's store whose authorityKeyIdentifier has no key ID is passed over, so its servers count as signed by nobody known. 0.8.1 accepts both. Private CAs of companies and home servers can have such certificates. Blood's `tls` decides this.
- An expired certificate, or one for another name, is named as such without the dates and names 0.8.1 added.
- A name with several addresses gets one time limit for all of them when the program connects to an engine. 0.8.1 gave each address its own.
- An update or a fetched ffmpeg that unpacks to more than 256 MiB or 1 GiB is refused, and so are some damaged archives that 0.8.1 still read. The published checksum refuses a damaged one first. Errors about archives are worded differently.
- An ffprobe report with bytes that are not UTF-8 in a string, or with `[]` at the top, is called bad. 0.8.1 read it.
- A release on its trial run does not get environment variables that are not UTF-8. A program that ended with a core dump is described without "(core dumped)".
- Of two screens of the same size on Linux, the first by name counts. In 0.8.1 it was the first the folder listed.
- ffmpeg runs in a process group of its own, so a signal to the engine's group does not reach it. It ends when the engine closes its connection, and about 100 ms after the page leaves.
- When the engine stops while ffmpeg is fetched, the page's connection closes without the message "the ffmpeg fetch stopped before it finished".
- Without a network, the search for online subtitles answers at once that there are none. 0.8.1 took 8 s to say the same.
- When a signal ends or suspends the terminal UI, or a part of it crashes, the terminal is put back first. 0.8.1 left it raw, and after a crash in the background it went on drawing.
- The web app is larger: 0.73 MB of code where 0.8.1 had 0.43 MB, and 0.31 MB against 0.13 MB as the engine sends it, packed.
- Settings, paired engines, the engine's token, the login service's file and a pulled film are flushed to the disk before the command says they are saved, and `pull` flushes about every second and notes in `FILE.part.flushed` how far it got. 0.8.1 left that to the system, so a power cut could empty them. When a pull goes on and finds 512 bytes of zeros after that point, or a zero at the end, it copies from that point again.
- `torrential connect` moves a damaged list of paired engines to `remotes.json.damaged` and starts a new one. 0.8.1 stopped there.
- On Windows, `pull` refuses every file name with `\` or `:`. 0.8.1 read `\` as the end of a folder's name, and refused `:` only behind a drive's letter.
