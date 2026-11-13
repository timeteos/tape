# 0010. Changing library stops the world

- Status: Accepted, implemented (`tape-app`, `TapeApp::set_state`)
- Date: 2026-11-13

## Context

`tape-app` is in one state at a time: loading, error, setup (no library) or
app (a library is open). An open library has work in flight: playback and
its listens to write ([0001](0001-operation-log-and-replication.md),
"When they are written"), an import ([0006](0006-importing-files.md)),
syncing ([0004](0004-network-and-pairing.md)), the views being computed.

The state changes rarely: when the app opens, when a library is created or
joined, when the device leaves a library, when the app quits. The question
is what happens to the work in flight when it does.

## Decision

A change of state is a stop-the-world event. The open library is closed
completely, then the next state is installed. Two libraries are never open
at once, and nothing of the old one runs beside the new one.

The change waits for the close. It is allowed to be slow: it holds the
command queue and the thread that asked for it, for as long as closing
takes, up to the close deadline of three seconds.

```mermaid
sequenceDiagram
    participant C as Caller (command, startup, quit)
    participant T as set_state
    participant L as Open library's session
    participant U as UI

    C->>T: install the next state
    T->>L: close
    L->>L: playback closed, no new playback command
    L->>L: current play ended, listens written
    L->>L: session tasks aborted (sync, import, views, marks,<br/>the playback and files command workers)
    L->>L: members no longer trusted, tickets withdrawn
    L-->>T: closed, or the deadline passed
    T->>T: state replaced, session generation + 1
    T-->>U: new session published
    T-->>C: done
```

- **Order of the close.** Playback is closed first, so that no command
  starts it again. The listens are written while the catalog is still
  open. Only then are the session's tasks aborted.
- **Commands.** Every command carries the generation of the session it was
  sent for. A command sent for the old session is refused when sent, or
  dropped when it reaches the controller: it never runs against the next
  state. A playback or file command already handed to its worker
  (`crates/app/README.md`, "Controllers") is cut with that worker, like
  any other session task.
- **The deadline.** Past three seconds the change goes on, and what is
  stuck is logged. A task that ignores the abort holds only its own
  library, so it cannot reach the next one. Listens not written by then
  are lost.
- **Quitting.** Quitting closes the open library the same way and installs
  nothing after it.
- **What does not stop.** The device's own services live as long as the
  app: the network listener and the downloader
  ([0005](0005-downloads.md)). A download already running finishes; the
  library finds its file when it is next opened.

## Alternatives considered

- **Install the next state at once and close the old library in the
  background.** The change would be instant. Two sessions would then run
  together, each with tasks writing to the device's services, and every
  one of those services would need to know which library a write is for.
  The code had this shape before; it needed a list of sessions still
  closing and a guard on each shared slot.
- **An asynchronous change that frees the command queue while closing.**
  Nothing useful can be done with the queue meanwhile: the commands in it
  are for a library that is going away.

## Consequences

- Code of a library session may assume it is the only one: no check that
  "the library is still the open one" is needed anywhere.
- Work that must survive the change belongs to the device, not to the
  session.
- A slow change of library is not a defect. A change that takes longer
  than the deadline is, and is logged.
