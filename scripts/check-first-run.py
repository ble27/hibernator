"""Run only on a clean, disposable macOS GUI runner. Leaves Calculator open."""

import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time


LABEL = "local.hibernator.daemon"
TARGET = f"gui/{os.getuid()}/{LABEL}"
CALC = '[[app]]\nid = "com.apple.calculator"\nname = "calc"\n'
MISSING = '[[app]]\nid = "org.example.missing"\nname = "absent"\n'


def loaded():
    code = subprocess.run(
        ["launchctl", "print", TARGET], capture_output=True
    ).returncode
    assert code in (0, 113), f"launchctl print failed ({code})"
    return code == 0


def wait_for(description, check):
    print(description, flush=True)
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.5)
    raise AssertionError(f"Timed out waiting for {description}")


def smoke(home):
    env = dict(os.environ, HOME=str(home))
    config = home / ".config/hibernator/config.toml"
    plist = home / f"Library/LaunchAgents/{LABEL}.plist"
    endpoint = home / ".hibernator/daemon.sock"

    def run(*args):
        return subprocess.run(
            ["target/debug/hibernator", *args], env=env, text=True, capture_output=True
        )

    def cli(*args, error=None):
        result = run(*args)
        if error is None:
            assert result.returncode == 0, (args, result.stderr)
        else:
            assert result.returncode > 0 and error in result.stderr, (args, result.stderr)
        return result.stdout

    def edit(text):
        temp = config.with_suffix(".tmp")
        temp.write_text(text)
        temp.replace(config)

    def status():
        report = json.loads(cli("status", "--json"))
        assert report["version"] == 1 and report["estimated_memory_saved"] == "none"
        return report

    def offline():
        cli("status", error="isn't running")

    offline()
    assert "No recorded decisions" in cli("logs")
    try:
        cli("install")
        wait_for("First launch", lambda: run("status").returncode == 0)
        assert loaded() and plist.is_file() and endpoint.is_socket()
        assert config.read_bytes() == Path("crates/hib-core/assets/default-config.toml").read_bytes()
        assert "No apps listed." in cli("status") and status()["apps"] == []
        cli("daemon", error="already running")

        subprocess.run(["open", "-b", "com.apple.calculator"], check=True)
        edit(CALC)
        cli("check-config", config)
        wait_for("Live Calculator observation", lambda: re.search(
            r"^calc\s+(active|idle|kept awake|would act)\b", cli("observe"), re.M
        ))
        wait_for("Calculator in daemon", lambda: any(
            app["id"] == "com.apple.calculator" and app["state"] != "not_running"
            for app in status()["apps"]
        ))
        assert "calc" in cli("status") and "window" in cli("why", "calc")
        cli("why", "absent", error="not listed")
        cli("pause", "0", error="invalid value")
        cli("pause", "2")
        timed = status()
        assert timed["paused"] and 0 < timed["pause_remaining_secs"] <= 120
        cli("resume")
        assert not status()["paused"]
        cli("pause")
        assert "Paused until resume." in cli("status")

        edit(CALC.replace("com.apple.calculator", "com.apple.finder"))
        cli("check-config", config, error="can't be listed")
        cli("install", error="invalid settings")
        wait_for("Rejected settings", lambda: status()["settings_warning"])
        assert "Using last good settings" in cli("status")
        assert status()["apps"][0]["id"] == "com.apple.calculator"

        edit(MISSING)
        wait_for("Corrected settings", lambda: status()["settings_warning"] is None)
        fixed = status()
        assert fixed["paused"] and fixed["pause_remaining_secs"] is None
        assert [app["name"] for app in fixed["apps"]] == ["absent"]
        cli("resume")
        assert "absent is not running." in cli("why", "absent")
        assert cli("logs").startswith(("No recorded decisions", "Time (Unix seconds)"))

        cli("stop")
        wait_for("Socket cleanup", lambda: not endpoint.exists())
        offline()
        assert loaded() and cli("logs")
        # A closed listener without unlinking simulates an interrupted daemon.
        with socket.socket(socket.AF_UNIX) as stale:
            stale.bind(str(endpoint))
        offline()
        cli("install")
        wait_for("Restart over stale socket", lambda: run("status").returncode == 0)
        cli("install")
        assert status()["apps"][0]["name"] == "absent"
        assert config.read_text() == MISSING
        cli("uninstall")
        wait_for("LaunchAgent bootout", lambda: not loaded())
        wait_for("Monitor offline", lambda: "isn't running" in run("status").stderr)
        assert not plist.exists()
        cli("uninstall")
        assert config.read_text() == MISSING
    finally:
        if plist.exists():
            cli("uninstall")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin" or os.getenv("GITHUB_ACTIONS") != "true":
        sys.exit("Requires a disposable macOS Actions runner with Python assertions enabled")
    # HOME isolates files, but launchd's service namespace is shared per user.
    assert not loaded(), "Refusing to touch an existing LaunchAgent"
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="hib-") as root:
        smoke(Path(root))
