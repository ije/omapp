#include "config.h"
#include "JSCInlines.h"
#include "JSTypedArrays.h"
#include "TypedArrayInlines.h"
#include "shell/StructuredClone.cpp"

using namespace JSC;

// Only one echo is in flight. The worker queue carries the notification.
static Lock messageLock;
static RefPtr<JSCShell::Message> pendingMessage;

JSC_DEFINE_HOST_FUNCTION(benchSend, (JSGlobalObject* global, CallFrame* frame))
{
  auto scope = DECLARE_THROW_SCOPE(global->vm());
  auto message = JSCShell::serializeMessage(global, frame->argument(0), frame->argument(1), "benchSend"_s);
  RETURN_IF_EXCEPTION(scope, { });
  Locker locker { messageLock };
  if (pendingMessage)
    return throwVMTypeError(global, scope, "Only one message can be in flight"_s);
  pendingMessage = WTF::move(message);
  return JSValue::encode(jsNumber(pendingMessage->data().size()));
}

static EncodedJSValue decodeClone(JSGlobalObject* global, std::span<const uint8_t> bytes, CloneDeserializationSideChannels channels)
{
  auto scope = DECLARE_THROW_SCOPE(global->vm());
  auto result = JSCShell::JSCCloneDeserializer::deserialize(global, bytes, channels);
  RETURN_IF_EXCEPTION(scope, { });
  if (result.code != SerializationReturnCode::SuccessfullyCompleted)
    return JSCShell::throwSerializationError(global, scope, result.code);
  return JSValue::encode(result.value);
}

JSC_DEFINE_HOST_FUNCTION(benchDecode, (JSGlobalObject* global, CallFrame* frame))
{
  auto scope = DECLARE_THROW_SCOPE(global->vm());
  if (!frame->argumentCount()) {
    RefPtr<JSCShell::Message> message;
    {
      Locker locker { messageLock };
      message = WTF::move(pendingMessage);
    }
    if (!message)
      return throwVMTypeError(global, scope, "No pending message"_s);
    RELEASE_AND_RETURN(scope, decodeClone(global, message->data(), message->sideChannels()));
  }
  auto* bytes = dynamicDowncast<JSUint8Array>(frame->argument(0));
  if (!bytes || bytes->isShared() || bytes->isDetached())
    return throwVMTypeError(global, scope, "Expected clone bytes"_s);
  RELEASE_AND_RETURN(scope, decodeClone(global, bytes->typedSpan(), { }));
}

JSC_DEFINE_HOST_FUNCTION(benchEncode, (JSGlobalObject* global, CallFrame* frame))
{
  VM& vm = global->vm();
  auto scope = DECLARE_THROW_SCOPE(vm);
  auto message = JSCShell::serializeMessage(global, frame->argument(0), jsUndefined(), "benchEncode"_s);
  RETURN_IF_EXCEPTION(scope, { });
  auto channels = message->sideChannels();
  if (frame->argument(1).isTrue())
    RELEASE_AND_RETURN(scope, decodeClone(global, message->data(), channels));
  if (!channels.sharedBuffers->isEmpty()
#if ENABLE(WEBASSEMBLY)
      || !channels.wasmModules->isEmpty() || !channels.wasmMemoryHandles->isEmpty()
#endif
  )
    return throwVMTypeError(global, scope, "Expected a self-contained clone"_s);
  auto bytes = Uint8Array::tryCreate(message->data());
  if (!bytes)
    return throwVMError(global, scope, createOutOfMemoryError(global));
  auto* array = JSUint8Array::create(vm, global->typedArrayStructure(TypeUint8, false), bytes.releaseNonNull());
  RETURN_IF_EXCEPTION(scope, { });
  return JSValue::encode(array);
}

void installCloneBench(JSGlobalObject* global)
{
  VM& vm = global->vm();
  auto plain = global->getDirect(vm, Identifier::fromString(vm, "__omappPlainJSON"_s));
  if (plain)
    global->putDirect(vm, Identifier::fromString(vm, "benchPlainJSON"_s), plain);
  auto graph = Identifier::fromString(vm, "__omappGraph"_s);
  auto readGraph = Identifier::fromString(vm, "__omappReadGraph"_s);
  if (getenv("OMAPP_BENCH_NO_GRAPH")) {
    global->putDirect(vm, graph, jsUndefined());
    global->putDirect(vm, readGraph, jsUndefined());
  } else if (auto encode = global->getDirect(vm, graph)) {
    global->putDirect(vm, Identifier::fromString(vm, "benchGraph"_s), encode);
    global->putDirect(vm, Identifier::fromString(vm, "benchReadGraph"_s), global->getDirect(vm, readGraph));
  }
  auto add = [&](ASCIILiteral name, NativeFunction function) {
    global->putDirectNativeFunction(vm, global, Identifier::fromString(vm, name), 1, function,
      ImplementationVisibility::Public, NoIntrinsic, static_cast<unsigned>(PropertyAttribute::DontEnum));
  };
  add("benchSend"_s, benchSend);
  add("benchEncode"_s, benchEncode);
  add("benchDecode"_s, benchDecode);
}
