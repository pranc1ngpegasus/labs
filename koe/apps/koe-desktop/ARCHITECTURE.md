# koe desktop architecture

This file explains how the parts of the desktop app move. Read it before you change `apps/koe-desktop/src/app.rs`, `apps/koe-desktop/src/engine.rs`, `apps/koe-desktop/src/dictation_worker.rs`, or `apps/koe-desktop/src/state.rs`.

`apps/koe-desktop/README.md` says what the app does and why it is built on GPUI and `tray-icon`. This file says which thread does what, which event type crosses which boundary, and which thread waits on which.

It sits beside the desktop app's `README.md`, so the architecture file is the first thing a reader of the app finds.

Every claim here was read from the source at commit `a53cded`. Entries name symbols rather than line numbers, because line numbers drift and a symbol survives a rename of its neighbours. Section 6 gives the commands that check this file against the code.

Each diagram stays well inside the frame GitHub draws it in, which is about 981 units wide at a 1400 pixel viewport. A diagram wider than that is drawn taller than its frame and loses its bottom, which happened to the threads figure and the sequence figure before their labels were shortened. Section 6 measures a rewrite before you commit it.

Three details below are stated for the platform they hold on. `global-hotkey` runs a manager thread on X11 only: the macOS backend installs a Carbon and event-tap handler on the main run loop, and the Windows backend uses a hidden window plus a watcher thread per press. `tray-icon`'s menu-watcher thread belongs to its Linux `ksni` backend, and this crate builds `tray-icon` with `default-features = false` elsewhere, so macOS and Windows run no such thread.

## 1. Threads and lifetimes

Three lifetimes cover every thread. The process runs the GPUI main thread, the hotkey manager, and the tray watcher. A take runs a recorder thread, one capture thread per source, one model thread, and one recognition thread per source. A dictation runs one worker thread, one model thread, and one recognition thread.

The frame loop is the one loop that is not a thread. `app::run` starts it with `cx.spawn`, and GPUI runs that future on the main thread, so it shares a thread with the window and the tray. It belongs in the table because it is what polls every worker, but it never blocks the thread it runs on.

| Thread | Starts at | Lifetime | Handle held by | Blocks on | Ends when |
| --- | --- | --- | --- | --- | --- |
| GPUI main, running the frame loop | `app::run` | process | GPUI | the platform event loop, and `timer(delay)` or `Wake::wait` inside the loop | `cx.quit()` |
| `koe-recorder` | `engine::Session::start` | one take | nobody, the handle is dropped; `engine::Session` holds the stop flag, the pause flag, the output path, and the event receiver | joining its capture threads | the file is finalized and every session is finished |
| capture thread, one per source | `scope.spawn` in `engine::run` | one take, one per source | `thread::scope` | `CaptureStream::read` | the stop flag is set and the blocking read returns |
| `koe-transcript-model` | `engine::spawn_transcription` | one take | nobody, the handle is dropped | `MODEL_LOAD`, then `Transcriber::new` | a stop check, or the work finishes |
| `koe-transcribe` | `actor::Task::spawn` | one stream, one per `LiveSession` | `LiveSession.handle` | `commands.recv()` | `Command::End`, or the command channel closes when `LiveSession` drops |
| `koe-dictation` | `dictation_worker::Session::start` | one dictation | nobody, the handle is dropped; `dictation_worker::Session` holds the stop and cancel flags, the report receiver, and the shared live transcript | `CaptureStream::read` | the read returns after the flag is set; the thread then runs the final inference and types the text |
| `koe-dictation-model` | `dictation_worker::capture` | one dictation | nobody, the handle is dropped | `MODEL_LOAD`, then `Transcriber::new` | a stop check, or the work finishes |
| CoreAudio render callback | `render_callback` in `koe-capture-macos` | one capture stream | the HAL | invoked once per audio buffer | `AudioOutputUnitStop` in `Unit::drop`, when the stream drops |
| `global-hotkey` manager, X11 | `Hotkeys::new` | process | `Hotkeys` | a 50 ms poll inside the library | `Drop` asks it to stop, and does not join it |

