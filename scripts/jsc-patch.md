# JavaScriptCore patch guide

The [build script](build-jsc.sh) pins Bun’s WebKit fork and applies the patches in [jsc-patches](jsc-patches) in the order of their numbers. Each file has one purpose. The tables name each hunk by the function or the place that it changes. Paths start at `Source/JavaScriptCore/` unless stated otherwise.

The build script applies the series to a separate index and writes only the files that differ from it. So a checkout with an older series gets the new one, and the other files keep their times for an incremental build.

To move the pins, run [bump-jsc.sh](bump-jsc.sh) `<webkit-commit> <bun-commit>`, with `--dry-run` to change no file. It fetches the new sources into `target/bump-jsc`, applies the series there, and lists the hunks that fail, for each patch file. It also sets the revisions in `jsc-aot.cpp` and the npm version of Bun that builds the AOT codegen in `.github/actions/native/action.yml`.

To change a patch file: apply the files before it to a clean checkout and commit them there, apply the file, make the change, and write `git diff` without its `index` lines back to the file. Then check that the files after it still apply.

## 01-locks

A JavaScript call already holds its VM lock when it enters a native function. omapp keeps that lock across the callback. Native code can call JavaScript in another VM on the same thread. The thread must use the atom table of the active VM for property lookup. A C API call from outside JavaScript still needs to acquire the lock.

| File | Place | Reason |
|---|---|---|
| `API/APICallbackFunction.h` | `APICallbackFunction::callImpl` | Keep the outer lock while the native function runs. This saves a release and acquisition for every callback. |
| `runtime/JSLock.cpp` | `JSLockHolder::JSLockHolder(VM&)`, `~JSLockHolder` | Skip the inner lock only if this thread holds the lock and already uses the VM’s atom table. Otherwise acquire the lock and restore the previous table on return. |
| `runtime/JSLock.h` | `JSLockHolder` fields | Store the previous atom table in the lock holder for nested calls across VMs. |
| `API/JSBase.cpp` | `JSCheckScriptSyntax`, `JSGarbageCollect`, `JSReportExtraMemoryCost`, `JSSynchronousGarbageCollectForDebugging`, `JSSynchronousEdenCollectForDebugging`, `JSGetMemoryUsageStatistics` | Acquire a `JSLockHolder`. |
| `API/JSContextRef.cpp` | `JSGlobalContextRetain`, `JSGlobalContextRelease`, `JSContextGetGlobalObject`, `JSContextGetGlobalContext`, `JSGlobalContextCopyName`, `JSGlobalContextSetName`, `JSGlobalContextSetUnhandledRejectionCallback` | Acquire a `JSLockHolder`. |
| `API/JSTypedArray.cpp` | the include of `JSLock.h`, and the typed array and array buffer functions from `JSValueGetTypedArrayType` to `JSObjectGetArrayBufferByteLength` | Acquire a `JSLockHolder`. The length getters get a name for their `ctx` argument. |

## 02-error-reporting

| File | Place | Reason |
|---|---|---|
| `API/JSAPIGlobalObject.cpp` | `reportUncaughtExceptionAtEventLoop` | Send errors of deferred work, like FinalizationRegistry callbacks, to the global `reportError()`, as in browsers. |
| `API/JSAPIGlobalObject.cpp`, `.h` | `promiseRejectionTracker` | A handler added to a rejected promise calls the rejection callback with `(promise, reason, true)` in a microtask, for `rejectionhandled`. |
| `runtime/JSFinalizationRegistry.cpp` | `runFinalizationCleanup` | Report a cleanup callback error and continue with the other callbacks. Keep termination exceptions. |
| `runtime/JSMicrotask.cpp` | `Bun__reportUnhandledError` | Supply Bun’s microtask error hook in standalone and omapp AOT runtime builds. Send errors to the global object’s event-loop error handler. |

## 03-module-loader

