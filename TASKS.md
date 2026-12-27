# Hibernator watch-only MVP

Baseline 7545589 contains slices 1–10. Scope follows README.md, AGENTS.md and the existing core APIs. No separate product spec is checked in. Command and storage choices below are proposed defaults. Never suspend, quit or change monitored apps.

## Dispatch and completion

Start each numbered task with a new agent using fork_turns="none" and a clean worktree based on its completed dependencies. Give it only the repository path, task number, deadline and current integration contract. Read AGENTS.md, README.md, this file and handoff.md there. Never reuse a task agent for another task. Use one commit per slice after the five common checks in AGENTS.md. Report tests, limitations and exact commit to the coordinator. The coordinator integrates and records evidence here or in handoff.md. Native changes require macOS CI verification before merge to main.

## 11 · Observe listed apps once
- [ ] Implement a macOS sampler and expose `hibernator observe` using the existing config path and status formatter. No dependencies beyond baseline.
- Acceptance: a configured running app, missing app, front app and partial reading map to Engine inputs by bundle ID. Combine memory, window visibility (K3), media and work K1–K11. Reuse readers, track uploads across samples without sleeping inside a poll, keep failed inputs conservative and avoid sensitive output. Exercise mapping/failure with tests and run a native Finder fixture plus a Calculator CLI observation on macOS. Linux explains the OS requirement.
- Contract: crates/hibernator/src/sample.rs exports crate-visible Sampler::new() and read(&mut self, config: &hib_core::Config) -> Result<hib_core::SystemReading, String>. Use only a small dispatch addition to main.rs.

## 12 · Run and query the background monitor
- [ ] After 11, implement `daemon`, `status [--json]`, `why APP` and `stop`.
- Acceptance: load validated settings, continuously feed Engine using monotonic time, calm/active intervals, front changes and sleep/wake handling. A private per-user Unix socket serves bounded requests without stalling observation. Refuse duplicate instances, recover stale sockets safely. Use core reports including offline and unknown-app errors. Stop clears marks and cleans up. Exercise round trips, malformed clients, intervals and shutdown with tests and macOS CLI checks.

## 13 · Pause and safely edit settings
- [ ] After 12, implement `pause [MINUTES]`, `resume` and automatic config reload.
- Acceptance: timed and indefinite pause clear marks, resume and expiry restore observation, zero/invalid durations fail. Invalid edits preserve last good settings and show a safe warning. Correcting settings clears warning, updates listed apps and preserves pause. Unchanged settings do not reset idle timers. Test these transitions including failed reads.

## 14 · Inspect recent decisions
- [ ] After 12, record Engine events and expose `logs`.
- Acceptance: report marks, clears, blocks and pressure changes with time and configured app where applicable. Include control events that clear marks. Private bounded local storage, no raw reasons, titles, file paths, URLs or clipboard. Missing history is understandable and logging failure does not stop monitoring. Test rotation, privacy and command output.

## 15 · Start at login and remove cleanly
- [ ] Implement `install` and `uninstall` for a per-user macOS LaunchAgent. Can start from baseline, depends on 12 for live verification.
- Acceptance: use current executable with daemon argument, validate settings first, seed a safe example only if absent at ~/.config/hibernator/config.toml, preserve user changes and unrelated files. No sudo, shell interpolation or app termination. Idempotent install/removal, handle launchctl errors. Test paths with spaces/XML, repeated calls and Linux rejection. Verify lifecycle in isolated macOS CI.
- Contract: isolate in install.rs with small main.rs additions. Use launchctl gui domain and an owned label.

## 16 · Verify the first-run experience
- [ ] After 11–15, document build, sample config, commands, privacy, limitations and troubleshooting. Extend native CI.
- Acceptance: clean macOS runner installs, queries status text/JSON and why, exercises pause/resume, bad and corrected edits, logs, stop, restart and uninstall. Verify preservation of settings and cleanup. Keep existing probe coverage. Run all common checks and browser-driven CLI checks. Record exact tested revision and any hardware-only gaps before release.