The recorder and dictation threads run to completion on their own. Neither `engine::Session` nor `dictation_worker::Session` can join its thread, so dropping a session asks it to stop and returns. `koe-transcribe` is the one worker whose handle a session keeps, which is why `LiveSession::finish` can wait for it.

Several more threads come from libraries. GPUI's background executor owns its own workers and timer thread. `tray-icon`'s Linux `ksni` backend runs a menu watcher that is joined when `TrayIcon` drops, and a D-Bus service thread beside it. `arboard` starts an X11 clipboard thread on the first Linux paste and never stops it. On Windows, `global-hotkey` starts a watcher thread per press.

On Linux the capture read is `pa_simple_read` on the capture thread itself, so a Linux take spawns no extra thread for audio.

```mermaid
flowchart TD
    subgraph proc["Process"]
        UI["GPUI main<br/>app::run<br/>frame loop"]
        HK["hotkey<br/>manager"]
        TRAY["tray<br/>watcher"]
    end

    subgraph take["One take"]
        REC["koe-recorder<br/>engine::Session"]
        SRC["capture<br/>per source"]
        MODEL["transcript<br/>model"]
        TR["koe-transcribe"]
        HAL["render<br/>callback"]
    end

    subgraph dict["One dictation"]
        DICT["koe-dictation"]
        DMODEL["dictation<br/>model"]
        DTR["koe-transcribe"]
    end

    HK -->|"presses"| UI
    TRAY -->|"actions"| UI
    UI -->|"start"| REC
    UI -->|"start"| DICT
    REC -->|"scope"| SRC
    REC -->|"spawn"| MODEL
    MODEL -->|"live"| TR
    SRC -->|"feed"| TR
    HAL -->|"queue"| SRC
    DICT -->|"spawn"| DMODEL
    DMODEL -->|"live"| DTR
    DICT -->|"feed"| DTR
```

### Which thread waits on which

The shell never blocks on a worker. It reads `engine::Session::poll` and `dictation_worker::Session::poll`, both of which are `try_recv`, from the frame loop. Every wait below is inside a worker.

- **The recorder joins its capture threads.** `engine::run` collects each scoped handle with `handle.join()` to pick up the thread's `SourceExit`. `thread::scope` would join them anyway. A capture thread only returns once its blocking read returns, so a stuck device holds the recorder here.
- **The recorder joins every recognition thread.** After the file is finalized, `finish_transcriptions` calls `LiveSession::finish` per source, which sends `Command::End`, joins the actor, and then blocks on the reply. Both the join and the reply read are unbounded, and the doc comment on `finish` says so. A native call that never returns inside the engine keeps the take in `Stopping` forever.
- **Neither `Drop` waits.** `Drop for engine::Session` and `Drop for dictation_worker::Session` set the stop flag and return. Dropping the last handle lets the process exit while `koe-recorder` is still flushing. `Shell::quit` stops both sides, gives them two seconds to report, and calls `cx.quit()` when the deadline passes.
- **`LiveSession` has no `Drop`.** Dropping one detaches the actor. The actor's `commands.recv()` fails once the sender drops, so it returns, sends the transcript to a reply nobody reads, and exits.
- **Two model threads are never joined.** `koe-transcript-model` and `koe-dictation-model` drop their `JoinHandle` at the spawn site, so their exit is unobserved. They stop at their next stop check.
- **`koe-transcribe` is joined only by `LiveSession::finish`.** Everywhere else the thread is detached.

A panic in `koe-recorder` before it sends `Finished` leaves the shell with `session: Some(..)` and no report. The two second quit deadline is the only way out.

## 2. One take, end to end

The normal path of one microphone take. `Warning` and the second source are left out.

```mermaid
sequenceDiagram
    autonumber
    participant SH as Shell
    participant PH as Phase
    participant RC as Recorder, capture
    participant TR as Transcribe

    Note over SH: start pressed
    SH->>PH: Event::Start(plan)
    PH-->>SH: Action::Start
    SH->>RC: Session::start
    RC->>RC: scope spawns capture
    RC-->>SH: Opened
    SH->>PH: Event::Opened
    PH-->>SH: Arming to Recording

    loop each block
        RC->>TR: feed
        TR-->>RC: Committed
        RC-->>SH: Transcript, Draft
    end

    loop each tick
        SH->>RC: poll
    end

    Note over SH: stop pressed
    SH->>PH: Event::Stop
    PH-->>SH: Action::Stop
    SH->>RC: stop flag
    RC->>RC: join, finalize
    RC->>TR: End, join
    TR-->>RC: Transcript
    RC-->>SH: Finished
    SH->>PH: Event::Finished
    PH-->>SH: Done
```

