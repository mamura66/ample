# ample

`ample` is a command-line tool that shows what is taking space on your Mac
and says what each thing is. It looks for files your own tools can make
again: build caches, package caches, container disks, AI model weights, app
caches.

**It never deletes anything.** The program and its library contain no code
that deletes, moves, truncates or changes a file, and you can check that: the
whole thing is here. (The tests write only inside temporary folders they
create themselves.)

## Install

```
brew install mamura66/tap/ample
ample scan
```

That installs the official pre-built `ample` 0.1.0 from amplecapacity.com.

To build from this source instead (Rust, macOS):

```
cargo build --release
./target/release/ample scan
```

The binary is at `target/release/ample`. It has only the read-only commands
listed below. The pre-built release and a build from this source can differ in
which commands they offer.

A build from source reads its rules from the `catalog/` folder in this
repository; the Homebrew install ships them with the program.

## Commands

| Command | What it does |
|---|---|
| `ample scan [PATH]` | Measure what can be made again, grouped by kind. `--json` for machine output. |
| `ample explain <PATH>` | Say what one folder or file is, and what happens if it goes. |

## Sample output

A scan of a small demo folder (the path is shortened):

```
AmpleCapacity scan — /Users/demo
Profile: developer

Reclaimable: 175.0 MB (Everyday 0 bytes, Developer-only 175.0 MB)

This total may be higher than what you would actually get back. Some files here could share disk space with other files, a filesystem feature Apple calls cloning, and there is no cheap way to tell which ones do. What is below is what this scanner can see, not a promise of what you would recover.

AI models                   90.0 MB   developer   Ask me    1 item
Apple developer             60.0 MB   developer   Safe      1 item
Package caches              25.0 MB   developer   Safe      1 item

Every path in this scan was readable.
Scanned in 0.2s.

Get this space back, with seven days to put anything back, in AmpleCapacity Z: https://amplecapacity.com
```

`ample explain` on one of those folders:

```
~/.npm                                                          25.0 MB

  What it is      Downloaded packages npm keeps so it doesn't fetch them again on your next install.
  If removed      Your next install downloads packages again.
  Last used       2026-12-07
  Verdict         Comes back on its own if removed (safe)
  Rule            pkg.npm-cache
```

## The catalog

`catalog/*.yaml` holds the rules. Each rule says what a folder is, whether it
comes back on its own, and what it costs to make it again. Rules that match
paths have a fixture under `catalog/fixtures/` that proves what they match and
what they leave alone. The rules are meant to be read, argued with and
improved: open an issue or a pull request for a tool we do not know yet.

## Layout

| Path | What |
|---|---|
| `crates/ac-core` | The walker, the matcher and the catalog loader. It uses `ed25519-dalek` only to check the signature of a catalog file |
| `crates/ac-cli` | The `ample` command |
| `catalog/` | The rules, their advice and their fixtures |

## AmpleCapacity Z

AmpleCapacity Z is the paid Mac app built on the same catalog. It can also
move what a scan finds, to a vault where it stays for seven days so anything
can be put back. That part is not in this repository. The scan here is the
same measurement the app starts from. Details and pricing:
https://amplecapacity.com

## Licence

MIT. See `LICENSE`.
