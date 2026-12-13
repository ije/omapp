#!/usr/bin/env bash
# Runs the checks of the Linux and Windows CI jobs: format, clippy, tests and the system web view tests.
# Every step runs, and the exit code is the one of the first step that failed.
# With the argument "webview" or "window" it runs only the web view tests or only the window tests.
# Needs the native libraries of .github/actions/native in target/.
set -uo pipefail
cd "$(dirname "$0")/.."

code=0
if [[ -z ${1-} ]]; then
  cargo fmt --all --check || code=$((code ? code : $?))
  cargo clippy --workspace --all-targets --locked -- -D warnings || code=$((code ? code : $?))
  cargo test --workspace --locked --no-fail-fast || code=$((code ? code : $?))
fi

# Windows needs no display server.
case "$(uname -s)" in
  MINGW* | MSYS*)
    cargo test -p omapp-webview --lib wry::tests::system_webview --locked -- --ignored --test-threads=1 || code=$((code ? code : $?))
    exit $code
    ;;
esac

# The web view and window tests need an X11 display: Xvfb where it is installed, else the current one.
xvfb=()
if command -v xvfb-run >/dev/null; then
  # Without -noreset the server starts again when its last client leaves, and the next app can fail to connect.
  xvfb=(xvfb-run -a -s '-screen 0 1280x1024x24 -noreset')
elif [[ -z ${DISPLAY-} ]]; then
  echo 'Skip the web view and window tests: no xvfb-run and no DISPLAY' >&2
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