`feed`, the block loop, and `Opened` all run on a capture thread, not on `koe-recorder`. The recorder spawns one capture thread per source and later joins them. The diagram puts both in one column because a sequence line cannot show one thread spawning another, and a fifth column pushes the figure past the width GitHub draws.

The shutdown order matters and the code comments say why. The capture threads stop first. The recorder finalizes the file next. Every recognition session finishes last, because `LiveSession::finish` can block inside the engine, and a stuck flush must not leave the audio file unfinalized.

## 3. Event types by layer

Seven rows cover every type that carries an event or a command across a thread boundary. Five more cross a boundary once, as the value a thread is started with or the result it produces, and they are listed after the table. Each layer restates what it needs in its own vocabulary.

| Type | Crate and module | Variants | Produced by | Consumed by |
| --- | --- | --- | --- | --- |
| `EngineEvent` | `koe-transcribe-core`, recognition | `Committed`, `Volatile` | the speech backend | the actor, through `EngineSession::poll` |
| `Event` | `koe-transcribe-core`, recognition | `Committed { text, start_ms, end_ms }`, `Volatile { text, revision }` | the actor's `drain` | `LiveSession::poll` on the caller's thread |
| `Command` | `koe-transcribe`, session control | `Audio(Vec<f32>)`, `End` | `LiveSession::feed` and `finish` | the actor's `recv` loop |
| `EngineEvent` | `koe-desktop::engine`, desktop | `Opened`, `Lost`, `Warning`, `Transcript`, `Draft`, `Finished` | the recorder and capture threads | `Shell::poll_engine` |
| `state::Event` and `state::Action` | `koe-desktop::state`, state machine | `Start`, `Opened`, `Lost`, `Stop`, `Pause`, `Resume`, `Finished`, `Dismiss`, and `Start`, `Stop`, `Delete`, `Pause`, `Resume` | the shell, the tray, and the recorder's events | `Phase::reduce`, then `Shell::run` |
| `DictationEvent` and `DictationAction` | `koe-desktop::dictation`, state machine | `Finished`, `Dismiss`, and `Start`, `Stop`, `Cancel`, `Refuse` | the worker report and the window | `Dictation::reduce`, then `DictationControl::run` |
| `Report` | `koe-desktop::dictation_worker`, dictation worker | `Pending`, `Done(Box<DictationOutcome>)`, `Lost` | `Session::poll`, on the thread that calls it | `DictationControl::poll` |

`Report` is not a message. `Session::poll` builds it on the calling thread from what the channel holds, so `Pending` is an empty channel and `Lost` is a closed one. The thread sends `Box<DictationOutcome>`, and `Report` is the shape the shell reads that through.

The values that cross once are the plan a thread starts with and the result it hands back. `SessionPlan` and `TranscriptionPlan` go from the shell into `engine::Session::start`, and `SessionPlan` carries a `TranscriptionPlan` holding the `Model` the model thread loads. `DictationPlan` does the same for a dictation. `Completion` comes back on `EngineEvent::Finished`, and `DictationOutcome` comes back on `Report::Done`.

Two more types carry intent toward the shell. `tray::TrayAction` (`Start`, `Stop`, `CancelDictation`, `Show`, `ShowSettings`, `OpenFolder`, `Quit`) comes from the menu. `dictation_control::Press` (`Refused`, `Failed`) is the answer to one hotkey press. The recognition crates have no `Report`, and the press type is in `dictation_control`, not `hotkey`.

