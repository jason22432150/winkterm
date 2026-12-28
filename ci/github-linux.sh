#!/usr/bin/env bash
# Use the same immutable environments as the original five Linux gates.
# No GITHUB_TOKEN, SSH agent, host HOME or Docker socket reaches test code.
set -euo pipefail
test "${GITHUB_ACTIONS:-}" = true
test "$(uname -m)" = x86_64
test "$(git rev-parse HEAD)" = "${GITHUB_SHA:?}"
py=python@sha256:1881c05f01b230414fa4b1fc23f0ac4890a34d1ebdfddbf8e06324dc0bf02ff3
case "${1:-}" in
  rust-core) image=rust@sha256:6ae102bdbf528294bc79ad6e1fae682f6f7c2a6e6621506ba959f9685b308a55; hosts='index.crates.io static.crates.io crates.io'; outputs=rust ;;
  web-ui) image=node@sha256:94e2ee3f505eff24c7ce2b866a6df9285f9652c42c9beefd1070ec3effc13e1f; hosts=registry.npmjs.org; outputs=web ;;
  browser-e2e) image=mcr.microsoft.com/playwright@sha256:34fd38488e4367bb217f88795119f8f07eb2822ee8684d7f24d3430945319bbe; hosts='registry.npmjs.org snapshot.ubuntu.com'; outputs='' ;;
  linux-runtime) image="$py"; hosts=''; outputs='' ;;
  linux-native) image=rust@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f; hosts='snapshot.debian.org index.crates.io static.crates.io crates.io'; outputs='' ;;
  *) exit 2 ;;
esac
base="${RUNNER_TEMP:?}/winkterm-${GITHUB_SHA}"
mkdir -p "$base"
docker pull "$image" >/dev/null
net="wink-ci-${GITHUB_RUN_ID}-${GITHUB_RUN_ATTEMPT}-$1"
proxy="$net-proxy"
cleanup(){ docker rm -f "$proxy" >/dev/null 2>&1 || :; docker network rm "$net" >/dev/null 2>&1 || :; }
trap cleanup EXIT
args=(--network none)
if [[ -n "$hosts" ]]; then
  docker pull "$py" >/dev/null
  docker network create --internal "$net" >/dev/null
  # A single-purpose HTTPS CONNECT proxy is the only network peer.
  # Do not expose a port on the host. No fallback to unrestricted egress.
  docker run --detach --name "$proxy" --read-only --cap-drop ALL \
    --security-opt no-new-privileges --user 65534:65534 \
    --mount "type=bind,src=$PWD/ci/registry-connect.py,dst=/proxy.py,readonly" \
    "$py" python3 -IB /proxy.py $hosts >/dev/null
  docker network connect --alias packages "$net" "$proxy"
  ready=false
  for _ in 1 2 3 4 5; do
    if docker exec "$proxy" python3 -IB -c 'import socket; socket.create_connection(("127.0.0.1",3128),1).close()' 2>/dev/null; then ready=true; break; fi
    sleep 1
  done
  test "$ready" = true
  args=(--network "$net")
  for v in HTTP_PROXY HTTPS_PROXY http_proxy https_proxy; do args+=(-e "$v=http://packages:3128"); done
  for v in NO_PROXY no_proxy; do args+=(-e "$v=localhost,127.0.0.1,::1"); done
fi
args+=(--mount "type=bind,src=$PWD,dst=/source,readonly")
if [[ -n "$outputs" ]]; then
  mkdir -p "$base/$outputs"
  args+=(--mount "type=bind,src=$base/$outputs,dst=/output")
else
  # Only consume the exact two producer outputs made on this runner.
  args+=(--mount "type=bind,src=$base/rust,dst=/inputs/rust,readonly"
         --mount "type=bind,src=$base/web,dst=/inputs/web,readonly")
fi
docker run --rm "${args[@]}" "$image" bash -ec '
  mkdir -p /build; cd /build; cp -a /source/. .
  if command -v git >/dev/null; then git config --global --add safe.directory /build; fi
  if test -d /inputs; then mkdir -p ci-out; cp -a /inputs/. ci-out/; fi
  case "$1" in
    rust-core) bash ci/rust-core.sh; cp ci-out/rust/winkterm-rust{,-cli} /output/
      rustc --edition=2021 backend-rust/tests/fixtures/codex_account_fixture.rs -o /output/codex-account-fixture ;;
    web-ui) bash ci/web-ui.sh; cp ci-out/web/winkterm-web.tar.gz /output/ ;;
    browser-e2e) bash ci/browser-python.sh; bash ci/browser.sh ;;
    linux-runtime) bash ci/linux-runtime.sh
      python3 backend-rust/tests/desktop_account_route_live.py ci-out/rust/winkterm-rust ci-out/rust/codex-account-fixture ci-out/package/winkterm-linux/web
      cd ci-out/package; sha256sum -c winkterm-rust-linux-x86_64-test.tar.gz.sha256 ;;
    linux-native) bash ci/native-linux.sh --origin; cd ci-out/native; sha256sum -c winkterm-native-linux-x86_64-test.tar.gz.sha256 ;;
    *) exit 2 ;;
  esac
' -- "$1"
