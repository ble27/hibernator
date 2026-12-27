# MVP handoff

Started 2026-12-27 17:36 UTC on mvp from 7545589. Conservative session cutoff 22:24 UTC based on earlier repository setup. Stop implementation early enough for a clean checkpoint. No changes to main until verified.

Read TASKS.md for dependencies and acceptance. Each task gets a fresh agent and isolated worktree. Start with 11 and 15. Coordinator owns integration, CI and these two documents. Use source ~/.cargo/env in the cloud shell. The previous baseline passed Linux and native macOS checks. No separate spec is present.

## Checkpoint 580e520
- Tasks 11 and 15 implemented by separate fresh agents. Local common checks passed (125 tests). Native tests and probe smoke checks passed in https://github.com/ble27/hibernator/actions/runs/52146676120. Full install, observe and uninstall CLI checks still belong to 16.
- Finder is prohibited in user settings. Test it only via the synthetic native fixture. Open Calculator (com.apple.calculator) on the isolated macOS runner for live CLI verification.
- Task 12 underway in /workspace/slice12. LaunchAgent local.hibernator.daemon runs at login, no KeepAlive. Reinstall restarts after stop. After 12 dispatch separate fresh agents for 13 and 14.

## Checkpoint 6a0bc6e
- Task 12 integrated. Common checks passed (133 Linux tests including socket tests with sandbox escalation). Native tests and probes passed in https://github.com/ble27/hibernator/actions/runs/52147393063. End-to-end coverage pending 16.
- Daemon uses ~/.hibernator/daemon.sock or /tmp/hibernator-<uid>/daemon.sock for long HOME, with a persistent lock file. LaunchAgent is per GUI user. Tests must isolate HOME. A fresh task agent each for 13 and 14 started from 6a0bc6e.
