"""Run the clone benchmark with a temporary build of omapp's JSC (Apple Silicon)."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--compare', action='store_true', help='also run without the native graph codec')
parser.add_argument('--runs', type=int, default=1, help='runs per codec with the same library')
args = parser.parse_args()
if args.runs < 1:
  parser.error('--runs must be positive')

here = Path(__file__).resolve().parent
root = here.parents[1]
jsc = root / 'target/bun-jsc'
build = jsc / 'macos-aarch64/build'
source = jsc / 'source/Source/JavaScriptCore'
release = Path(os.environ.get('CARGO_TARGET_DIR', root / 'target')).resolve() / 'release'
if not (build / 'build.ninja').is_file():
  raise SystemExit('Run bash scripts/build-jsc.sh on Apple Silicon first')
if not all((release / name).is_file() for name in ['omapp', 'omapp-runtime']):
  raise SystemExit('Run cargo build -p omapp-cli -p omapp-runtime --release --locked first')

# Reuse the exact compile flags and all but one object from the release build.
units = (build / 'JavaScriptCore/DerivedSources/unified-sources').glob('UnifiedSource-API-*.cpp')
include = '#include "API/JSContextRef.cpp"'
unit = next((path for path in units if include in path.read_text()), None)
if not unit:
  raise SystemExit('Cannot find JSContextRef.cpp in the JSC build')
commands = subprocess.check_output(['ninja', '-t', 'commands', 'JavaScriptCore'], cwd=build, text=True).splitlines()
compile_cmd = shlex.split(next(line for line in commands if line.endswith(str(unit))))
compiler = next(i for i, arg in enumerate(compile_cmd) if arg.endswith('/clang++'))
flags = compile_cmd[compiler:compile_cmd.index('-MD')]
link_cmd = next(line for line in commands if ' -dynamiclib ' in line and 'JavaScriptCore.framework/Versions/' in line)
link = shlex.split(link_cmd.split(' && ')[1])

tmp = Path.home() / '.agents/tmp'
tmp.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(prefix='omapp-jsc-clone-', dir=tmp) as folder:
  out = Path(folder)
  library = out / 'libJavaScriptCore.dylib'
  context = (source / 'API/JSContextRef.cpp').read_text()
  hook = '        return JSGlobalContextRetain(toGlobalRef(globalObject));'
  if context.count(hook) != 1:
    raise SystemExit('Cannot find the default JSC global object')
  install = '        extern void installCloneBench(JSGlobalObject*);\n        installCloneBench(globalObject);\n'
  (out / 'api.cpp').write_text(unit.read_text().replace(include, context.replace(hook, install + hook)))
  for path, opt in [(out / 'api.cpp', '-Os'), (here / 'clone.cpp', '-O3')]:
    status = subprocess.run([*flags, opt, '-c', path, '-o', out / (path.stem + '.o')], cwd=build).returncode
    if status:
      raise SystemExit(status)
  link[link.index(compile_cmd[compile_cmd.index('-o') + 1])] = out / 'api.o'
  link[link.index('-o') + 1] = library
  link[link.index('-install_name') + 1] = '@rpath/' + library.name
  link.append(out / 'clone.o')
  status = subprocess.run(link, cwd=build).returncode
  if status:
    raise SystemExit(status)
  subprocess.run(['xcrun', 'strip', '-x', library], check=True)
  subprocess.run(['codesign', '--force', '--sign', '-', library], check=True)
  original = build.parent / library.name
  print('JSC size change (bytes)', library.stat().st_size - original.stat().st_size, flush=True)

  env = dict(os.environ, OMAPP_JSC_LIBRARY=str(library), OMAPP_RUNTIME=str(release / 'omapp-runtime'),
             OMAPP_BENCH_ROOT=str(root))
  for i in range(args.runs):
    modes = ['baseline', 'selective'] if args.compare else ['selective']
    if i % 2:
      modes.reverse()
    for mode in modes:
      if mode == 'baseline':
        env['OMAPP_BENCH_NO_GRAPH'] = '1'
      else:
        env.pop('OMAPP_BENCH_NO_GRAPH', None)
      print('BEGIN', mode, i + 1, flush=True)
      status = subprocess.run([release / 'omapp', 'run', here / 'main.js'], cwd=root, env=env).returncode
      if status:
        raise SystemExit(status)
