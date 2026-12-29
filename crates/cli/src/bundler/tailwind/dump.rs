use super::{Compiled, Config, Scan, compile, css, statements, uncomment, value::escape};

// Writes what `scripts/tailwind-diff.mjs` compares with the real Tailwind to the file `TW_OUT`: the rules of each
// class of the file `TW_LIST`, in the order of the stylesheet, and the CSS of the stylesheet `TW_CSS` with all the
// classes.
#[test]
#[ignore]
fn dump() {
  let read = |name: &str| std::fs::read_to_string(std::env::var(name).unwrap()).unwrap();
  let (list, author) = (read("TW_LIST"), read("TW_CSS"));
  let source = uncomment(&author);
  let config = Config::new(&statements(&source), true).unwrap();
  let start = std::time::Instant::now();
  let mut parts: Vec<_> = list
    .lines()
    .filter_map(|class| config.compile(class, &escape(class), config.important))
    .flat_map(Compiled::parts)
    .collect();
  println!("{} rules in {:?}", parts.len(), start.elapsed());
  parts.sort_by(|a, b| a.0.cmp(&b.0));
  let classes: Vec<_> = parts
    .iter()
    .map(|(sort, rules)| [sort.name.clone(), css(rules)])
    .collect();
  let scan = std::rc::Rc::new(Scan {
    classes: list.lines().map(Box::from).collect(),
    vars: Vec::new(),
  });
  let page = compile(&author, true, |_| scan).unwrap().unwrap();
  let out = serde_json::json!({ "classes": classes, "css": page });
  std::fs::write(std::env::var("TW_OUT").unwrap(), out.to_string()).unwrap();
}
