use crate::engine::{LightJs, Ptr};
use std::{cell::RefCell, rc::Rc};
pub(crate) struct Root;
impl Root {
  pub(crate) fn new(_: Rc<LightJs>, _: Ptr, _: &Rc<RefCell<crate::render::Store>>) -> Rc<Self> {
    Rc::new(Self)
  }
  pub(crate) fn sweep(&self) {}
  pub(crate) fn drain(&self) {}
  pub(crate) fn close(&self) {}
  pub(crate) fn pending(&self) -> bool {
    false
  }
}
pub(crate) fn load(_: &Rc<LightJs>, _: Ptr, _: &[Ptr]) -> anyhow::Result<Ptr> {
  anyhow::bail!("no napi")
}
