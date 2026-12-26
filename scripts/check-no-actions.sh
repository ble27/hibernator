#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
pattern='setpriority|SIGSTOP|SIGCONT|SIGKILL|SIGTERM|[^a-z_]kill\(|killpg|terminate\(|forceTerminate|task_suspend|task_policy_set|dlsym|TcpStream|UdpSocket'
if grep -rnE "$pattern" crates --include='*.rs'; then
  echo 'error: this version must not change other apps, use private functions or open network connections' >&2
  exit 1
fi
