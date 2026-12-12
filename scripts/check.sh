#!/usr/bin/env bash
# Runs the checks of the Linux CI job: format, clippy, tests and the system web view tests.
# Every step runs, and the exit code is the one of the first step that failed.
# With the argument "webview" it runs only the web view tests.
# Needs the native libraries of .github/actions/native in target/.
set -uo pipefail
cd "$(dirname "$0")/.."

code=0
if [[ ${1-} != webview ]]; then
  cargo fmt --all --check || code=$((code ? code : $?))
  cargo clippy --workspace --all-targets --locked -- -D warnings || code=$((code ? code : $?))
  cargo test --workspace --locked --no-fail-fast || code=$((code ? code : $?))
fi

# The web view tests need an X11 display: Xvfb where it is installed, else the current one.
xvfb=()
if command -v xvfb-run >/dev/null; then
  xvfb=(xvfb-run -a)
elif [[ -z ${DISPLAY-} ]]; then
  echo 'Skip the web view tests: no xvfb-run and no DISPLAY' >&2
  exit $code
fi
GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- "${xvfb[@]}" \
  cargo test -p omapp-webview --lib wry::tests::system_webview --locked -- --ignored --test-threads=1 || code=$((code ? code : $?))
exit $code
