# Design and invariants

A CLI invocation and an MCP request share a Rust state machine. Each store is
one SQLite database. A transaction takes the current focus, refreshes the
registered observations and applies one operation. An immediate write lock
serializes concurrent writers. Job execution and waiting happen outside
transactions. A job holds an OS file lock until it records its exit. A
subsequent observer can detect a lost wrapper by acquiring that lock.

## Evidence

A watch is a named observation. A note or job can depend on several content
watches. Each observed difference invalidates every dependent item, including
archived items. Juggler records the first input that changed. A running job
retains that marker and becomes stale on completion even after a successful
exit. Stale notes omit their text. A stale job retains its historical exit
code. Use the status field to decide whether it is current.

- A file watch hashes mode, size and content with SHA-256.
- A tree hashes sorted, length-prefixed raw names, directory boundaries,
  modes and file bodies. It includes hidden and ignored files. Choose a
  narrow directory such as `src`. The cap is 4,096 entries, fewer than 32
  nested directory levels under the root and 16 MiB of file data per watch.
- A progress watch compares inode, length and modification time and returns
  only the length. It reads no log text.
- Inaccessible inputs, unsupported file types, symlinks and mount crossings
  yield `unavailable`. Oversized scans yield `too_large`. Changes detected
  during a read can yield `changing`. All three invalidate previous evidence.

Reads reopen paths relative to directory file descriptors using Linux
`openat2`. This avoids a separate link-resolution step. A directory scan
is a sequence of observations, not an atomic filesystem snapshot. Files can
change between observations. There is no background daemon. A pending wait
checks immediately, then backs off from 250 ms to two seconds. Long scans or
lock contention can extend the observed timeout. Use small inputs.

## Selection and history

Within each priority class the most recent revision comes first.

| Priority | Contents                                                  |
| -------: | --------------------------------------------------------- |
|        0 | Pins                                                      |
|        1 | Stale or failed results, interruptions and watch warnings |
|        2 | Running and successful jobs                               |
|        3 | Active notes                                              |
|        4 | Healthy watches                                           |

Archived items stay out of snapshots. Priorities 0 and 1 are mandatory.
Other entries are included if the full item fits. The budget counts the
UTF-8 bytes of the compact JSON items array, including brackets and commas.
The envelope is extra. `over_budget` signals mandatory overflow. Use
`explain` with the same budget to inspect decisions. Deltas are unbudgeted
so changes never disappear solely because of ranking.

The last 1,024 events per focus contain time, revision, name, status and
item byte count. `replay --limit 20` returns a chronological window.
It cannot reconstruct old text. A cursor combines a random focus ID with
its revision. A future, expired or foreign cursor fails explicitly.

## Persistence

The state directory is `$XDG_STATE_HOME/juggler` or
`$HOME/.local/state/juggler`. The database filename is the SHA-256 of the
canonical root bytes, a zero byte and the session name, followed by
`.sqlite3`. Adjacent lock files contain no command arguments. Keep state
outside watched trees. Moving a checkout starts a new namespace. Reusing an
old path and session can restore old notes. Change sessions for new work.