```mermaid
flowchart TD
    CMD["session: Command<br/>Audio, End"]
    CE["recognition: EngineEvent<br/>Committed, Volatile"]
    CEv["recognition: Event<br/>with revision"]
    REPLY["session: reply<br/>Transcript or<br/>Incomplete"]
    DE["desktop: EngineEvent<br/>Opened, Lost, Warning<br/>Transcript, Draft,<br/>Finished"]
    SE["machine: state Event<br/>and Action"]
    DDE["machine: DictationEvent<br/>and Action"]
    REPT["worker: Report<br/>Pending, Done, Lost"]
    PRESS["worker: Press<br/>Refused, Failed"]
    TA["source: TrayAction"]
    HKEV["source: GlobalHotKeyEvent"]
    SURF["surface: window,<br/>HUD, tray"]

    CMD --> CE
    CE -->|"actor drain"| CEv
    CEv -->|"engine drain"| DE
    CEv -->|"LiveText"| SURF
    REPLY --> DE
    DE -->|"poll_engine"| SE
    DE -->|"poll_engine"| SURF
    REPT -->|"control poll"| DDE
    PRESS --> SURF
    TA -->|"handle_tray"| SE
    HKEV -->|"toggle"| PRESS
```

### Conversions

| From | To | Function | Mapping |
| --- | --- | --- | --- |
| `EngineEvent::Committed` | `Event::Committed` | `actor::Task::drain` | copies the fields and appends a `Segment` |
| `EngineEvent::Volatile` | `Event::Volatile` | `actor::Task::drain` | increments the revision counter and carries it |
| any other `EngineEvent` | dropped | `actor::Task::drain` | wildcard arm, so a new backend variant is silent |
| `Event::Committed` | `engine::EngineEvent::Transcript` | `engine::drain` to `emit_utterance` | stamps `at` from `start_ms`, drops `end_ms` |
| `Event::Volatile` | `engine::EngineEvent::Draft` | `engine::drain` | stamps `at` with the arrival time, drops `revision` |
| any other `Event` | dropped | `engine::drain` | wildcard arm on a non-exhaustive enum |
| a segment past the last emitted one | `EngineEvent::Transcript` | `engine::finish_transcription` | replays what a batch model reports at the stop |
| end of a source | `EngineEvent::Draft` with empty text | `engine::finish_transcription` | the empty text is the clear signal |
| a device or recorder error | `EngineEvent::Lost` | `engine::pump` | the error's `Display` becomes `message` |
| `EngineEvent::Opened` | `state::Event::Opened` | `Shell::poll_engine` | unchanged |
| `EngineEvent::Lost` | `state::Event::Lost` | `Shell::poll_engine` | also sets the window notice |
| `EngineEvent::Finished` | `state::Event::Finished` | `Shell::poll_engine` | saves the transcripts first, then reduces |
| `EngineEvent::Warning`, `Transcript`, `Draft` | shell fields | `Shell::poll_engine` | drawn and never reduced into the phase |
| `Report::Done` | `DictationEvent::Finished` | `DictationControl::poll` | unchanged |
| `Report::Lost` | `DictationEvent::Finished` | `DictationControl::poll` | synthesizes a `Thread` failure so no state waits forever |
| `Report::Pending` | nothing | `DictationControl::poll` | returns early |

### Threads against event types

Which thread holds which end of each type. A dash means the thread never touches that type.

| Thread | Sends | Receives | Calls |
| --- | --- | --- | --- |
| GPUI main, the UI | `state::Event` into `Phase::reduce`, `DictationEvent` into `Dictation::reduce` | `EngineEvent` through `Session::poll`, `Report` through `DictationControl::poll`, `TrayAction`, press counts | `Shell::run` for each `Action` |
| frame loop, on the main thread | nothing | nothing, it calls `Shell::tick` and acts on the `Tick` it returns | `Shell::tick`, `Wake::wait`, then opening the window, closing the HUD, and quitting |
| `koe-recorder` | `Finished`, the `Draft` with empty text that clears a source's tail, and the `Warning` for a dead capture thread, a missing transcript, an incomplete one, or dropped audio | nothing | the joins, `Recorder::finish`, `LiveSession::finish` |
| capture thread | `Opened`, `Lost`, `Transcript`, `Draft`, and the `Warning` for a dropped backlog or a stopped transcription | `Event` through `LiveSession::poll`, and the ready channel's `Result<LiveSession, String>` | `CaptureStream::read`, `Recorder::write`, `LiveSession::feed` |
| `koe-transcript-model` | only the ready channel's `Result<LiveSession, String>`. The capture thread turns its error into the `Warning`, and the recorder turns a failed spawn into one | nothing | `Transcriber::new` and `transcriber.live` |
| `koe-transcribe` | `Event`, the reply `Transcript` or `Incomplete` | `Command`, and the speech backend's `EngineEvent` | `EngineSession::feed`, `finish`, and `poll` |
| `koe-dictation` | `Box<DictationOutcome>`, and `Command::Audio` and `Command::End` through `LiveSession::feed` and `finish` | `Event` through `LiveSession::poll` | the platform's text insertion |
| `koe-dictation-model` | the ready channel's `Result<LiveSession, DesktopError>` | nothing | `Transcriber::new` and `transcriber.live` |
| CoreAudio render callback | nothing | nothing | fills the capture pipeline's sink, so the capture thread's `read` has audio |
| `global-hotkey` manager | press ids into the process-wide queue | nothing | the press count that `Hotkeys::presses` drains |
| ksni service thread, and the menu watcher beside it | `TrayAction` into the tray queue, from the menu's activate handler on the service thread. The watcher only forwards menu changes | nothing | nothing in koe |

