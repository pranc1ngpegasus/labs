# labs

A collection of personal open-source projects and experiments. It is a
Rust workspace + Nix flake monorepo that currently houses four projects:
**`koe`**, **`ren`**, **`sui`**, and **`oto`**.

## Projects

### [koe](./koe) — 声 (voice)

An **offline dictation and meeting recorder** for the desktop. A menu bar app
records the microphone and the system audio, transcribes on-device, and types a
dictation into whichever app has focus.

- Capture via Core Audio, PulseAudio, and WASAPI, behind one `cfg(target_os)` facade
- Speech recognition runs on-device: Apple's SpeechAnalyzer on macOS, a GGUF model everywhere else
- A meeting take and a dictation share one microphone and exclude each other, which is a tested invariant
- The desktop app is GPUI, with a `tray-icon` status item and an overlay HUD

```console
cd koe
nix develop
cargo run -p koe-desktop
```

`koe` is its own workspace with its own `Cargo.lock`, `flake.nix`, and checks,
because its toolchain (cmake, libopus, transcribe.cpp, GPUI, X11) shares nothing
with the other products. Build and gate it with `nix flake check ./koe`.

**Crate layout:** `koe-capture*` (one facade plus a backend per OS) → `koe-record*`
(mixing, Ogg Opus, WAV) → `koe-session*` (the take and dictation state machines,
and the on-disk store) → `koe-transcribe*` (SpeechAnalyzer and GGUF backends) →
`apps/koe-desktop` (the binary)

### [oto](./oto) — 音 (sound)

A cross-platform **offline microphone recorder**. Captures the default (or a
selected) input device and writes **WAV** (lossless, source-preserving) or
**Ogg/Opus** (compressed, RFC 7845) to a local file.

- Capture and device enumeration via shiguredo/audio-device-rs (CoreAudio / PulseAudio / WASAPI)
- Opus encoding via shiguredo/opus-rs, with the Ogg container assembled in pure Rust
- Offline-first: recording never touches the network

```console
oto list                       # enumerate input devices
oto record memo.ogg            # Ogg/Opus (the default), Ctrl-C or --duration to stop
oto record backup.wav          # WAV, source format preserved
```

The design spec (`docs/spec/`, Japanese) lives in [oto/docs](./oto/docs).

**Crate layout:** `oto-capture` (device + capture) / `oto-encode` (conversion + WAV / Ogg+Opus encoders) / `oto-core` (recording pipeline) / `oto-cli` (binary)

### [ren](./ren) — 蓮・連・錬 (lotus · connection · refinement)

A foundation for continuous development with coding agents. Provides
**deterministic Rhai workflows** (ren-workflow) and **durable local memory**
(ren-memory).

- Built around a 5-petal development process: make requirements less dumb → delete → simplify → accelerate cycle times → automate
- Workflows are Rhai scripts with declarative schemas. The echo run verifies the execution plan before you carry it out with real agents
- Memory accumulates knowledge in a local SQLite vault, fed back into later sessions via a Codex hook

```console
ren workflow list
ren workflow show <name>
ren workflow run <name-or-path> --args '<json>'
ren memory search <query>
ren init        # installs skills into supported agents
```

See [ren/README.md](./ren/README.md) for details.

### [sui](./sui) — 粋・推・遂 (essence · infer · accomplish)

A lightweight, robust **coding-agent TUI**.

- Closes the loop with OpenAI-compatible function calling (`tools` / `tool_calls`) instead of custom protocols or heavy wrappers
- Indexes the workspace with BM25 and helps with code work via a minimal toolset: `code_search` / `edit` / `bash`
- Includes a workflow engine (content-hash journal replay) plus research and design for session-spanning memory

```console
sui
```

Starting it opens a TUI over the indexed current directory. Research notes on
tool calling and the memory engine live in [docs/research/](./sui/docs/research).

**Crate layout:** `sui` (binary) / `sui-app` (TUI) / `sui-agent` (turn loop) / `sui-llm` (wire format) / `sui-tools` (tool execution & search) / `sui-theme` / `sui-widget` / `sui-workflow` (workflow engine)

## Repository Layout

| Path | Contents |
| --- | --- |
| `koe/` | Koe (声) — desktop dictation and meeting recorder (own workspace, lock, and flake) |
| `oto/` | Oto (音) — cross-platform offline microphone recorder (WAV / Ogg+Opus) |
| `ren/` | Ren (蓮・連・錬) — workflow + memory foundation |
| `sui/` | Sui (粋・推・遂) — coding-agent TUI |
| `Cargo.toml` | Cargo workspace definition and shared dependencies |
| `flake.nix` | Nix build definition (devShell, packages, pre-commit, treefmt) |
| `.github/workflows/` | CI — runs `nix flake check` on PRs and pushes to `main` |

## Development

### Prerequisites

- [Nix](https://nixos.org/) (with flakes)
- [direnv](https://direnv.net/) (optional)

### Setup

```console
nix develop     # or: direnv allow
```

The Rust toolchain (latest stable via `rust-overlay`) is provided by the flake.
`Cargo.lock` is committed.

### Common Commands

| Purpose | Command |
| --- | --- |
| Build | `cargo build --workspace` |
| Test | `cargo test --workspace` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Format | `cargo fmt --all` |
| Full Nix check (same as CI) | `nix flake check` |
| Build a package | `nix build .#oto` / `.#ren` / `.#sui` |
| Check koe (own workspace) | `nix flake check ./koe` |

## Design Principles

- **First-principles thinking + a 5-step design process** (question the requirements → delete → simplify → accelerate cycle time → automate), codified as implementation discipline in each subproject's `AGENTS.md`
- **No "just in case"** — anything that can be added back later is not built up front
- **Strict workspace lints** (Rust 2024 edition; `unsafe_code`, `unwrap_used`, and `panic` denied; clippy `pedantic` + `nursery` denied)
- Each binary (`ren` / `sui` / `oto`) is packaged for Mac/Linux via Nix (crane) and exposed as `packages.<system>.*`; `koe` builds from its own nested flake