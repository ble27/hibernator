# hibernator

`hibernator` watches the Mac apps you list and the memory they compete for. It explains which app it **would** choose under pressure. This version never suspends, quits or changes a watched app. It saves no memory.

## First run

Use a logged-in macOS desktop session with Xcode Command Line Tools and Rust via rustup. The repository pins the toolchain. From the checkout, build and put the binary in a stable location.

```sh
cargo install --locked --path crates/hibernator
hibernator install
hibernator status
```

Cargo normally puts the executable in `~/.cargo/bin`. The second command registers that executable with launchd, starts it immediately and creates [example settings](crates/hib-core/assets/default-config.toml) only if missing. The first status may take a few seconds. Expect `No apps listed.` on a clean install.

Open Calculator. Add this block to the end of `~/.config/hibernator/config.toml` and save.

```toml
[[app]]
id = "com.apple.calculator"
name = "calc"
```

Use a unique bundle ID and a unique short name for each app. `hibernator probe apps` shows IDs of running apps. Some apps, including Finder, Dock and Terminal, are excluded. The only supported mode is `dry-run`.

```sh
hibernator check-config ~/.config/hibernator/config.toml
hibernator observe
hibernator status --json
hibernator why calc
```

`check-config` is silent on success. `observe` reads the file and takes one independent sample, even without a daemon. It has no idle or upload history. The daemon checks settings on each sample, normally every five seconds when calm and two seconds under pressure. Allow a sample before querying the updated list. `why` takes the exact configured name.

## Reading and controlling the monitor

- `status` shows pressure, swap usage, app states and RAM estimates. `status --json` returns a versioned snapshot. A `would act` mark is a simulation. Default idle thresholds are 10 minutes at Tight, 5 at High and 2 at Critical. Change these in `[idle_minutes]`.
- `why calc` explains activity such as visible windows or audio. An unknown rule can block a mark. Protected processes, unavailable devices and missing permissions can limit readings. Partial RAM totals can omit helpers, especially for Safari.
- `pause 15` pauses decisions for 15 minutes. Use a positive whole number or omit it to pause until `resume`. Pausing clears marks. Sampling, app-switch tracking and settings checks continue. App details can be stale while paused.
- `logs` shows recent pressure changes, blocks, marks and clears with Unix timestamps, even offline. A quiet system can have no entries.
- `stop` clears marks and exits. The login registration stays in place. Run `install` to start again now or wait until next login. For foreground use, run `hibernator daemon` with valid settings and no other instance running.
- `uninstall` unloads and removes `~/Library/LaunchAgents/local.hibernator.daemon.plist`. Settings, local history and the executable remain. To remove the Cargo-installed binary too, run `cargo uninstall hibernator` afterward.

## Privacy and troubleshooting

Readings stay local. Diagnostic commands such as `hibernator probe memory`, `probe apps`, `probe windows`, `probe audio`, `probe camera`, `probe power` and `probe rules calc` print JSON. `probe front` streams app switches until interrupted. Review output before sharing it, since it can include app names, bundle IDs and process IDs.

- **Invalid edit** — The running daemon keeps its last valid settings and shows a warning in status. Run `check-config` on the file, fix the indicated lines and save again. A changed valid configuration resets decision history in memory, including idle timers, and preserves pause. Starting a new daemon requires valid settings.
- **Offline or already running** — Check the GUI session and run `launchctl print "gui/$(id -u)/local.hibernator.daemon"` to inspect the service. Only one instance can run. If you moved or replaced the binary, run `stop` if online, then `install` from its new location. There is no automatic restart after an exit.
- **Socket error** — The user-owned directory `~/.hibernator` must have mode 0700. Long home paths use `/tmp/hibernator-<uid>` for IPC. The lock file persists between runs. An interrupted exit can leave a stale socket, which the next start checks and reclaims. Avoid deleting live sockets or lock files.
- **Unreadable logs** — `~/.hibernator/history.json` stores up to 256 decisions (128 KiB maximum, mode 0600), including sanitized app labels and rule outcomes. Raw reasons, window titles, paths, URLs and clipboard contents are excluded. Corrupt or unsafe history prevents reading and appending, while monitoring continues. Stop the monitor, verify ownership and permissions and move a corrupt regular history file aside. Restart to begin fresh history on the next event.

## Verification

Linux supports building, testing core logic and validating settings. Live monitoring and probes require macOS. See [AGENTS.md](AGENTS.md) for the common checks. Native CI also exercises the probes and runs [the first-run smoke test](scripts/check-first-run.py) on a disposable macOS GUI runner. It opens Calculator and uses a temporary home for hibernator. The launchd label is shared across the GUI session.

Before release, record the tested revision and CI result in [handoff.md](handoff.md). Check sleep and wake, real camera and microphone use, audio playback and sustained memory pressure on hardware. A passing hosted run alone does not verify these conditions.