The recognition types stop at the actor. `Command` travels down into `koe-transcribe` and `Event` travels back up, and neither reaches the shell. The desktop layer restates what it needs as `engine::EngineEvent`. The dictation path does hand one recognition type to the shell, as plain text: `LiveText` becomes the `String` the HUD reads, so no `Event` value is stored in the shell.

### Channels

| Channel | Kind | Sender | Receiver |
| --- | --- | --- | --- |
| take events | unbounded `mpsc` | recorder and capture threads | `engine::Session.events` |
| model ready, one per source | unbounded `mpsc` | `koe-transcript-model` | that source's capture thread |
| dictation report | unbounded `mpsc`, one message | `koe-dictation` | `dictation_worker::Session.events` |
| dictation model ready | unbounded `mpsc`, one message | `koe-dictation-model` | the `koe-dictation` thread |
| recognition commands | `sync_channel(64)` | `LiveSession.commands` | the actor |
| recognition events | unbounded `mpsc` | the actor | `LiveSession.events` |
| recognition reply | `sync_channel(1)` | the actor | `LiveSession::finish` |
| dictation transcript | none, `Arc<Mutex<LiveText>>` plus a `Wake` | `koe-dictation` | `Shell::hud_state` |
| tray actions | `Arc<Mutex<VecDeque>>` | the library's menu handler | `Tray::poll` |
| hotkey presses | process-wide `OnceLock<Arc<Mutex<VecDeque>>>` | the library's event handler | `Hotkeys::presses` |

The recognition command queue is the only bounded data channel a producer can overflow. When it is full, `LiveSession::feed` drops the chunk and counts the frames in `pending` and `total`. The actor then feeds silence for those frames so engine timestamps keep matching the recording, and the desktop reports the total in its own `Warning`, separate from the one an `Incomplete` transcript produces.

## 4. State machines

### The take: `Phase`

`Phase` owns one take. `Phase::reduce` is one exhaustive match over `(phase, event)` and returns the work the shell must run. The type is pure, so every transition is unit-tested.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Arming: Start
    Done --> Arming: Start
    Arming --> Arming: source pending
    Arming --> Recording: one live
    Arming --> Stopping: none live
    Recording --> Recording: Lost
    Paused --> Paused: Lost
    Recording --> Stopping: last Lost
    Paused --> Stopping: last Lost
    Recording --> Paused: Pause
    Paused --> Recording: Resume
    Arming --> Stopping: Stop
    Recording --> Stopping: Stop
    Paused --> Stopping: Stop
    Stopping --> Stopping: Stop, ignored
    Arming --> Done: Finished
    Recording --> Done: Finished
    Paused --> Done: Finished
    Stopping --> Done: Finished
    Done --> Idle: Dismiss
