// The crate has the name of its file, libOmaDevtools.
#![allow(non_snake_case)]

mod hud;
mod mcp;

// Update this ABI version with `mcp::Host`, `hud::Item` or function signatures, and match the runtime.
const ABI: u32 = 6;

#[unsafe(no_mangle)]
pub extern "C" fn omapp_devtools_abi() -> u32 {
  ABI
}
