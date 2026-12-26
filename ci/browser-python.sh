#!/usr/bin/env bash
# The digest-pinned Playwright image omits Python, which the actual shell
# pairing helper and live fixture tests require. Install only inside CI.
set -euo pipefail
test "$(id -u)" = 0
. /etc/os-release
test "$ID" = ubuntu
case "$VERSION_CODENAME" in noble|jammy) ;; *) echo 'Unsupported Playwright image'; exit 2 ;; esac
test -s /usr/share/keyrings/ubuntu-archive-keyring.gpg
dir="$PWD/ci-out/browser-apt"
mkdir -p "$dir/empty-sources" "$dir/lists/partial"
for suite in "$VERSION_CODENAME" "$VERSION_CODENAME-updates" "$VERSION_CODENAME-security"; do
  printf 'deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg check-valid-until=no] https://snapshot.ubuntu.com/ubuntu/20261221T000000Z/ %s main\n' "$suite"
done > "$dir/snapshot.list"
apt_opts=(-o "Dir::Etc::sourcelist=$dir/snapshot.list" -o "Dir::Etc::sourceparts=$dir/empty-sources" -o "Dir::State::lists=$dir/lists")
apt-get "${apt_opts[@]}" update
DEBIAN_FRONTEND=noninteractive apt-get "${apt_opts[@]}" install -y --no-install-recommends python3
python3 -I -S -B -c 'import base64, sys, urllib.request; print("Browser fixture Python:", sys.version.split()[0])'
