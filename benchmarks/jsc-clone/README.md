# Selective native JSC structured clone

The cyclic Map, cyclic Set and shared record were faster in all five pairs
of runs. The plain and mixed record medians changed by less than 1% with
the default field order. Their wire sizes stayed the same.

The probe costs time when a small graph falls back. BigInt and three bytes
took 0.30 µs longer to encode and 2 µs longer per worker round trip.
A single self-reference before the rows also took 5% longer per round trip.
The Set grew by 1,070 bytes. The patched macOS arm64 library grew by
82,352 bytes before adding the benchmark hooks.

## Worker echo

Times are microseconds per round trip. Each worker decodes and re-encodes
the message. Speedup is baseline time divided by selective time.

| Payload | Route | Baseline | Selective | Speedup | JSC bytes | JSC handoff |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Cyclic Map | Binary | 3,038 | 815 | 3.73x | 723 | 688 |
| Cyclic Set | Binary | 513 | 264 | 1.94x | 238 | 225 |
| 5,000 references to one record | Binary | 1,157 | 411 | 2.81x | 360 | 344 |
| Small object | JSON | 22.6 | 22.6 | 1.00x | 31.3 | 23.4 |
| 14,000 plain records | JSON | 8,807 | 8,764 | 1.00x | 13,849 | 12,828 |
| Mixed records | Graph | 14,839 | 14,747 | 1.01x | 13,637 | 12,786 |
| Mixed, bytes first | Graph | 16,275 | 16,486 | 0.99x | 13,879 | 12,882 |
| Self-reference before rows | Graph | 15,628 | 16,447 | 0.95x | 13,938 | 12,996 |
| Self-reference after rows | Graph | 20,411 | 20,567 | 0.99x | 13,766 | 13,079 |
| BigInt and 3 bytes | Graph | 26.8 | 28.8 | 0.93x | 27.4 | 22.2 |
| 1 MiB Uint8Array | Graph | 303 | 281 | 1.08x | 564 | 209 |
| Object holding a 1 MiB Uint8Array | Graph | 255 | 216 | 1.18x | 626 | 216 |
| Transfer 1 MiB ArrayBuffer | Transfer | 153 | 150 | 1.02x | — | 129 |

- **Baseline** runs the existing plain JSON and JavaScript graph codecs.
  **Selective** adds native binary serialization after plain JSON declines.
  Both use the same release build and the real worker queue.
- **JSC bytes** uses the JSC shell codec and sends a transferable byte array.
  **JSC handoff** keeps the shell's native message in a single locked slot
  and signals the worker through its queue. This models a native handoff
  with one message in flight. Both skip omapp's route and compatibility checks.
- The transfer case moves the original buffer in both directions and checks
  that it detached. Other tests leave the input attached.

## Codec and local clone

Each cell shows **baseline / selective**. Sizes include the UTF-8 envelope
and all buffers. Encoding includes the copy of separate buffers. Decoding
reuses the encoded input. Local structuredClone() decodes native data
directly from JSC's vector.

| Payload | Encode (µs) | Decode (µs) | Local clone (µs) | Wire bytes |
| --- | ---: | ---: | ---: | ---: |
| Cyclic Map | 875 / 220 | 561 / 136 | 834 / 360 | 134,710 / 63,749 |
| Cyclic Set | 83.3 / 36.0 | 122 / 73.3 | 129 / 108 | 23,935 / 25,005 |
| 5,000 references to one record | 327 / 150 | 274 / 32.4 | 390 / 180 | 40,058 / 30,032 |
| Small object | 0.118 / 0.118 | 0.086 / 0.086 | 0.202 / 0.200 | 21 / 21 |
| 14,000 plain records | 2,270 / 2,271 | 1,353 / 1,330 | 3,686 / 3,641 | 1,027,379 / 1,027,379 |
| Mixed records | 3,543 / 3,346 | 3,146 / 3,148 | 3,489 / 3,578 | 733,557 / 733,557 |
| Mixed, bytes first | 3,548 / 3,586 | 3,186 / 3,102 | 4,522 / 4,220 | 733,557 / 733,557 |
| Self-reference before rows | 3,549 / 3,408 | 3,186 / 3,161 | 5,213 / 4,637 | 733,488 / 733,488 |
| Self-reference after rows | 5,766 / 5,678 | 3,200 / 3,114 | 7,007 / 6,858 | 733,488 / 733,488 |
| BigInt and 3 bytes | 0.734 / 1.03 | 0.398 / 0.414 | 0.582 / 0.898 | 129 / 129 |
| 1 MiB Uint8Array | 28.9 / 33.4 | 0.265 / 0.246 | 30.8 / 30.3 | 1,048,656 / 1,048,656 |
| Object holding a 1 MiB Uint8Array | 38.3 / 38.7 | 0.488 / 0.496 | 38.7 / 38.3 | 1,048,693 / 1,048,693 |

## Routing

1. Try the existing plain JSON writer. It reads direct data slots and dense
   array elements without invoking getters or toJSON.
2. For a Map, Set, ordinary object or array, start writing JSC binary data.
   Continue if the serializer encounters a Map, a Set or eight reference
   tags early. Otherwise it stops at the next value after 1 KiB of output.
   This avoids a full extra traversal of large mixed records. A Map or
   repeated references late in a graph can miss the fast path.
3. Keep the JavaScript graph codec for everything else, including accessors,
   repeated Dates, Errors, Blobs, shared or resizable memory and buffers
   above 16 KiB. Only this encoder calls getters. Explicit transfers and
   contexts with marked uncloneable objects bypass both fast paths.

History and IndexedDB keep their JSON formats. Older JSC libraries without
the new hooks keep the baseline routes. The benchmark checks aliasing,
single getter reads, transfers, sparse arrays, stored Maps and the routing
thresholds. The raw JSC shell changed Blob, DOMException and object-valued
Error.cause in the compatibility checks.

An [earlier experiment](HYBRID.md) tried binary data for all supported
mixed graphs. It grew mixed records from 733,557 to 1,443,254 bytes.

## Run

On Apple Silicon, build JSC locally so Ninja has its object files.
Run from the repository root.

```sh
bash scripts/build-jsc.sh
cargo build -p omapp-cli -p omapp-runtime --release --locked
python3 benchmarks/jsc-clone/run.py --compare --runs 5
```

The runner builds a temporary library with the JSC shell codec and a switch
to disable the two graph hooks in every context for baseline runs. It leaves
the installed library unchanged. The isolated codec tests read worker.js
from disk. Rebuild the release runtime after edits for worker and local
clone tests, which use its embedded copy.

Measured on Apple M4 Pro, macOS 27.2.1, JSC 98ba51559772 with omapp's
patches. The tables show medians of five process medians, alternating which
mode ran first. Each process rotated the methods, warmed up for six rounds
and measured 21 rounds. The JSC columns use the selective runs. A power
save blocker kept the windowless app from being throttled.

The Map has 2,000 BigInt keys. Each points to a Set containing a Date and
the Map itself. The Set test uses 5,000 integers plus the Set itself.
Mixed records add a reference to the first of 14,000 rows and three bytes.
The self-reference cases point back to the object containing the rows.

<details>
<summary>Earlier plain JSON benchmark at 7e2c6ed4</summary>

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

The tests used the same machine and JSC revision. Three pairs of runs
alternated release builds. The Electron API benchmark ran three times per
library with the release test executable.

</details>