```

The variants carry payloads. `Arming` holds `live` and the `pending` sources. `Recording` and `Paused` hold `live`. `Stopping` holds `live` and a `StopCause`. `Done` holds a boxed `Done` record with the output path, the summary, the failure, the duration, the warning, and whether the empty take's session was removed.

Rows that a linear `Idle` to `Done` story gets wrong.

- `Done` is a start state. `Done` plus `Start` arms a new take, and a refused start puts the same `Done` back. `Idle` and `Done` both refuse a `Start` whose source set is empty, and that arm leaves the phase as it was, so the figure draws it only once.
- `Finished` reaches `Done` from four phases, not one. The usual path is `Stopping`, but `Arming`, `Recording`, and `Paused` each take it directly. A start that cannot spawn a thread finishes out of `Arming` on the spot, because `Shell::run` reduces `Event::Finished` after `engine::Session::start` fails.
- `Stopping` has three causes. `Stop` gives `User`. The last `Lost` gives `AllSourcesLost` from either `Recording` or `Paused`. The last arming answer with nothing live gives `StartFailed`. `Stop` in `Stopping` is an explicit no-op, so the engine gets exactly one `Stop` per take.
- Pause survives losing a source. `Paused` plus `Lost` stays paused until every source is gone.
- A take stopped while paused keeps its frozen clock through `Stopping`, because `Live::elapsed` subtracts the open pause interval.
- `Opened` adds a source even if it was not in `pending`, so this arm is not the mirror of `Lost`.
- `Finished` from `Idle` is ignored. A completion that arrives after a `Dismiss` is dropped.
- `Action::Delete` is decided by `summary.frames == 0` alone. The store's answer comes back later through `Phase::set_session_removed`, so the `Done` record can disagree with what the store did.

### The dictation: `Dictation`

`Dictation` owns one dictation. A hotkey press goes through `Dictation::toggle`, the worker's report through `Dictation::reduce`, and the menu's cancel through `Dictation::cancel`.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Listening: press, plan ready
    Done --> Listening: press, plan ready
    Idle --> Idle: press refused
    Done --> Done: press refused
    Listening --> Stopping: press, Stop
    Stopping --> Stopping: press ignored
    Listening --> Done: Finished
    Stopping --> Done: Finished
    Listening --> Idle: Cancel
    Stopping --> Idle: Cancel
    Done --> Idle: Dismiss
```

A refusal keeps the phase and returns `DictationAction::Refuse` with the sentence to show. `start` checks the meeting take first, then whether a model is configured.

### Mutual exclusion

One microphone, two owners. Two functions enforce it.

| Rule | Function | Message |
| --- | --- | --- |
| a press is refused while a take is active | `dictation::start` reads `DictationContext::meeting_active`, which `Shell::tick` fills from `Phase::is_active` | `MEETING_ACTIVE` |
| a press is refused while no model is set | `dictation::start` | `MODEL_MISSING` |
| a take is refused while a dictation is active | `dictation::meeting_start_allowed`, called from `Shell::start_recording` | `MEETING_BLOCKED` |

Both predicates count the closing state as active. `Phase::is_active` includes `Stopping`, and `Dictation::is_active` includes `Stopping`. A dictation is therefore refused while a take is still saving, and a take is refused while a dictation is still transcribing.

`Dictation::Stopping` counts as active and a `Finished` report is still in flight, yet `cancel` moves it straight to `Idle`. The late `Finished` is dropped. A cancel discards the take, so dropping it is the intent.

## 5. Polling and wake

The frame loop runs `Shell::tick`, then sleeps. `Shell::sleep` picks the delay and, for one branch, a `Wake` that can end the sleep early.

```mermaid
flowchart TD
    S["Shell::sleep"] --> Q{"quitting or phase active?"}
    Q -->|yes| A["100 ms, no wake"]
    Q -->|no| D{"dictation active?"}
    D -->|yes| H{"hud enabled?"}
    H -->|no| A
    H -->|yes| W["20 ms, wake from the dictation session"]
    D -->|no| K{"hotkey registered?"}
    K -->|yes| F["50 ms, no wake"]
    K -->|no| L["250 ms, no wake"]
```

