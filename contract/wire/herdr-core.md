# herdr-core

How Roamgate speaks to herdr-core (`hc`), the terminal core the Herdr app
runs on. The protocol is the core's own (its `schema/README.md` and
`schema/hc.openrpc.json`, protocol generation 1); this file is what
Roamgate takes of it and the rules it adds, held by `crates/roamgate-core`
and `contract/vectors/core-bin.json`, `core-frames.json` and
`core-events.json`. The server does not run a core yet: `roamgate doctor`
reports one, and the crate's tests run the pinned release in a sandbox.

## The core on this machine

- Found as the Herdr app finds it: the configured path (`~/` allowed), then
  PATH and the usual install folders (`~/.local/bin`, `/opt/homebrew/bin`,
  `/usr/local/bin`, `~/.local/share/mise/shims`, `~/.nix-profile/bin`,
  `/run/current-system/sw/bin`, `~/.cargo/bin`; on macOS the core's app
  bundle under `~/.local/share/herdr-core`; on Windows
  `%LOCALAPPDATA%\Programs\herdr-core`), then the login shell's PATH
  (`$SHELL -lc`, 3 s at most). In each folder `herdr-core` is tried before
  `hc`; a candidate counts only if `--version` prints `hc X.Y.Z`.
  `HERDR_CORE_DIRS` (tests) replaces every place but the configured one.
- Its owner: `homebrew`, `nix` or `mise` from its real path, or `system
package manager` when its folder can't be written; none for a plain
  install.
- The oldest core Roamgate runs is the repository's `core-version`. An
  older core is updated with `hc update --json --version <min>` (at least
  that version, never a downgrade; a core before 0.1.5 takes plain `hc
update --json`), unless it has an owner: then its owner's command is
  named and nothing runs. After a Roamgate update the target is the latest
  release (`<releases>/core/latest.json`) only when its `generation` is
  Roamgate's, else the minimum.
- With no core, the official installer runs: `curl -fsSL
<releases>/core/install.sh | sh` (`irm <releases>/core/install.ps1 |
iex` on Windows), `<releases>` being `HERDR_RELEASES_URL` or
  `https://releases.herdr.dev`, `HC_INSTALL_DIR` passed through; the core
  is then `<dir>/herdr-core`, `<dir>` defaulting to `~/.local/bin`.

## Hello

A connection (the core's socket, or the stdio of `hc connect`, `ssh host
hc connect` for a remote core) starts with `hello {"framed": true}` as a
plain-mode line; framed mode starts right after its answer's line. A core
serves Roamgate when its `generation` is 1, its version is at least
`core-version` and its `methods` hold every one Roamgate calls:
`terminal.run`, `terminal.list`, `terminal.kill`, `terminal.label`,
`terminal.attach`, `terminal.keep`, `doc.get`, `doc.set`,
`events.subscribe`. A newer generation asks for a Roamgate update; an older
one, or an older version, for a core update.

## Framed mode

Frames are `[channel u32 LE][kind u8][len u32 LE][payload]`, the payload at
most 16 MiB (a longer one ends the connection). Calls run side by side on
channel 0, each a JSON-RPC message in one DATA frame, matched to its
answer by id. Frames of another channel go to its stream; those that come
before the call that opened it is answered wait for it. A stream's reader
sends CREDIT with the bytes it consumed once they reach a quarter of the
256 KiB window. An error answer's `data.kind` (`not_found`, `conflict`,
`unavailable`, ...) and `data.hint` are kept with its message.

## Events

`events.subscribe` answers a snapshot (`seq`, terminals) and, in framed
mode, the channel its notifications come on as JSON lines. Each `event` is
applied to the snapshot as the core's README says; one whose `seq` is not
above the snapshot's is dropped. `missed` replaces the snapshot and means
every watched document must be read again, as a `doc` event means for its
document. A terminal whose labels stop matching the subscription's label
filter leaves the snapshot. When the connection ends, Roamgate says so,
waits (0.5 s, doubling to 10 s, back to 0.5 s after a connection that
worked) and subscribes again, starting from the new snapshot: `seq` restarts
with each core process.

## Documents

`doc.get {name, on?}` reads a document and its version (0: never written);
`doc.set {name, value, version, on?}` writes only at that version and
answers the new one, a stale write failing with kind `conflict`.

## The layout document

A machine's spaces, tabs and panes are its core's `herdr-app` document, in
the Herdr app's format, so the app, Herdr Mobile and Roamgate show and edit
the same layout: `{spaces: [{id, name, folder, tabs: [{id, name, root}]}]}`,
where `root` is a node: `{id, kind: "row" | "column", children}`,
`{id, kind: "stack", children, active}` or a pane
`{id, kind: "block", content: {terminal}}`, each with an optional `size`
(`{px}` or `{weight}`) and floating panes in `floating`. A document never
written reads as no spaces; a tab without a root has an empty row. Fields
and kinds Roamgate does not know are kept as written. New ids are a prefix
(`s`, `t`, `p`, `n`) and 32 hex digits.

Edits follow the app's rules: splitting a pane in the axis of its container
adds the new pane after it, otherwise wraps both in a new container; removing
a pane drops a container left with one child for that child (keeping the
container's size), and a container left empty with it; closing a tab's last
pane closes the tab, and a space's last tab the space. A pane moves only
inside its tab: onto another pane they swap places, onto an edge it splits
that pane on that side. Closing answers the terminals that closed, which
Roamgate then kills (one already gone is no error).

Roamgate writes a machine's document through one writer per process: each
edit reads the document, applies its change and writes at the version read;
on `conflict` it reads and applies again, up to 8 times, then fails as busy.
An edit that changes nothing writes nothing. Read through another machine
(`on`), ids are qualified with that machine (`machine/id`); they are written
back in that machine's own ids.

Labels (the app's `docs/labels.md`): `herdr.seen` is the last turn a person
looked at, written only to raise it and once per turn per screen, or to mark
an agent unread (its turn minus one); an agent `blocked` or in `error` needs
the person, `working` works, otherwise a turn above `herdr.seen` is done and
none is idle. `herdr.pinned`, non-empty, pins. A terminal Roamgate starts is
labelled with `herdr.space`, `herdr.tab` and `herdr.seen: 0`, so a client
that does not find it in the document can place it. Roamgate's own labels
start with `roamgate.`. Vectors in `contract/vectors/herdr-app-doc.json`.
