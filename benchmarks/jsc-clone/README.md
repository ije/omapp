# Plain JSON and native JSC structured clone

For 14,000 plain records, the new path cut worker round-trip time by 39%
from 14.00 ms to 8.50 ms. That is 31% less time than the native JSC handoff.
The plain message grew by 40% because JSON repeats the field names.

JSC writes the existing `{ p: value }` format from data slots and dense array
elements. It never calls getters or `toJSON`. If it sees an accessor, a repeated
object, a hole or a value JSON would change, it drops the partial text. The
JavaScript codec may revisit plain data but calls each getter only once.
It keeps the compact records, shared key lists and separate buffers for mixed
messages. Transfer lists and contexts that have marked uncloneable objects
also use this codec.

## Worker echo

Times are microseconds per round trip. Lower is better. Each echo includes
encoding and decoding in both directions, with one message in flight.

| Payload | Graph codec | With plain JSON | JSC via bytes | JSC via native message |
| --- | ---: | ---: | ---: | ---: |
| Small object | 24.8 | 23 | 32.3 | 24 |
| 14,000 plain records | 13,997 | 8,503 | 13,104 | 12,369 |
| Mixed records | 14,582 | 14,701 | 13,388 | 12,391 |
| Mixed, bytes first | 16,041 | 15,660 | 13,260 | 12,312 |
| Cyclic Map | 3,044 | 3,107 | 712 | 668 |
| 1 MiB Uint8Array | 305 | 293 | 554 | 205 |
| Transfer 1 MiB ArrayBuffer | 142 | 142 | — | 132 |

- **Graph codec** is the previous single-pass JavaScript codec. **With plain
  JSON** adds the fast path. Both use omapp's worker API.
- **JSC via bytes** copies JSC's binary output into a Uint8Array and transfers
  that buffer through the same worker API. The original value stays attached.
- **JSC via native message** keeps the JSC shell's Message in a single locked
  slot. The worker queue carries its byte count as a signal. This models a
  native handoff. A production queue would need to own each message separately.
  Only the transfer test moves the original buffer and checks that it detached.

Native JSC still won on mixed records and cyclic Maps. Its shell codec changed
Blob, DOMException and object-valued Error.cause in the round-trip checks.

## Codec and local clone

Each cell lists **graph codec / with plain JSON / JSC** in microseconds.

| Payload | Encode | Decode | Local clone |
| --- | ---: | ---: | ---: |
| Small object | 0.251 / 0.117 / 0.223 | 0.204 / 0.087 / 0.109 | 0.211 / 0.224 / 0.292 |
| 14,000 plain records | 3,920 / 2,226 / 3,851 | 2,128 / 1,308 / 1,931 | 3,955 / 3,610 / 5,627 |
| Mixed records | 3,390 / 3,292 / 3,824 | 2,308 / 2,980 / 1,934 | 3,307 / 4,208 / 5,593 |
| Mixed, bytes first | 3,361 / 3,413 / 3,848 | 2,996 / 2,989 / 1,922 | 4,258 / 4,334 / 5,648 |
| Cyclic Map | 900 / 898 / 175 | 586 / 668 / 119 | 836 / 820 / 297 |
| 1 MiB Uint8Array | 37.8 / 48 / 97.1 | 0.267 / 0.225 / 24.6 | 33.2 / 28.5 / 46.3 |

The mixed payload kept its size. Its worker round trip changed by less than
1%, though local cloning and decoding took longer in this run. Sizes count
UTF-8 JSON plus separate buffers or JSC binary output.

| Payload | Graph bytes | With plain JSON, bytes | JSC bytes |
| --- | ---: | ---: | ---: |
| Small object | 63 | 21 | 26 |
| 14,000 plain records | 733,456 | 1,027,379 | 1,443,173 |
| Mixed records | 733,557 | 733,557 | 1,443,247 |
| Mixed, bytes first | 733,557 | 733,557 | 1,443,254 |
| Cyclic Map | 134,710 | 134,710 | 63,748 |
| 1 MiB Uint8Array | 1,048,656 | 1,048,656 | 1,048,607 |

## Electron API

Times are milliseconds per operation. These measurements use the same release
test executable with the JSC library built before and after patch 20.

| Operation | Graph codec | With plain JSON |
| --- | ---: | ---: |
| IPC invoke, plain records | 13.20 | 7.41 |
| IPC invoke, mixed records | 13.42 | 13.91 |
| IPC post, plain records | 6.62 | 3.56 |
| Context bridge call, plain records | 13.92 | 7.07 |

## Run

On Apple Silicon, build JSC locally so Ninja has its object files. Run these
commands from the repository root.

```sh
bash scripts/build-jsc.sh
cargo build -p omapp-cli -p omapp-runtime --release --locked
python3 benchmarks/jsc-clone/run.py
cargo test -p omapp-runtime --release --locked --test bench clone_round_trips -- --ignored --nocapture
```

The Python runner compares the current codec with a temporary library that
adds JSC's shell codec. It leaves the installed library unchanged. Rebuild the
release runtime after editing worker.js. The isolated tests load worker.js
from disk. Local clone and worker tests use the embedded copy.

The records match the runtime's clone_round_trips benchmark. Mixed records
add a reference to the first row and a three-byte typed array. The Map has
2,000 BigInt keys, each pointing to a Set containing a Date and the Map itself.
Encoding includes one copy of separate buffers. Decoding reuses the encoded
input, so omapp only creates a view over received bytes. Local clone compares
structuredClone() with a direct JSC round trip in C++.

Measured on Apple M4 Pro, macOS 27.2.1, JSC 98ba51559772 with omapp's
patches. Three pairs of runs used the same JSC library, alternating which
release build ran first. Each process rotated the methods, warmed up for six
rounds and measured 21 rounds. The windowless app held a power save blocker
to prevent macOS from throttling it after the first worker message. Results
are medians of the process medians. JSC columns use the runs with the new
codec. Worker times include scheduling.

The separate Rust benchmark also ran three times per library. IPC used six
warmup and 21 measured rounds per case. The bridge used one warmup and seven
measured rounds.