| File | Place | Reason |
|---|---|---|
| `API/JSAPIGlobalObject.cpp` | includes, `globalObjectMethodTable`, `moduleLoaderResolve`, `moduleLoaderImportModule`, `moduleLoaderFetch`, `moduleLoaderCreateImportMetaProperties`, `visitChildrenImpl` | Resolve module URLs as browsers do, fetch source through the loader function of the host, and make `import.meta.url`. |
| `API/JSAPIGlobalObject.h` | `setModuleLoader`, `m_moduleLoader` | Keep the loader function through a GC write barrier. |
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSGlobalContextSetModuleLoader` | Install the loader. |

## 04-host-calls

| File | Place | Reason |
|---|---|---|
| `API/JSBase.cpp` | `BytecodeSourceProvider`, `JSEvaluateScriptLatin1`, `JSScriptCreateBytecodeLatin1` | Run Latin-1 source in place with cached bytecode, and make that bytecode. |
| `API/JSBase.cpp` | `JSContextGroupHeapUsage` | Read current heap capacity and live heap size after the last full collection. |
| `API/JSBase.cpp` | `JSGetHeapSizeStatistics` | Read heap size, capacity and external memory for Node without counting each object by type. DevTools still uses the full statistics. |
| `API/JSBase.cpp` | `RecordingSourceProvider`, `JSEvaluateScriptLatin1WithRecording`, `JSCommitScriptBytecode` | Record bytecode as a bundled script runs. Collect the program and compiled functions at flush. |
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSContextGroupTrimIdleHeap`, `JSContextGroupShrinkFootprint`, `JSGlobalContextDrainMicrotasks` | Mark idle collections and return recoverable bytecode to the cache. Allow the window VM to keep active code linked. Let Rust drain microtasks. |

## 05-inspector

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSAPIInspectorChannel`, `JSGlobalContextConnectInspector`, `JSGlobalContextDispatchInspectorMessage`, `JSGlobalContextDisconnectInspector` | Route local inspector messages to devtools. Let the debugger use the pause callback of the host. |

## 06-terminate

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSContextGroupTerminate` | Let another thread stop the script while the VM thread holds the lock, also in `Atomics.wait`. |

## 07-deferred-work

