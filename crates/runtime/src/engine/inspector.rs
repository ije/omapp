use super::LightJs;
use anyhow::{Result, bail};

pub(crate) fn debugging() -> bool {
  tracing()
}
pub(crate) fn tracing() -> bool {
  static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
  *ON.get_or_init(|| std::env::var_os("LJSTRACE").is_some())
}
pub(crate) fn paused(api: &LightJs) -> i32 {
  let (mut frames, mut sources) = (std::ptr::null(), std::ptr::null());
  let name = |text: *const std::ffi::c_char| match text.is_null() {
    true => String::new(),
    false => unsafe { std::ffi::CStr::from_ptr(text) }
      .to_string_lossy()
      .into_owned(),
  };
  unsafe {
    let count = lightjs::ljs_sources(api.root(), &mut sources);
    let sources = std::slice::from_raw_parts(sources, count);
    let count = lightjs::ljs_frames(api.root(), &mut frames);
    let frames = std::slice::from_raw_parts(frames, count);
    eprintln!("THROW");
    for frame in frames.iter().take(6) {
      let source = &sources[frame.source as usize];
      let text = std::slice::from_raw_parts(source.text.cast::<u8>(), source.length);
      let line = text
        .split(|&byte| byte == b'\n')
        .nth((frame.line as usize).saturating_sub(1))
        .unwrap_or_default();
      let at = (frame.column as usize).saturating_sub(1).min(line.len());
      eprintln!(
        "  {} {}:{}:{} {}",
        name(frame.function),
        name(source.name),
        frame.line,
        frame.column,
        String::from_utf8_lossy(&line[at..line.len().min(at + 160)])
      );
    }
  }
  lightjs::STEP_NONE
}
pub(crate) fn connect(_: usize) -> Result<()> {
  bail!("no inspector")
}
pub(crate) fn dispatch(_: usize, _: &str) -> Result<()> {
  bail!("no inspector")
}
pub(crate) fn disconnect(_: usize) {}

pub(crate) type PauseHandler = unsafe extern "C" fn(usize, *mut bool);
pub(crate) fn set_pause_handler(_: PauseHandler) {}
pub(crate) fn messages() -> Vec<(usize, String)> {
  Vec::new()
}