| State | Tick | Wake | What the tick draws |
| --- | --- | --- | --- |
| quitting | 100 ms | none | nothing new, the quit check runs |
| a take in `Arming`, `Recording`, `Paused`, or `Stopping` | 100 ms | none | the take card, badge, elapsed seconds, tray status |
| a dictation `Listening` or `Stopping`, HUD on | 20 ms | the dictation session's | the transcript card, badge, elapsed seconds |
| a dictation `Listening` or `Stopping`, `KOE_HUD` off | 100 ms | none | the tray status only |
| idle, hotkey registered | 50 ms | none | a press is picked up within 50 ms |
| idle, no hotkey | 250 ms | none | the tray only |

`Wake` is one pending flag and one waker slot, with no queue. `LiveTranscript::apply` marks it after every folded recognition event, and `LiveTranscript::commit` marks it after the final inference. Both run on `koe-dictation`, so the dictation transcript is the only thing that shortens a sleep.

A take has no wake at all. Its progress and transcript are sampled at the 100 ms tick, and `Shell::tick` repaints on every tick while the phase is active, because a silent take sends no event and the timer still moves. So the meeting UI lags a commit by up to 100 ms, and `EngineEvent::Transcript` reaches the window on the same sample.

## 6. Keeping this file true

Change this file when you change any of these:

- **Add or remove a thread.** Update the table and the flowchart in section 1, and the waits list under it. A thread name is the string passed to `thread::Builder::name`, so grep that name.
- **Add or remove a variant** of `EngineEvent`, `Event`, `Command`, `state::Event`, `state::Action`, `DictationEvent`, `DictationAction`, or `Report`. Update the layer table and the flowchart in section 3. A wildcard arm in `actor::Task::drain` or `engine::drain` drops a new variant silently, so the doc is the only place that notices.
- **Change a conversion** between any two of those types. Update the conversion table.
- **Add a variant to `Phase` or `Dictation`.** Update the diagram and the transition notes in section 4.
- **Change a branch in `Shell::sleep`, or add a wake.** Update section 5.
- **Change who joins or blocks on whom.** Update the waits list in section 1 and the shutdown order in section 2.

The ground truth is four greps. Run them and compare the output against sections 1, 3, and 5.

```console
grep -rn 'thread::Builder::new()\|scope.spawn\|thread::spawn\|\.name(' apps/koe-desktop/src crates/koe-transcribe/src
grep -n 'pub enum' apps/koe-desktop/src/engine.rs apps/koe-desktop/src/state.rs apps/koe-desktop/src/dictation.rs apps/koe-desktop/src/dictation_worker.rs crates/koe-transcribe-core/src/engine.rs crates/koe-transcribe-core/src/event.rs crates/koe-transcribe/src/actor.rs
grep -n 'fn sleep\|TICK\|Duration::from_millis' apps/koe-desktop/src/app.rs
grep -n 'fn reduce\|fn toggle\|fn cancel' apps/koe-desktop/src/state.rs apps/koe-desktop/src/dictation.rs
```

The first match in the first grep is `thread::spawn` inside a `wake.rs` test, so read the output and skip it. Every other match is a thread in section 1, and the last is `koe-transcribe` in `crates/koe-transcribe/src/actor.rs`.

Measure a rewritten diagram before you commit it, then confirm it on the rendered page. Aim for a local measurement of 700 or less.

```console
cd "$(git rev-parse --show-toplevel)"
# extract one fenced block, then read the size it renders at
nix shell nixpkgs#mermaid-cli --command mmdc -i /tmp/diagram.mmd -o /tmp/diagram.svg
grep -o 'viewBox="[^"]*"' /tmp/diagram.svg | head -1
```

That local number is a rough lower bound, measured with the right layout: the packaged `mermaid-cli` is 12.0.0 and its default is `elk`, the same layout GitHub runs on 12.2. It is still not the same run. A Phase diagram that this command measured at 930 was drawn at 1010 on GitHub, past the frame, and lost its bottom. The local number catches a figure that is clearly too wide. The live page is the check that decides.

A sequence diagram gets wider with each `participant`, and no message shortening brings five of them under the frame width, so keep a sequence diagram to four or fewer columns.

`cargo test -p koe-desktop --features linux` covers the state machines and the sleep branches, so a transition or tick change that this file has not caught will usually fail there first.

Two changes would stale this file. Moving a take onto a wake would add a row to section 5 and a sender to section 1. Adding a variant to `EngineEvent` touches the layer table, the diagram in section 3, and the thread matrix.
