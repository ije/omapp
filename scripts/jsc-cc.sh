#!/usr/bin/env bash
# Keep runtime, GC, WTF and bmalloc at -O3. Use -Oz for compiler backends and Inspector, -Os elsewhere,
# including JIT operations. A first -O argument replaces -Oz, for compilers without -Oz.
size_flag=-Oz
speed_flag=-O3
if [[ $1 == -O* ]]; then
  size_flag=$1
  shift
fi
source=${!#}
args=("${@:1:$#-1}")
if [[ $1 == *clang-cl* ]]; then
  # Git Bash turns arguments like /Gy into paths.
  export MSYS2_ARG_CONV_EXCL='*'
  size_flag=/clang:$size_flag
  speed_flag=/clang:$speed_flag
  # The source follows "--", and an option after it is a file name.
  args=("${@:1:$#-2}")
  source=${source//\\//}
fi
case $source in
  */WTF/* | */bmalloc/* | */JavaScriptCore/runtime/* | */JavaScriptCore/heap/* | \
    */UnifiedSource-runtime-* | */UnifiedSource-heap-*)
    exec "${args[@]}" "$speed_flag" "${@:${#args[@]}+1}"
    ;;
  */JavaScriptCore/b3/* | */JavaScriptCore/dfg/* | */JavaScriptCore/ftl/* | */JavaScriptCore/wasm/* | \
    */JavaScriptCore/inspector/* | */UnifiedSource-b3-* | */UnifiedSource-dfg-* | \
    */UnifiedSource-ftl-* | */UnifiedSource-wasm-* | */UnifiedSource-inspector-*)
    [[ $source =~ (Operations|SlowPaths)\.cpp$ ]] || grep -qE '(Operations|SlowPaths)\.cpp"' "$source" ||
      exec "${args[@]}" "$size_flag" "${@:${#args[@]}+1}"
    ;;
esac
exec "$@"