Deferred work (FinalizationRegistry callbacks, async WebAssembly results) and `Atomics.waitAsync` timeouts run on the event loop of the host, not on a JSC run loop.

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSContextGroupCreateWithAsyncWait`, `JSContextGroupWaitDelay`, `JSContextGroupSetDeferredWorkCallback`, `JSContextGroupRunDeferredWork` | Make groups with async waits, expose the next waiter deadline, register a wake callback, and run due work on the VM thread. |
| `runtime/DeferredWorkTimer.cpp` | `~DeferredWorkTimer`, `doWork` | Own the wait queue. A watchdog stop ends this pass, and the host is woken for the remaining work. |
| `runtime/DeferredWorkTimer.cpp` | `scheduleWorkSoonIfActive`, `fireSoon`, `setWorkDueCallback`, `cancelPendingWorkSafe`, `cancelPendingWork`, `didResumeScriptExecutionOwner` | Wake the host each time that work can become due. |
| `runtime/DeferredWorkTimer.h` | `wakeEmbedder`, `m_workDue`, `allowsAPIWait`, `apiWaitQueue` | Declare the wait queue and the wake callback, under the task lock. |
| `runtime/AtomicsObject.cpp` | `AtomicsObject::finishCreation` | Expose `waitAsync` to C API groups with a deadline source of the host. |
| `runtime/WaiterListManager.h`, `.cpp` | `APIWaitQueue`, `Waiter::hasTimer`, `Waiter::clearTimer`, `waitAsyncImpl` | Keep waiter deadlines in an ordered map, expire them on the owner thread, and wake the host for a new earliest deadline. |
| `runtime/VM.cpp` | `VM::~VM` | Unregister the waiters of the group before VM teardown. |

## 08-strings

| File | Place | Reason |
|---|---|---|
| `API/JSValueRef.cpp`, `API/JSContextRefPrivate.h` | `JSValueGetStringCharacters`, `JSValueMakeStringLatin1`, `JSValueMakeStringUTF16`, `JSValueMakeStringUTF8`, `JSStringConvertCharactersToUTF8` | Read Latin-1 or UTF-16 directly, and convert to UTF-8 with SIMD. |

## 09-buffers

| File | Place | Reason |
|---|---|---|
| `API/JSTypedArray.cpp`, `API/JSContextRefPrivate.h` | `JSValueGetBytes`, `JSObjectMakeUint8ArrayUninitialized`, `TakenContents`, `JSObjectTakeContents`, `JSContentsGetBytes`, `JSObjectMakeWithContents`, `JSContentsRelease` | Borrow bytes for immediate use, make output arrays, and move or share backing stores and compiled WebAssembly modules across VMs. The receiver must release the contents. |

## 10-aot-runtime

The [AOT build](build-jsc.sh) uses separate compiler and runtime libraries. The image must work with the object layout of the runtime.

| File | Place | Reason |
|---|---|---|
| `CMakeLists.txt` | after `include(aot/AOT.cmake)` | Compile the AOT program sources and `jsc-aot.cpp` when required. Link Objective-C and compression on Apple platforms. |
| `aot/AOT.cmake` | builtin table sources | Include the generated builtin table also in the static archive of the AOT runtime. |
| `API/JSAPIGlobalObject.cpp` | includes, `omappAOTModuleHost`, `globalObjectMethodTable` | Connect the AOT module host of `jsc-aot.cpp`. |
| `aot/runtime/AOTRemovableFeature.h` | `isFeatureRemoved`, `removedFeatureAt`, `recordRemovableDefinition`, `callRemovable`, `callRemovableBody` | Mark the JIT as removed in the AOT runtime, select that result at compile time, and trap in each function that Bun marks as JIT only, so the linker drops the JIT code. |
| `heap/SlotVisitor.cpp` | `SlotVisitor::drainStack` | Make the `verifyGC` cell visit check a constant `false` in the AOT runtime. The linker drops the validator. |
| `runtime/JSGlobalObject.h` | after `m_inspectorDebuggable` | Reserve two pointer slots in the AOT runtime without the inspector, so its later fields have the offsets of the compiler. |
| `runtime/Options.cpp` | `applyCompiledCodeDefaults`, `notifyOptionsChanged` | Enable AOT in the runtime. Keep signal handlers on so `SharedArrayBuffer` and fast WebAssembly memory work without the JIT. |
| `runtime/Options.h` | `DECLARE_OPTION_ACCESSORS`, `runsCompiledImage` | Make JIT options constant false and compiled-image mode constant true in the AOT runtime. Keep the option storage layout of the compiler. |
| `../cmake/OptionsJSCOnly.cmake` | `CMAKE_POSITION_INDEPENDENT_CODE` | Keep position-independent code in the AOT archive that becomes a shared library. |

## 11-aot-shared-image

The image is in `app.dylib` or `app.so`, not in the main executable.

| File | Place | Reason |
|---|---|---|
| `aot/image/AOTFaultTable.cpp` | includes, `isCodeOfThisProgram` | Identify code in the shared library of the engine for the fault handler on Linux, as on Darwin. |
| `aot/image/AOTImageLoading.cpp` | includes, `findSegmentOfExecutable` (Linux and Darwin) | Find the segment that holds the image in the loaded object that contains it. |
| `aot/image/AOTImageLoading.cpp` | `openSharedObjectContaining`, `useImage` | On Linux, open the shared object that holds the image and check its header bytes, when the executable does not hold it. |

## 12-aot-fixes

| File | Place | Reason |
|---|---|---|
| `aot/image/AOTFunctionSources.cpp` | `collectClosureFunctionsWithSource` | Give no closure source for runtime modules without source text: they show `[native code]`. |
| `aot/image/AOTFunctionSources.cpp` | `collectModuleQuotedSources` | Keep quoted diagnostic sources of up to 1,024 code units, to limit the image size. |
| `aot/runtime/AOTBuiltinCells.cpp` | `makeFunctionOfMissingHost` | Keep the missing-host function path for each overload in the compiler table. |
| `aot/runtime/AOTModuleInstances.cpp` | `Modules::findMockForField`, `Modules::resolveVariable` | Convert the star-export bit to `bool` for aggregate initialization. |
| `aot/runtime/AOTModules.cpp` | `ModuleRecord::resolveOwnExport` | The same conversion when export resolution follows a re-export. |

## 13-build-flags

| File | Place | Reason |
|---|---|---|
| `CMakeLists.txt` | dependency of `JavaScriptCore_CopyPrivateHeaders` | Apply the private-header dependency only for Visual Studio. Other generators build the headers without a dependency cycle. |
| `runtime/TypedArrayController.h` | `TypedArrayController` | Keep the abstract controller methods internal. |
| `../cmake/OptionsJSCOnly.cmake` | `JS_NO_EXPORT` | Export the C API from the Windows DLL. |

## 14-async-context

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSGlobalContextGetAsyncContext`, `JSGlobalContextSetAsyncContext` | Read and write the async context slot of Bun’s fork, which promise reactions, `await` and microtasks capture and put back. The first value that is not `undefined` turns the capture on for the context group. `AsyncLocalStorage` keeps its stores there. |

## 15-v8-error-stacks

