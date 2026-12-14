mod app {
  mod backend;
}

mod node {
  mod child_process;
  mod ffi;
  mod napi;
  mod sqlite;
}

mod page {
  mod compatibility;
  #[path = "dom/main.rs"]
  mod dom;
  mod editor;
  mod regressions;
}

mod web {
  mod images;
  mod media;
  mod serve;
  mod terminal;
  mod webgpu;
}
