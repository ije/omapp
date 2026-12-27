#!/usr/bin/env bash
# Runs format, Clippy and the tests for the host platform.
# Every step runs, and the exit code is the one of the first step that failed.
# With the argument "webview" or "window" it runs only the web view tests or only the window tests.
# Use --interactive to include tests that need the current desktop.
# Needs FFmpeg and libghostty-vt in target/, see .github/actions/native. Uses LightJS from OMAPP_LIGHTJS_DIR if it is set.
set -uo pipefail
cd "$(dirname "$0")/.."
[[ -n ${OMAPP_LIGHTJS_DIR-} ]] || bash scripts/fetch-lightjs.sh || exit

code=0
if [[ -z ${1-} || $1 == --interactive ]]; then
  cargo fmt --all --check || code=$((code ? code : $?))
  cargo clippy --workspace --all-targets --locked -- -D warnings || code=$((code ? code : $?))
  node scripts/test.mjs "$@" || code=$((code ? code : $?))
fi

# Windows needs no display server.
case "$(uname -s)" in
  Darwin) exit "$code" ;;
  MINGW* | MSYS*)
    [[ -n ${1-} ]] || exit "$code"
    cargo test -p omapp-webview --lib wry::tests::system_webview --locked -- --ignored --test-threads=1 || code=$((code ? code : $?))
    exit $code
    ;;
esac

# Use the current X11 display only for an explicit window test run.
xvfb=()
if command -v xvfb-run >/dev/null; then
  # Without -noreset the server starts again when its last client leaves, and the next app can fail to connect.
  xvfb=(xvfb-run -a -s '-screen 0 1280x1024x24 -noreset')
elif [[ -z ${DISPLAY-} || -z ${1-} ]]; then
  echo 'Skip X11 tests. Install xvfb-run or use --interactive with DISPLAY set.' >&2
  exit $code
fi
if [[ ${1-} != window ]]; then
  GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- "${xvfb[@]}" \
    cargo test -p omapp-webview --lib wry::tests::system_webview --locked -- --ignored --test-threads=1 || code=$((code ? code : $?))
fi
if [[ ${1-} != webview ]]; then
  # WAYLAND_DISPLAY is empty so that the windows open on the X11 display.
  WAYLAND_DISPLAY= LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- "${xvfb[@]}" \
    cargo test -p omapp-runtime --test desktop --locked -- --ignored --test-threads=1 || code=$((code ? code : $?))
  WAYLAND_DISPLAY= LIBGL_ALWAYS_SOFTWARE=1 "${xvfb[@]}" \
    cargo test -p omapp-runtime --test startup --locked -- --ignored a_busy_window || code=$((code ? code : $?))
  WAYLAND_DISPLAY= LIBGL_ALWAYS_SOFTWARE=1 "${xvfb[@]}" \
    cargo test -p omapp-renderer --features test-frames --test window_threads --locked -- --ignored || code=$((code ? code : $?))
fi
exit $code