Bun formats V8 stacks in its own code, through the `VM::onComputeErrorInfo` hooks of the fork, which the C API cannot reach. This file gives V8's stack form to the errors of the contexts that ask for it: main, preload scripts and Node.js workers. Pages keep JavaScriptCore's form. Error creation does no new work: the form is made when the stack is first read, or at the end of a collection that frees a frame.

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSGlobalContextSetErrorStackPrepare` | Turn on V8's form for a context, with the function that makes the call sites of `Error.prepareStackTrace` from the frame lines. |
| `runtime/JSGlobalObject.h`, `runtime/JSGlobalObject.cpp` | `m_errorStackPrepare`, `visitChildrenImpl` | Keep that function in the global object. |
| `runtime/StackFrame.h`, `runtime/StackFrame.cpp` | `StackFrame::appendV8To` | Write one frame as `    at name (url:line:column)`, with `new` for a constructor and `<anonymous>` for native code. |
| `interpreter/Interpreter.h`, `interpreter/Interpreter.cpp` | `Interpreter::stackTraceAsV8String` | Write the frame lines, each after a newline. |
| `runtime/ErrorInstance.h`, `runtime/ErrorInstance.cpp` | `formatV8ErrorStack`, `computeErrorInfo`, `materializeErrorInfoIfNeeded` | Make the frame lines for such a global, and add the `name: message` line, or call `Error.prepareStackTrace` through the context's function when it is a function. The error is marked as materialized first, so `Error.prepareStackTrace` reads no stack, as in V8. |
| `runtime/ErrorConstructor.cpp` | `errorConstructorCaptureStackTrace` | Make the V8 stack at once, with `Error.prepareStackTrace` if set. |
| `runtime/Error.cpp` | `addErrorInfo` | Drop an exception of `Error.prepareStackTrace` when a parse error gets its stack, as for a host formatter. |

## 16-global-prototype

A page global object must have the named properties of the window on its prototype chain, as in browsers. JavaScriptCore makes the prototype of a global object immutable, and `JSGlobalObject::resetPrototype` is not exported.

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp`, `API/JSContextRefPrivate.h` | `JSGlobalContextSetGlobalPrototype` | Set the prototype of the global object before a script keeps `globalThis`. The function also makes a new `globalThis` proxy. |

## 17-scavenger-sleep

Off macOS, the libpas scavenger stops the allocators of an idle thread only if the cache of that thread has a thread handle of WTF. The cache takes the handle when it is made. The JavaScript thread of omapp is a Rust thread: its cache is made by its first allocation, before WTF knows the thread, so the handle stays empty. Then the scavenger never ends its work and wakes 10 times a second for as long as the app runs.

| File | Place | Reason |
|---|---|---|
| `../bmalloc/libpas/src/libpas/pas_thread_local_cache.c` | `pas_thread_local_cache_stop_local_allocators_if_necessary` | The thread that owns the cache takes its handle here when it has none. After that the scavenger can stop the allocators, sleep and end its thread, so an idle app has no wakeups. |

## 17-windows-forward-headers

The build makes the forwarding headers as symlinks. A symlink on Windows needs an administrator or the developer mode.

| File | Place | Reason |
|---|---|---|
| `../cmake/WebKitMacros.cmake` | `WEBKIT_SYMLINK_FILES` | Test one time if the build can make a symlink. If it cannot, write a header that includes the real one. A copy or a hard link is a second file for `#pragma once`. Other files are copied. |

## 18-windows-system-icu

On Windows the library uses the ICU of Windows 11, which is older than the ICU headers of the build.

| File | Place | Reason |
|---|---|---|
| `runtime/IntlDateTimeFormat.cpp` | `formattedValueFromDateRange` | The ICU of Windows has no `udtitvfmt_formatCalendarToResult`. Use `udtitvfmt_formatToResult`, so a range before 1582 is in the Julian calendar. |
| `runtime/IntlObject.cpp` | `toPrimaryIanaTimeZoneIdentifier` | No `ucal_getIanaTimeZoneID` on Windows, as on macOS. |
| `runtime/IntlPluralRules.cpp` | `selectRange` | The ICU of Windows has no `uplrules_selectForRange`. A range takes the category of its end, as in most languages. |

## 19-red-black-tree-links

The links of a tree node are checked pointers. A watchdog timer of the run loop that another thread deletes after it fired, and after its neighbor in the tree was deleted, ended the process.

| File | Place | Reason |
|---|---|---|
| `../WTF/wtf/RedBlackTree.h` | `RedBlackTree::remove` | Reset the links of the node that leaves the tree. |

## 20-plain-json

| File | Place | Reason |
|---|---|---|
| `API/JSContextRef.cpp` | `omappPlainJSON`, `JSGlobalContextCreateInGroup` | Write plain clone data as JSON from direct property slots and dense array elements. Return `undefined` without running user code when the clone needs the graph codec. The runtime saves the function and removes it from the global object at startup. |

## 21-graph-clone

| File | Place | Reason |
|---|---|---|
| `runtime/CloneSerializerBase.h` | `dumpIfTerminal`, `writeObjectReferenceIfDupe` | Let a serializer reject values before reading properties and count references as it writes them. |
| `API/JSContextRef.cpp` | `omappGraph`, `omappReadGraph`, `JSGlobalContextCreateInGroup` | Use native binary data for Maps, Sets and graphs with many repeated references. Stop early on other graphs and fall back without calling getters. Decode only the current format and supported tags. The runtime removes both functions from the global object at startup. |
