#!/usr/bin/env bash
# Moves the JavaScriptCore pins to new commits of Bun's WebKit fork and of Bun, and reports the hunks of
# jsc-patches that do not apply to the new source. With --dry-run it changes no file of the repository.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
dry_run=0
hashes=()
for arg in "$@"; do
  case "$arg" in
    --dry-run) dry_run=1 ;;
    -h | --help)
      printf 'Usage: %s [--dry-run] <webkit-commit> <bun-commit>\n' "${0##*/}"
      exit 0
      ;;
    *) hashes+=("$arg") ;;
  esac
done
if ((${#hashes[@]} != 2)) || [[ ! ${hashes[0]} =~ ^[0-9a-f]{40}$ || ! ${hashes[1]} =~ ^[0-9a-f]{40}$ ]]; then
  printf 'Usage: %s [--dry-run] <webkit-commit> <bun-commit> (full 40-digit hashes)\n' "${0##*/}" >&2
  exit 2
fi
revision=${hashes[0]}
bun_revision=${hashes[1]}

build_script=$root/scripts/build-jsc.sh
aot_source=$root/scripts/jsc-aot.cpp
action=$root/.github/actions/native/action.yml
old_revision=$(sed -n 's/^revision=//p' "$build_script")
old_bun_revision=$(sed -n 's/^bun_revision=//p' "$build_script")

# A scratch checkout, separate from the build folders, so a failed bump does not touch a working build.
scratch=${OMAPP_BUMP_DIR:-$root/target/bump-jsc}
fetch() { # folder, URL, commit, sparse paths...
  local folder=$1 url=$2 commit=$3
  shift 3
  if [[ ! -d $folder/.git ]]; then
    rm -rf "$folder"
    git init -q "$folder"
    git -C "$folder" remote add origin "$url"
    git -C "$folder" config core.autocrlf false
  fi
  git -C "$folder" sparse-checkout set --cone "$@"
  if [[ $(git -C "$folder" rev-parse -q --verify HEAD || true) != "$commit" ]]; then
    git -C "$folder" fetch -q --depth 1 --filter=blob:none origin "$commit"
  fi
  git -C "$folder" checkout -q --force --detach "$commit"
  git -C "$folder" clean -q -fdx
}
fetch "$scratch/webkit" https://github.com/oven-sh/WebKit.git "$revision" Source/JavaScriptCore Source/WTF Source/bmalloc Source/cmake
fetch "$scratch/bun" https://github.com/oven-sh/bun.git "$bun_revision" scripts/build/ci-images

# The npm release of Bun that Bun's CI uses for this commit. It runs Bun's codegen for the AOT front end.
bun_version=$(awk '/^  bun: \{/ { found = 1 } found && /version:/ { gsub(/[^0-9.]/, ""); print; exit }' \
  "$scratch/bun/scripts/build/ci-images/spec.ts")
[[ $bun_version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
  printf 'Cannot find the Bun version in scripts/build/ci-images/spec.ts of Bun\n' >&2
  exit 1
}

# Apply each patch on top of the ones before it. A rejected hunk can make later hunks fail too.
failed=0
for patch in "$root"/scripts/jsc-patches/*.patch; do
  name=${patch##*/}
  if git -C "$scratch/webkit" apply --check "$patch" 2>/dev/null; then
    git -C "$scratch/webkit" apply "$patch"
    printf 'ok      %s\n' "$name"
    continue
  fi
  failed=1
  printf 'FAILED  %s\n' "$name"
  git -C "$scratch/webkit" apply --reject "$patch" >/dev/null 2>&1 || true
  while IFS= read -r reject; do
    file=${reject#"$scratch/webkit/"}
    file=${file%.rej}
    # Name each hunk by the function in its header, as jsc-patch.md does.
    grep '^@@' "$reject" | sed -E "s|^@@ [^@]* @@ ?(.*)$|        $file: \\1|"
    rm -f "$reject"
  done < <(find "$scratch/webkit" -name '*.rej' -not -path '*/.git/*' | LC_ALL=C sort)
done

if ((!dry_run)); then
  sed -i.bak -e "s/^revision=.*/revision=$revision/" -e "s/^bun_revision=.*/bun_revision=$bun_revision/" "$build_script"
  sed -i.bak -e "s/$old_revision/$revision/g" -e "s/$old_bun_revision/$bun_revision/g" "$aot_source"
  sed -i.bak -E "s/(\"\\\$bun_pkg@)[0-9.]+\"/\\1$bun_version\"/" "$action"
  rm -f "$build_script.bak" "$aot_source.bak" "$action.bak"
fi

printf '\nWebKit %s -> %s\nBun    %s -> %s (npm bun %s)\n' "$old_revision" "$revision" "$old_bun_revision" \
  "$bun_revision" "$bun_version"
if ((dry_run)); then
  printf 'Dry run: no file changed.\n'
elif ((failed)); then
  printf 'Pins updated. Fix the failed hunks in %s, then run scripts/build-jsc.sh.\n' "$scratch/webkit"
else
  printf 'Pins updated. Run scripts/build-jsc.sh, and scripts/build-jsc.sh --aot for AOT.\n'
fi
exit "$failed"
