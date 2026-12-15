#!/usr/bin/env bash
set -euo pipefail

revision=ba6029fd86c92b991d4c0ee8aa86ff1b2d167b7d
bun_revision=11f320e47c091841c4b66bcfd1aeee67cc03861c

aot=0
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
# CMake splits linker flags and launchers at spaces.
if [[ $root == *[[:space:]]* ]]; then
  printf '%s\n' 'The checkout path must not contain spaces' >&2
  exit 1
fi

jobs=${NUMBER_OF_PROCESSORS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || printf '1\n')}
if ((jobs > 8)); then
  jobs=8
fi

while (($#)); do
  case "$1" in
    --aot)
      aot=1
      shift
      ;;
    --jobs)
      if (($# < 2)); then
        printf '%s\n' '--jobs requires a positive integer' >&2
        exit 2
      fi
      jobs=$2
      shift 2
      ;;
    --jobs=*)
      jobs=${1#*=}
      shift
      ;;
    -h | --help)
      printf 'Usage: %s [--aot] [--jobs N] [-- CMake options...]\n' "${0##*/}"
      exit 0
      ;;
    --)
      shift
      break
      ;;
    *)
      printf 'Unknown argument: %s\n' "$1" >&2
      exit 2
      ;;
  esac
done

if [[ ! $jobs =~ ^[1-9][0-9]*$ ]]; then
  printf '%s\n' '--jobs requires a positive integer' >&2
  exit 2
fi

case "$(uname -s)" in
  Darwin)
    system=macos
    ;;
  Linux)
    system=linux
    # GCC does not build this WebKit. Use Clang when no compiler is given.
    if [[ " $* " != *' -DCMAKE_CXX_COMPILER='* ]] && command -v clang++ >/dev/null; then
      set -- "$@" -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++
    fi
    ;;
  MINGW* | MSYS* | CYGWIN*)
    system=windows
    ;;
  *)
    printf 'Unsupported operating system\n' >&2
    exit 1
    ;;
esac

# Git Bash runs emulated on Windows arm64: uname -m reports x86_64 there, and uname -s ends with -ARM64.
case "$(uname -s)-$(uname -m)" in
  *-arm64 | *-aarch64 | *-ARM64-*)
    arch=aarch64
    ;;
  *-x86_64 | *-amd64 | *-AMD64)
    arch=x86_64
    ;;
  *)
    printf 'Unsupported architecture\n' >&2
    exit 1
    ;;
esac

source_dir=$root/target/bun-jsc/source
output=$root/target/bun-jsc/$system-$arch
build=$output/build
# A build folder copied from another checkout, like a git-cow worktree, has a CMake cache with that source path.
for folder in "$output"/build*; do
  [[ -f $folder/CMakeCache.txt ]] &&
    ! grep -qxF "CMAKE_HOME_DIRECTORY:INTERNAL=$source_dir" "$folder/CMakeCache.txt" && rm -rf "$folder"
done

# A restored build cache can hold an older checkout. Fetch the pinned commit; its autobuild branch is not kept.
if [[ -d $source_dir ]] && [[ $(git -C "$source_dir" rev-parse HEAD 2>/dev/null || true) != "$revision" ]]; then
  rm -rf "$source_dir"
fi
sparse=(
  Source/JavaScriptCore Source/WTF Source/bmalloc Source/cmake
  Source/ThirdParty/gtest Source/ThirdParty/gmock Source/ThirdParty/unifdef
  Source/ThirdParty/capstone Source/WebGPU Tools/Scripts Tools/jsc
)
if [[ ! -d $source_dir ]]; then
  git init -q "$source_dir"
  git -C "$source_dir" remote add origin https://github.com/oven-sh/WebKit.git
  git -C "$source_dir" config core.autocrlf false
  git -C "$source_dir" sparse-checkout set --cone "${sparse[@]}"
  git -C "$source_dir" fetch --depth 1 --filter=blob:none origin "$revision"
  git -C "$source_dir" checkout --detach FETCH_HEAD
fi

git -C "$source_dir" sparse-checkout set "${sparse[@]}"

