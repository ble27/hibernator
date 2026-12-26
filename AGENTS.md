# Agent guide

`hibernator` is a small background program for macOS, controlled from the terminal. It watches the apps you list and the memory they compete for.

**The MVP only watches.** It decides when it *would* act, explains why, and changes no other app.

## Crate layout

| Crate | Contents | Unsafe code |
|---|---|---|
| `hib-core` | Settings, memory levels, state machine, rule results, choice of app, wording. No macOS calls; time and readings are inputs | Forbidden |
| `hib-macos` | All macOS access. MVP: read-only, for processes, memory, windows, audio, camera, power and activation | Only here |
| `hibernator` | The program: commands, threads, scheduling, socket, log and install | Forbidden |

All crates must build on Linux too, with `hib-macos` empty there, so the logic can be tested without a Mac.

`hibernator` is the only program in the MVP. `hibernator daemon` runs the background program.

## Rules for every slice

**Common check.** Run from the repository root. All of it must pass before each commit:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --locked --target aarch64-apple-darwin -- -D warnings
cargo test --workspace --locked
sh scripts/check-no-actions.sh
```

The third command checks the macOS code from Linux. It can't run it, so a slice that touches macOS also has a **Mac check**.

- **One slice, one commit**, with the message given. Split only if a part is useful and passes the common check by itself.
- **If a Mac check hasn't run yet**, say so in your report. Never report it as passed.
- **Change no other app.** No signals to processes the program didn't start, no priority changes, no quitting.
- **No private macOS functions, no network, no administrator rights.**
- **Tests must not kill helper processes.** Make helpers exit when their input closes. Otherwise `check-no-actions.sh` fails, as intended.
- `unsafe` only in `hib-macos`, each use with a `SAFETY:` comment.
- A reading that fails is `Unknown`, never `Clear`.
- Never log or print window titles, file names, web addresses or clipboard contents.
- Numbers marked (P) in the spec become named constants in one place: `hib-core/src/limits.rs`.
- Add only the libraries a slice uses. Update `Cargo.lock` in the same commit.
- Don't build anything marked **Later** in the spec.
- Don't copy code from AppWrangler or Nappy. Their GPL licence would bind this project.

**Shared names.** Use these, so that slices fit together:

| Name | Meaning |
|---|---|
| `Config`, `AppConfig` | Settings, slice 2 |
| `MemoryReading`, `Level` | Raw memory numbers; `Calm`, `Tight`, `High`, `Critical`, slice 3 |
| `RuleId`, `RuleResult` | `K1` to `K11`; `Clear`, `Active(reason)`, `Unknown(reason)`, slice 4 |
| `AppReading` | One app's processes, RAM and rule results at one moment, slice 4 |
| `Engine` | Takes readings and a time, returns events and a `Snapshot`, slice 4 |
| `Snapshot` | Everything `status` and `why` show, slice 4 |

Time in `hib-core` is always passed in as a `Duration` since the program started. The core never reads a clock.