# Apply the series in jsc-patches to a separate index, and write only the files that differ from it. So a checkout
# with an older series gets the new one, and the other files keep their times for an incremental build.
patches=("$root"/scripts/jsc-patches/*.patch)
paths=$({
  git -C "$source_dir" diff --name-only
  git -C "$source_dir" apply --numstat "${patches[@]}" | cut -f3
} | LC_ALL=C sort -u)
# Relative to the checkout: Git for Windows does not read a POSIX path of Git Bash here.
expected=.git/omapp-patches.index
rm -f "$source_dir/$expected"
git -C "$source_dir" ls-tree HEAD -- $paths | GIT_INDEX_FILE=$expected git -C "$source_dir" update-index --index-info
GIT_INDEX_FILE=$expected git -C "$source_dir" apply --cached "${patches[@]}"
changed=$(GIT_INDEX_FILE=$expected git -C "$source_dir" diff --name-only -- $paths)
[[ -z $changed ]] || GIT_INDEX_FILE=$expected git -C "$source_dir" checkout-index -f -- $changed
rm -f "$source_dir/$expected"

options=(
  -DPORT=JSCOnly
  -DCMAKE_BUILD_TYPE=Release
  -DENABLE_STATIC_JSC=OFF
  -DCMAKE_POSITION_INDEPENDENT_CODE=ON
  -DUSE_BUN_JSC_ADDITIONS=ON
  -DEVENT_LOOP_TYPE=Generic
  -DENABLE_REMOTE_INSPECTOR=ON
  -DENABLE_TOOLS=OFF
  -DENABLE_API_TESTS=OFF
  -DENABLE_BACK_FORWARD_LIST_SWIFT=OFF
  -DENABLE_IPC_TESTING_SWIFT=OFF
  -DENABLE_WEBGPU=OFF
  -DENABLE_WEBGPU_SWIFT=OFF
  '-DCMAKE_INSTALL_RPATH=$ORIGIN'
  -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON
  '-DCMAKE_C_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0'
  '-DCMAKE_CXX_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0'
)

case "$system" in
  macos)
    # jsc-cc.sh picks -O3, -Os or -Oz per file. Clang rejects a PCH built at another level.
    options+=(
      -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0
      '-DCMAKE_C_FLAGS_RELEASE=-Os -DNDEBUG'
      '-DCMAKE_CXX_FLAGS_RELEASE=-Os -DNDEBUG'
      -DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON
      "-DCMAKE_C_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh"
      "-DCMAKE_CXX_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh"
      "-DCMAKE_SHARED_LINKER_FLAGS=-Wl,-dead_strip -Wl,-exported_symbols_list,$root/scripts/jsc.exports"
    )
    ;;
  windows)
    # Windows has its own ICU with the C API only (icu.dll). Use it with the ICU headers of WebKit, as on macOS.
    [[ $arch == aarch64 ]] && sdk_arch=arm64 || sdk_arch=x64
    icu=$(cygpath -m "${WindowsSdkDir%[\\/]}")/Lib/${WindowsSDKLibVersion%[\\/]}/um/$sdk_arch/icu.lib
    if [[ ! -f $icu ]]; then
      printf 'No icu.lib in the Windows SDK. Run this from a Visual Studio developer prompt.\n' >&2
      exit 1
    fi
    # A bare "bash" can be the one of WSL.
    launcher="$(cygpath -m "$BASH");$(cygpath -m "$root/scripts/jsc-cc.sh")"
    options+=(
      '-DCMAKE_C_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0 -DU_DISABLE_RENAMING=1'
      '-DCMAKE_CXX_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0 -DU_DISABLE_RENAMING=1'
      '-DCMAKE_C_FLAGS_RELEASE=/clang:-Os /DNDEBUG'
      '-DCMAKE_CXX_FLAGS_RELEASE=/clang:-Os /DNDEBUG'
      -DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON
      # The static C and C++ runtime, so an app ships no Visual C++ runtime DLLs.
      -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded
      "-DCMAKE_C_COMPILER_LAUNCHER=$launcher"
      "-DCMAKE_CXX_COMPILER_LAUNCHER=$launcher"
      "-DICU_INCLUDE_DIR=$(cygpath -m "$source_dir")/Source/WTF/icu"
      "-DICU_DATA_LIBRARY_RELEASE=$icu"
      "-DICU_I18N_LIBRARY_RELEASE=$icu"
      "-DICU_UC_LIBRARY_RELEASE=$icu"
    )
    ;;
  linux)
    # Keep only the JS* C API exported, so --gc-sections can drop the JS_EXPORT_PRIVATE code.
    mkdir -p "$build"
    version_script=$build/jsc.version
    {
      printf '%s\n' '{' '  global:'
      while IFS= read -r symbol || [[ -n $symbol ]]; do
        [[ -z $symbol || $symbol == \#* ]] && continue
        printf '    %s;\n' "${symbol#_}"
      done < "$root/scripts/jsc.exports"
      printf '%s\n' '  local:' '    *;' '};'
    } > "$version_script"
    # WebKit builds without C++ exceptions, so unwind tables only serve crash backtraces. They are 4 MB.
    linux_flags='-ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables -fno-unwind-tables'
    options+=(
      "-DCMAKE_C_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0 $linux_flags"
      "-DCMAKE_CXX_FLAGS=-DENABLE_AOT=0 -DOMAPP_JSC_AOT_RUNTIME=0 $linux_flags"
      '-DCMAKE_C_FLAGS_RELEASE=-Os -DNDEBUG'
      '-DCMAKE_CXX_FLAGS_RELEASE=-Os -DNDEBUG'
      -DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON
      "-DCMAKE_C_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh"
      "-DCMAKE_CXX_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh"
      "-DCMAKE_SHARED_LINKER_FLAGS=-Wl,--gc-sections -Wl,-z,pack-relative-relocs -Wl,--version-script,$version_script"
    )
    ;;
esac

cmake -S "$source_dir" -B "$build" -G Ninja "${options[@]}" "$@"
if [[ $system == linux ]]; then
  # GCC before 12 has no -Oz. Probe the compiler that CMake picked.
  cxx=$(sed -n 's/^CMAKE_CXX_COMPILER:[A-Z]*=//p' "$build/CMakeCache.txt")
  if ! printf 'void f() {}\n' | "$cxx" -x c++ -Oz -c -o /dev/null - >/dev/null 2>&1; then
    cmake -B "$build" "-DCMAKE_C_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh;-Os" \
      "-DCMAKE_CXX_COMPILER_LAUNCHER=$root/scripts/jsc-cc.sh;-Os"
  fi
fi
cmake --build "$build" --target JavaScriptCore --parallel "$jobs"

case "$system" in
  macos)
    name=libJavaScriptCore.dylib
    library=$build/lib/JavaScriptCore.framework/JavaScriptCore
    ;;
  linux)
    name=libJavaScriptCore.so
    library=$build/lib/$name
    ;;
  windows)
    name=JavaScriptCore.dll
    library=$build/bin/$name
    ;;
esac

# Replace the file. In-place writes invalidate macOS code signatures and kill processes that load the library.
cp -p "$library" "$output/.$name"
if [[ $system == macos ]]; then
  install_name_tool -id "@rpath/$name" "$output/.$name"
  xcrun strip -x "$output/.$name"
  codesign --force --sign - "$output/.$name"
elif [[ $system == linux ]]; then
  strip --strip-unneeded "$output/.$name"
  dynamic=$(nm -D --defined-only "$output/.$name" | awk '{ print $NF }' | LC_ALL=C sort -u)
  required=$(grep -oE 'b"JS[A-Za-z0-9_]+\\0"' "$root/crates/runtime/src/jsc/mod.rs" | sed 's/^b"//; s/\\0"$//' |
    LC_ALL=C sort -u)
  missing=$(LC_ALL=C comm -23 <(printf '%s\n' "$required") <(printf '%s\n' "$dynamic"))
  # GNU ld can keep its own section symbols in the dynamic table.
  extra=$(grep -vE '^(JS.*|_init|_fini|_edata|_end|__bss_start(__)?|_?_bss_end__|__end__)$' <<<"$dynamic" || true)
  if [[ -n $missing || -n $extra ]]; then
    rm -f "$output/.$name"
    [[ -z $missing ]] || printf '%s does not export:\n%s\n' "$name" "$missing" >&2
    [[ -z $extra ]] || printf '%s exports symbols outside the JS C API:\n%s\n' "$name" "$extra" >&2
    exit 1
  fi
  printf '%s: %s bytes, %s exported symbols\n' "$name" "$(stat -c %s "$output/.$name")" "$(wc -l <<<"$dynamic")"
elif [[ $system == windows ]]; then
  # A missing export fails only when an app starts. The LLVM that builds the DLL lists its exports.
  cxx=$(sed -n 's/^CMAKE_CXX_COMPILER:[A-Z]*=//p' "$build/CMakeCache.txt")
  dynamic=$("$(dirname "$cxx")/llvm-readobj" --coff-exports "$output/.$name" | tr -d '\r' | sed -n 's/^ *Name: //p' |
    LC_ALL=C sort -u)
  required=$(grep -oE 'b"JS[A-Za-z0-9_]+\\0"' "$root/crates/runtime/src/jsc/mod.rs" | sed 's/^b"//; s/\\0"$//' |
    LC_ALL=C sort -u)
  missing=$(LC_ALL=C comm -23 <(printf '%s\n' "$required") <(printf '%s\n' "$dynamic"))
  if [[ -n $missing ]]; then
    rm -f "$output/.$name"
    printf '%s does not export:\n%s\n' "$name" "$missing" >&2
    exit 1
  fi
  printf '%s: %s bytes, %s exported symbols, %s outside the JS C API\n' "$name" "$(stat -c %s "$output/.$name")" \
    "$(wc -l <<<"$dynamic")" "$(grep -cvE '^JS' <<<"$dynamic" || true)"
fi
mv -f "$output/.$name" "$output/$name"

if ((aot)); then
  if ! grep -q "webKitRevision\[\] = \"$revision\"" "$root/scripts/jsc-aot.cpp" ||
    ! grep -q "bunRevision\[\] = \"$bun_revision\"" "$root/scripts/jsc-aot.cpp"; then
    printf '%s\n' 'webKitRevision and bunRevision in scripts/jsc-aot.cpp must be revision and bun_revision' >&2
    exit 1
  fi
  bun_source=$root/target/bun-aot/source
  # A restored build cache can hold the folder with a broken repository. Git must not use the repository of omapp then.
  export GIT_CEILING_DIRECTORIES=$root/target/bun-aot
  if ! git -C "$bun_source" rev-parse --git-dir >/dev/null 2>&1; then
    rm -rf "$bun_source"
    git init "$bun_source"
    git -C "$bun_source" remote add origin https://github.com/oven-sh/bun.git
  fi
  git -C "$bun_source" sparse-checkout set --cone src scripts packages completions patches docs/lint test/aot/native
  if [[ $(git -C "$bun_source" rev-parse -q --verify HEAD || true) != "$bun_revision" ]]; then
    git -C "$bun_source" fetch --depth 1 origin "$bun_revision"
    # jsc-aot-front-end.ts changes Cargo.toml and Cargo.lock and adds src/omapp_aot. It does that again below.
    git -C "$bun_source" checkout -q --force --detach FETCH_HEAD
  fi
  # Both builds need identical sources, options and Bun built-in tables: AOT code embeds field offsets and
  # built-in IDs. These builds are separate from the runtime library above.
  size_launcher=$root/scripts/jsc-cc.sh
  if [[ $system == linux ]]; then
    cxx=c++
    for arg in "$@"; do
      [[ $arg == -DCMAKE_CXX_COMPILER=* ]] && cxx=${arg#-DCMAKE_CXX_COMPILER=}
    done
    if ! printf 'void f() {}\n' | "$cxx" -x c++ -Oz -c -o /dev/null - >/dev/null 2>&1; then
      size_launcher="$root/scripts/jsc-cc.sh;-Os"
    fi
  fi
  aot_source=$root/scripts/jsc-aot.cpp
  [[ $system != windows ]] || aot_source=$(cygpath -m "$aot_source")
  for runtime in 0 1; do
    build=$output/build-compiler
    flags="-DENABLE_AOT=1 -DOMAPP_JSC_AOT_RUNTIME=$runtime"
    [[ $system == linux ]] && flags+=" -ffunction-sections -fdata-sections"
    [[ $system == windows ]] && flags+=" -DU_DISABLE_RENAMING=1"
    aot_options=("${options[@]}" "-DOMAPP_JSC_AOT_SOURCE=$aot_source" "-DCMAKE_C_FLAGS=$flags" "-DCMAKE_CXX_FLAGS=$flags")
    [[ $system == linux ]] && aot_options+=("-DCMAKE_C_COMPILER_LAUNCHER=$size_launcher" "-DCMAKE_CXX_COMPILER_LAUNCHER=$size_launcher")
    if ((runtime)); then
      build=$output/build-aot
      # The runtime drops the inspector and keeps the compiler's field offsets with the padding in jsc-patches.
      # macOS links the static archives by hand. Linux and Windows use the shared library CMake already links.
      if [[ $system == macos ]]; then
        aot_options+=(-DENABLE_STATIC_JSC=ON -DENABLE_REMOTE_INSPECTOR=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DOMAPP_JSC_AOT_RUNTIME=ON)
      else
        aot_options+=(-DENABLE_REMOTE_INSPECTOR=OFF -DOMAPP_JSC_AOT_RUNTIME=ON)
      fi
    fi
    # AOT sources are written for Clang 21. The runtime library above keeps the compiler this script was given.
    aot_compiler=()
    if [[ $system == linux ]] && command -v clang-21 >/dev/null && command -v clang++-21 >/dev/null; then
      aot_compiler=(-DCMAKE_C_COMPILER=clang-21 -DCMAKE_CXX_COMPILER=clang++-21)
    elif [[ $system == macos && -n ${OMAPP_AOT_CLANG-} ]]; then
      # Use the headers of the system libc++. Clang's own headers need a newer __hash_memory.
      aot_compiler=(
        "-DCMAKE_C_COMPILER=$OMAPP_AOT_CLANG" "-DCMAKE_CXX_COMPILER=$OMAPP_AOT_CLANG++"
        "-DCMAKE_CXX_FLAGS=$flags -nostdinc++ -isystem $(xcrun --sdk macosx --show-sdk-path)/usr/include/c++/v1"
      )
    fi
    # A restored build cache can name the node of an older runner image, so CMake finds node again.
    cmake -U NODE_EXECUTABLE -S "$source_dir" -B "$build" -G Ninja "${aot_options[@]}" "$@" ${aot_compiler[@]+"${aot_compiler[@]}"}
    "${OMAPP_BUN:-bun}" "$root/scripts/jsc-aot-table.ts" "$bun_source" \
      "$source_dir/Source/JavaScriptCore" "$build/JavaScriptCore/DerivedSources/aot"
    cmake --build "$build" --target JavaScriptCore --parallel "$jobs"
  done
  if [[ $system == macos ]]; then
    name=libJavaScriptCoreAOTCompiler.dylib
    cp -p "$output/build-compiler/lib/JavaScriptCore.framework/JavaScriptCore" "$output/.$name"
    install_name_tool -id "@rpath/$name" "$output/.$name"
    xcrun strip -x "$output/.$name"
    codesign --force --sign - "$output/.$name"
    mv -f "$output/.$name" "$output/$name"
    name=libJavaScriptCoreAOT.dylib
    xcrun clang++ -dynamiclib -arch "${arch/aarch64/arm64}" -mmacosx-version-min=13.0 -o "$output/.$name" -Wl,-install_name,"@rpath/$name" \
      -Wl,-dead_strip -Wl,-x -Wl,-exported_symbols_list,"$root/scripts/jsc.exports" -Wl,-all_load \
      "$build/lib/libJavaScriptCore.a" "$build/lib/libWTF.a" "$build/lib/libbmalloc.a" -licucore -lobjc
    mv -f "$output/.$name" "$output/$name"
  elif [[ $system == windows ]]; then
    cp -p "$output/build-compiler/bin/JavaScriptCore.dll" "$output/JavaScriptCoreAOTCompiler.dll"
    cp -p "$output/build-aot/bin/JavaScriptCore.dll" "$output/JavaScriptCoreAOT.dll"
  else
    name=libJavaScriptCoreAOTCompiler.so
    cp -p "$output/build-compiler/lib/libJavaScriptCore.so" "$output/.$name"
    strip --strip-unneeded "$output/.$name"
    mv -f "$output/.$name" "$output/$name"
    name=libJavaScriptCoreAOT.so
    cp -p "$output/build-aot/lib/libJavaScriptCore.so" "$output/.$name"
    strip --strip-unneeded "$output/.$name"
    mv -f "$output/.$name" "$output/$name"
    compiler_symbols=$(nm -D --defined-only "$output/libJavaScriptCoreAOTCompiler.so" | awk '{ print $NF }')
    for symbol in JSCompileAOT JSGetAOTCompilerRevision; do
      grep -qx "$symbol" <<<"$compiler_symbols" || {
        printf '%s\n' "libJavaScriptCoreAOTCompiler.so does not export $symbol" >&2
        exit 1
      }
    done
    # The AOT engine ships as the engine of an app, so it needs every function that the runtime loads. It has no inspector.
    aot_symbols=$(nm -D --defined-only "$output/libJavaScriptCoreAOT.so" | awk '{ print $NF }')
    for symbol in JSLoadAOT JSAttachAOT JSGetAOTFunction $(grep -oE 'b"JS[A-Za-z0-9_]+\\0"' "$root/crates/runtime/src/jsc/mod.rs" | sed 's/^b"//; s/\\0"$//' | grep -v Inspector); do
      grep -qx "$symbol" <<<"$aot_symbols" || {
        printf '%s\n' "libJavaScriptCoreAOT.so does not export $symbol" >&2
        exit 1
      }
    done
  fi

  # Build the AOT front end with Bun's nightly toolchain.
  bun=$(command -v "${OMAPP_BUN:-bun}")
  codegen=$(PATH="$(dirname "$bun"):$PATH" "$bun" "$root/scripts/jsc-aot-front-end.ts" "$bun_source" "$source_dir/Source/JavaScriptCore")
  # Bun's release profile adds 4 MB without a speed gain. `z` saves 3.5 MB but takes 2.5x longer. -S removes 5
  # MB of debug maps.
  frontend_flags=()
  if [[ $system == windows ]]; then
    # COFF resolves references before dropping unused Bun exports. Keep only our three entry points in the archive.
    export RUSTFLAGS="${RUSTFLAGS-} -Ctarget-feature=+crt-static"
    frontend_flags=(-Cdebuginfo=0 --emit=llvm-ir=omapp_aot.ll)
  fi
  (cd "$bun_source" && BUN_CODEGEN_DIR=$codegen OMAPP_BUN_REVISION=$bun_revision cargo rustc --release -p omapp_aot \
    --config 'profile.release.opt-level="s"' --config 'profile.release.lto="fat"' -- ${frontend_flags[@]+"${frontend_flags[@]}"})
  if [[ $system == macos ]]; then
    name=libOmaAOTFrontend.dylib
    xcrun clang -dynamiclib -arch "${arch/aarch64/arm64}" -mmacosx-version-min=13.0 -o "$output/.$name" -Wl,-install_name,"@rpath/$name" \
      -Wl,-dead_strip -Wl,-x -Wl,-S -Wl,-exported_symbol,_omapp_aot_front_end -Wl,-exported_symbol,_omapp_aot_free \
      -Wl,-exported_symbol,_omapp_aot_revision \
      "$bun_source/target/release/libomapp_aot.a" -liconv -lc -lm
  elif [[ $system == windows ]]; then
    name=OmaAOTFrontend.dll
    opt -passes=internalize,globaldce -internalize-public-api-list=omapp_aot_front_end,omapp_aot_free,omapp_aot_revision \
      "$bun_source/omapp_aot.ll" -o "$output/build-aot/frontend.bc"
    llc -filetype=obj "$output/build-aot/frontend.bc" -o "$output/build-aot/frontend.obj"
    "$(dirname "$cxx")/lld-link" -dll -machine:"$sdk_arch" -opt:ref -out:"$(cygpath -m "$output/.$name")" \
      -export:omapp_aot_front_end -export:omapp_aot_free -export:omapp_aot_revision \
      "$output/build-aot/frontend.obj" "$bun_source/target/release/omapp_aot.lib" libcmt.lib kernel32.lib advapi32.lib bcrypt.lib \
      ntdll.lib userenv.lib ws2_32.lib synchronization.lib ole32.lib iphlpapi.lib
  else
    name=libOmaAOTFrontend.so
    # -u pulls the archive members that define the exports. --gc-sections then drops the rest, with their references
    # to Bun's C++ code: the version script hides their exports.
    version_script=$output/build-aot/omapp-aot.version
    printf '%s\n' '{ global: omapp_aot_front_end; omapp_aot_free; omapp_aot_revision; local: *; };' > "$version_script"
    c++ -shared -fPIC -o "$output/.$name" -Wl,--gc-sections -Wl,-z,defs \
      -Wl,-u,omapp_aot_front_end -Wl,-u,omapp_aot_free -Wl,-u,omapp_aot_revision \
      -Wl,--version-script,"$version_script" "$bun_source/target/release/libomapp_aot.a" -pthread -ldl -lm
    strip --strip-unneeded "$output/.$name"
  fi
  mv -f "$output/.$name" "$output/$name"
fi

{
  if [[ -f $output/libJavaScriptCoreAOT.dylib || -f $output/libJavaScriptCoreAOT.so || -f $output/JavaScriptCoreAOT.dll ]]; then
    cat "$root/target/bun-aot/source/LICENSE.md"
    printf '\n'
  fi
  printf 'JavaScriptCore from https://github.com/oven-sh/WebKit/tree/%s\n' "$revision"
  for component in JavaScriptCore WTF bmalloc; do
    find "$source_dir/Source/$component" \
      -type f \( -name 'LICENSE*' -o -name 'COPYING*' \) |
      LC_ALL=C sort |
      while IFS= read -r license; do
        printf '\n%s\n\n' "${license#"$source_dir/"}"
        cat "$license"
        printf '\n'
      done
  done
} > "$output/JavaScriptCore.LICENSE"

printf '%s\n' "$output/$name"
