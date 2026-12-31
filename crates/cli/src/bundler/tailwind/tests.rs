use super::{Scan, compile, scan::extract};
use omapp_runtime::{
  css::value::{color::color, length},
  dom::Document,
};
use std::{fmt::Write, rc::Rc};

type Style = bbtree::unsync::BBTreeMap<String, String>;

// The classes and the variables in a text, as the bundler finds them in the source files.
fn scan(text: &str) -> Rc<Scan> {
  let mut scan = Scan::default();
  extract(text, &mut |word, var| match var {
    true => scan.vars.push(word.into()),
    false => scan.classes.push(word.into()),
  });
  Rc::new(scan)
}

// Liquid Glass is for macOS apps.
const GLASS: bool = cfg!(target_os = "macos");

// The CSS that Tailwind makes for a stylesheet in a project whose source files hold `text`.
fn css(author: &str, text: &str) -> String {
  (compile(author, GLASS, |_| scan(text)).unwrap()).unwrap_or_else(|| author.to_owned())
}

// The mistakes that Tailwind reports for a stylesheet.
fn errors(author: &str, text: &str) -> Vec<String> {
  match compile(author, GLASS, |_| scan(text)) {
    Ok(_) => Vec::new(),
    Err(errors) => errors.lines().map(str::to_owned).collect(),
  }
}

// Styles a page like the bundler: Tailwind compiles each `<style>` with the classes of the page.
fn computed(source: &str) -> (Document, Vec<Style>) {
  let mut page = String::new();
  let mut rest = source;
  while let Some(start) = rest.find("<style>") {
    let end = rest[start..]
      .find("</style>")
      .map_or(rest.len(), |end| start + end);
    page.push_str(&rest[..start + 7]);
    page.push_str(&css(&rest[start + 7..end], source));
    rest = &rest[end..];
  }
  page.push_str(rest);
  let doc = Document::parse(&page);
  let styles = omapp_runtime::style::styles(&doc, 800., 600.);
  (doc, styles)
}

fn id(doc: &Document, selector: &str) -> usize {
  (0..doc.nodes.len())
    .find(|&id| omapp_runtime::dom::matches(doc, id, selector))
    .unwrap()
}

fn px(value: &str) -> f32 {
  length(value, 0., 16., 800., 600.)
}

// The rules of each class, as Tailwind writes them for a stylesheet with the theme, the utilities and `author`.
fn generated(author: &str, classes: &[&str]) -> Vec<String> {
  let source = format!("@import 'tailwindcss/theme';@import 'tailwindcss/utilities';{author}");
  let source = super::uncomment(&source);
  let config = super::Config::new(&super::statements(&source), GLASS).unwrap();
  classes
    .iter()
    .map(|class| {
      config
        .compile(class, &super::value::escape(class), false)
        .map(|compiled| {
          // Like Tailwind, rules in a row with the same selector are one.
          let mut rules: Vec<super::Nested> = Vec::new();
          for rule in compiled.parts().flat_map(|(_, rules)| rules) {
            match rules.last_mut() {
              Some(last) if last.0 == rule.0 && last.1 == rule.1 => {
                last
                  .2
                  .retain(|(key, _)| rule.2.iter().all(|(name, _)| name != key));
                last.2.extend(rule.2);
              }
              _ => rules.push(rule),
            }
          }
          super::css(&rules)
        })
        .unwrap_or_default()
    })
    .collect()
}

fn assert_generated(author: &str, expected: &[(&str, impl AsRef<str>)]) {
  let classes: Vec<_> = expected.iter().map(|(class, _)| *class).collect();
  for ((class, css), actual) in expected.iter().zip(generated(author, &classes)) {
    assert_eq!(actual, css.as_ref(), "{class}");
  }
}

// Prints the CSS of the stylesheet in the file `TW_CSS` for the source text in the file `TW_TEXT`.
#[test]
#[ignore]
fn print() {
  let read = |name: &str| std::fs::read_to_string(std::env::var(name).unwrap()).unwrap();
  println!("{}", css(&read("TW_CSS"), &read("TW_TEXT")));
}

#[test]
fn stylesheets_compile_with_the_classes_of_the_sources() {
  let out = css(
    "@import 'tailwindcss/theme' layer(theme);@import 'tailwindcss/utilities' layer(utilities);\
     .a{@apply p-2 hover:m-1}",
    "<p class='flex md:p-4 hover:underline w-[10px] bg-(--x) nope'>",
  );
  assert_eq!(
    out,
    "@layer properties;@layer theme,base,components,utilities;\
     @layer theme{:root,:host{--spacing:0.25rem;}}@layer utilities{.flex{display:flex;}\
     .w-\\[10px\\]{width:10px;}.bg-\\(--x\\){background-color:var(--x);}\
     @media (hover: hover){.hover\\:underline:hover{text-decoration-line:underline;}}\
     @media (width >= 48rem){.md\\:p-4{padding:calc(var(--spacing) * 4);}}}\
     .a{padding:calc(var(--spacing) * 2);@media (hover: hover){&:hover{margin:var(--spacing);}}}"
  );
  let (doc, styles) = computed(
    "<style>@import 'tailwindcss';.a{@apply p-2 hover:m-1}</style><p class='flex text-red-500 a'>x</p>",
  );
  let p = &styles[id(&doc, "p")];
  assert_eq!(p["display"], "flex");
  assert_eq!(px(&p["padding-left"]), 8.);
  assert_eq!(p["color"], "oklch(63.7% 0.237 25.331)");
  assert_eq!(
    errors("@import 'tailwindcss';.a{@apply nope}", ""),
    ["Cannot apply unknown utility class `nope`"]
  );
  // A stylesheet without Tailwind stays as it is.
  assert_eq!(css(".a{@apply nope}", ""), ".a{@apply nope}");
}

fn glass_css(selector: &str, color: &str, media: Option<&str>) -> String {
  let mut rules = vec![format!("{selector}{{-macos-glass-tint-color:{color};}}")];
  if GLASS {
    rules.extend([
      format!(":where({selector}){{appearance:none;background-color:transparent;border:0;}}"),
      format!(":where({selector}:not(.bg-glass-clear)){{-macos-glass:regular;}}"),
    ]);
  }
  rules
    .into_iter()
    .map(|rule| match media {
      Some(media) => format!("@media {media}{{{rule}}}"),
      None => rule,
    })
    .collect()
}

#[test]
fn custom_utility_bodies_with_strings_and_unicode_do_not_panic() {
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';
        @utility tab-* { font-family: \")\" --value( \"(\" ) é; tab-size: --value(integer); }
        @utility open-* { content: --value(; }</style>
        <body><p class='tab-7 open-1'>a</p></body></html>",
  );
  let p = &styles[id(&doc, "p")];
  assert_eq!(&p["tab-size"], "7");
  assert_eq!(
    p.get("font-family").map(|f| f.contains("--value")),
    Some(false)
  );
}

#[test]
fn apply_mistakes_and_limits_are_errors() {
  let errors = |css: &str, classes: &str| errors(&format!("@import 'tailwindcss';{css}"), classes);
  assert_eq!(
    errors(".a { @apply p-2 nope; }", "p-2"),
    ["Cannot apply unknown utility class `nope`"]
  );
  assert_eq!(
    errors("@utility u { @apply m-1 zz; }", "u"),
    ["Cannot apply unknown utility class `zz`"]
  );
  assert_eq!(
    errors("@utility c { color: red; @apply c; }", "c"),
    ["You cannot `@apply` the `c` utility here because it creates a circular dependency."]
  );
  // A scanned word past the limits is skipped, because it is often not a class.
  let deep = "hover:".repeat(17) + "p-2";
  assert!(errors("", &deep).is_empty());
  assert!(!css("@import 'tailwindcss';", &deep).contains(":hover"));
  assert_eq!(
    errors(&format!(".a {{ @apply {deep}; }}"), ""),
    [format!(
      "Tailwind `@apply {deep}` is ignored: its CSS is past the size limits."
    )]
  );
  let parts: String = (0..70)
    .map(|i| format!("@utility v{i} {{ --v: {}; }}", "x".repeat(1000)))
    .collect();
  let names: Vec<_> = (0..70).map(|i| format!("v{i}")).collect();
  let big = format!("{parts} @utility big {{ @apply {}; }}", names.join(" "));
  assert!(errors(&big, "big").is_empty());
  assert!(!css(&format!("@import 'tailwindcss';{big}"), "big").contains(".big{"));
  assert_eq!(
    errors(&format!("{big} .a {{ @apply big; }}"), ""),
    ["Tailwind `@apply big` is ignored: its CSS is past the size limits."]
  );
  assert!(errors(".a { @apply p-2 hover:m-1; }", "p-2 m-1 hover:p-3").is_empty());
}

#[test]
fn hostile_candidates_never_panic() {
  let parts = [
    "w-",
    "[",
    "]",
    "(",
    ")",
    "-",
    "/",
    "!",
    ":",
    "_",
    "\\",
    "é",
    "→",
    "😀",
    "calc(",
    "var(--",
    "--value(",
    "--spacing(",
    "theme(",
    "%",
    ".",
    "#",
    "*",
    "&",
    "@",
    ">",
    "\"",
    "'",
    ",",
    "=",
    "0",
    "1.5",
    "px",
    "group-",
    "peer-",
    "not-",
    "has-",
    "in-",
    "data-",
    "aria-",
    "supports-",
    "min-",
    "max-",
    "nth-",
    "@min-",
    "text-",
    "bg-",
    "shadow-",
    "ring-",
    "content-",
    "font-",
    "mask-",
    "from-",
    "*:",
    "**:",
    "[&",
    "{",
    "}",
    ";",
    "/*",
    "@slot",
    " ",
  ];
  let author = "@utility tab-* { tab-size: --value(integer, [*]); font: --modifier(--text-*); }
        @custom-variant hocus { &:hover { @slot; } &:focus { @slot; } }";
  let heads = [
    "",
    "hover:",
    "not-",
    "has-[",
    "[&_",
    "data-[",
    "supports-[",
    "*:",
    "@sm:",
    "group-",
    "w-[",
    "bg-[",
    "[color:",
    "content-[",
    "p-(",
    "tab-[",
    "text-[",
    "shadow-[",
    "from-[",
    "font-[",
    "grid-cols-[",
    "bg-red-500/[",
    "[--x:",
  ];
  let tails = ["]", ")", "]/50", "]:p-1", "", ")]", "]]", "]:flex"];
  let mut seed: u64 = 7;
  let mut next = |count: usize| {
    seed = seed
      .wrapping_mul(6364136223846793005)
      .wrapping_add(1442695040888963407);
    (seed >> 33) as usize % count
  };
  let mut classes = Vec::new();
  for _ in 0..4000 {
    let mut class = String::from(heads[next(heads.len())]);
    class.push_str(heads[next(heads.len())]);
    for _ in 0..next(6) {
      class.push_str(parts[next(parts.len())]);
    }
    class.push_str(tails[next(tails.len())]);
    classes.push(class);
  }
  let classes: Vec<_> = classes.iter().map(String::as_str).collect();
  let mut count = 0;
  for css in generated(author, &classes) {
    count += usize::from(!css.is_empty());
    // The engine still reads the rule behind each class.
    let doc = Document::parse(&format!(
      "<style>{css}.sentinel{{color:red}}</style><p class=sentinel></p>"
    ));
    let styles = omapp_runtime::style::styles(&doc, 800., 600.);
    assert_eq!(
      styles[id(&doc, "p")].get("color").map(String::as_str),
      Some("red"),
      "{css}"
    );
  }
  assert!(count > 100);
  let css = css(
    &format!("@import 'tailwindcss';{author}"),
    &format!("{} pl-[29px] text-[rgb(0,0,255)]", classes.join(" ")),
  );
  let mut html = format!("<html><style>{css}</style><body>");
  for class in &classes {
    let _ = write!(
      html,
      "<i class=\"{}\"></i>",
      class
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
    );
  }
  html.push_str("<b class='pl-[29px] text-[rgb(0,0,255)]'></b></body></html>");
  let doc = Document::parse(&html);
  let styles = omapp_runtime::style::styles(&doc, 800., 600.);
  let b = &styles[id(&doc, "b")];
  assert_eq!(px(&b["padding-left"]), 29.);
  assert_eq!(&b["color"], "rgb(0,0,255)");
}

#[test]
fn nested_variants_are_bounded_and_follow_tailwind_rules() {
  let deep = format!("{}hover:flex", "not-".repeat(30000));
  let start = std::time::Instant::now();
  assert_eq!(generated("", &[&deep]), [""]);
  assert!(start.elapsed() < std::time::Duration::from_secs(10));
  let chain = format!("{}flex", "hover:".repeat(30000));
  assert_eq!(generated("", &[&chain]), [""]);
  assert_generated(
    "@custom-variant hocus { &:hover { @slot; } &:focus { @slot; } }",
    &[
      ("not-not-hover:flex", ""),
      ("group-not-hover:flex", ""),
      ("not-before:flex", ""),
      ("not-*:flex", ""),
      ("not-[>svg]:flex", ""),
      ("[>svg]:flex", ""),
      ("not-hocus:flex", ""),
      ("group-md:flex", ""),
      (
        "not-not-focus:flex",
        ".not-not-focus\\:flex:not(:not(:focus)){display:flex;}",
      ),
      (
        "group-hocus:flex",
        ".group-hocus\\:flex:is(:where(.group):hover *){display:flex;}.group-hocus\\:flex:is(:where(.group):focus *){display:flex;}",
      ),
      (
        "peer-not-checked:flex",
        ".peer-not-checked\\:flex:is(:where(.peer):not(:checked) ~ *){display:flex;}",
      ),
    ],
  );
}

#[test]
fn old_start_and_end_fractions_have_no_spaces() {
  // From Tailwind 4.3.5.
  assert_generated(
    "",
    &[
      ("end-1/2", ".end-1\\/2{inset-inline-end:calc(1/2 * 100%);}"),
      (
        "-start-1/3",
        ".-start-1\\/3{inset-inline-start:calc(calc(1/3 * 100%) * -1);}",
      ),
      (
        "inset-s-1/2",
        ".inset-s-1\\/2{inset-inline-start:calc(1 / 2 * 100%);}",
      ),
    ],
  );
}

#[test]
fn core_and_custom_rules_of_a_class_sort_apart() {
  let config = super::Config::new(&super::statements(
    "@import 'tailwindcss/theme';@import 'tailwindcss/utilities';
      @utility delay-* { animation-delay: calc(--value(integer) * 1ms); animation-delay: --value([*]); }",
  ), GLASS)
  .unwrap();
  let mut parts: Vec<_> = ["delay-150", "delay-(--d)", "delay-75"]
    .iter()
    .flat_map(|class| {
      config
        .compile(class, &super::value::escape(class), false)
        .unwrap()
        .parts()
    })
    .collect();
  parts.sort_unstable_by(|a, b| a.0.cmp(&b.0));
  let css: Vec<_> = parts.iter().map(|(_, rules)| super::css(rules)).collect();
  // From Tailwind 4.3.5.
  assert_eq!(
    css,
    [
      ".delay-\\(--d\\){transition-delay:var(--d);}",
      ".delay-75{transition-delay:75ms;}",
      ".delay-150{transition-delay:150ms;}",
      ".delay-\\(--d\\){animation-delay:var(--d);}",
      ".delay-75{animation-delay:calc(75 * 1ms);}",
      ".delay-150{animation-delay:calc(150 * 1ms);}",
    ]
  );
}

#[test]
fn arbitrary_layer_variants_keep_the_layer() {
  // From Tailwind 4.3.5.
  assert_generated(
    "",
    &[
      (
        "[@layer_foo]:p-1",
        "@layer foo{.\\[\\@layer_foo\\]\\:p-1{padding:var(--spacing);}}",
      ),
      (
        "hover:[@layer_foo]:p-3",
        "@media (hover: hover){@layer foo{.hover\\:\\[\\@layer_foo\\]\\:p-3:hover{padding:calc(var(--spacing) * 3);}}}",
      ),
    ],
  );
}

#[test]
fn pseudo_elements_before_combinators_make_no_rule() {
  // From Tailwind 4.3.5.
  let none = [
    "first-line:space-x-1",
    "file:divide-x-reverse",
    "placeholder:space-x-8!",
    "backdrop:*:p-1",
    "first-line:[&_p]:p-1",
    "[&::-webkit-x>p]:p-1",
    "[&:first-line>p]:p-1",
    "[&::part(x)_p]:p-1",
    "first-line:sm:space-x-1",
  ];
  assert_generated("", &none.map(|class| (class, "")));
  assert_generated(
    "@utility x{color:red;& p{color:blue}}",
    &[
      (
        "[&::foo>p]:p-1",
        ".\\[\\&\\:\\:foo\\>p\\]\\:p-1::foo>p{padding:var(--spacing);}",
      ),
      (
        "[:is(&::before)_p]:p-1",
        ":is(.\\[\\:is\\(\\&\\:\\:before\\)_p\\]\\:p-1::before) p{padding:var(--spacing);}",
      ),
      (
        "first-line:x",
        ".first-line\\:x::first-line{color:red;}.first-line\\:x::first-line p{color:blue;}",
      ),
      ("marker:space-x-1", ""),
    ],
  );
}

#[test]
fn invalid_arbitrary_values_stay_out_of_the_sheet() {
  assert_generated(
    "",
    &[
      ("w-[calc(100%-2rem]", ""),
      ("bg-[url(]", ""),
      ("w-[1px}]", ""),
      ("w-[1px{]", ""),
      ("w-[calc(1px{)]", ""),
      ("content-['a]", ""),
      ("w-[1px/*]", ""),
      ("[color:red;padding-left:11px]", ""),
      ("[color:red}]", ""),
      ("[Color:red]", ""),
      ("origin-a;b}c", ""),
      ("[&{}]:p-1", ""),
      ("data-[x]{a]:flex", ""),
      (
        "content-['a;b']",
        ".content-\\[\\'a\\;b\\'\\]{--tw-content:'a;b';content:var(--tw-content);}",
      ),
    ],
  );
  for bad in [
    "w-[calc(100%-2rem]",
    "bg-[url(]",
    "[color:red;padding-left:11px]",
  ] {
    let (doc, styles) = computed(&format!(
      "<html><style>@import 'tailwindcss';</style><body><a class='{bad}'></a><b class='pl-[29px] text-[rgb(0,0,255)] p-4'></b></body></html>"
    ));
    let b = &styles[id(&doc, "b")];
    assert_eq!(px(&b["padding-left"]), 29.);
    assert_eq!(px(&b["padding-top"]), 16.);
    assert_eq!(&b["color"], "rgb(0,0,255)");
    assert_eq!(px(&styles[id(&doc, "a")]["padding-left"]), 0.);
  }
}

#[test]
fn css_variable_shorthand_works_for_values_hints_and_modifiers() {
  assert_generated(
    "",
    &[
      (
        "w-(--sidebar-width)",
        ".w-\\(--sidebar-width\\){width:var(--sidebar-width);}",
      ),
      (
        "max-h-(--radix-dropdown-menu-content-available-height)",
        ".max-h-\\(--radix-dropdown-menu-content-available-height\\){max-height:var(--radix-dropdown-menu-content-available-height);}",
      ),
      (
        "size-(--cell-size)",
        ".size-\\(--cell-size\\){width:var(--cell-size);height:var(--cell-size);}",
      ),
      (
        "bg-(--brand)",
        ".bg-\\(--brand\\){background-color:var(--brand);}",
      ),
      ("z-(--z)", ".z-\\(--z\\){z-index:var(--z);}"),
      (
        "leading-(--x)",
        ".leading-\\(--x\\){--tw-leading:var(--x);line-height:var(--x);}",
      ),
      (
        "text-(length:--x)",
        ".text-\\(length\\:--x\\){font-size:var(--x);}",
      ),
      (
        "bg-(image:--x)",
        ".bg-\\(image\\:--x\\){background-image:var(--x);}",
      ),
      (
        "bg-red-500/(--alpha)",
        ".bg-red-500\\/\\(--alpha\\){background-color:color-mix(in oklab, var(--color-red-500) var(--alpha), transparent);}",
      ),
      (
        "text-sm/(--lh)",
        ".text-sm\\/\\(--lh\\){font-size:var(--text-sm);line-height:var(--lh);}",
      ),
      (
        "origin-(--x)",
        ".origin-\\(--x\\){transform-origin:var(--x);}",
      ),
      ("w-(--a_b)", ".w-\\(--a_b\\){width:var(--a_b);}"),
      ("w-(x)", ""),
      ("data-(--x):flex", ""),
    ],
  );
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body><div style='--w: 77px; --brand: #123456' class='w-(--w) bg-(--brand)'></div></body></html>",
  );
  let div = &styles[id(&doc, "div")];
  assert_eq!(px(&div["width"]), 77.);
  assert_eq!(&div["background-color"], "#123456");
}

#[test]
fn utilities_of_many_properties_sort_like_tailwind() {
  // The order of `getClassOrder` in Tailwind 4.3.4.
  let expected = "pointer-events-none sr-only absolute inset-0 top-0 z-10 order-1 col-span-2 container m-1 mx-auto \
    mt-2 line-clamp-2 flex grid aspect-square size-4 h-4 w-4 max-w-sm min-w-0 flex-1 shrink-0 translate-x-1 scale-95 \
    rotate-45 cursor-pointer resize snap-x scroll-mt-2 list-disc appearance-none columns-2 break-inside-avoid \
    items-center justify-between gap-2 space-y-2 divide-x truncate overflow-hidden rounded rounded-t-lg border \
    border-t-2 bg-red-500 bg-linear-to-r from-red-500 fill-current object-cover p-2 px-4 py-2 text-center \
    align-middle font-mono text-sm leading-6 font-bold tracking-wide whitespace-nowrap uppercase italic \
    tabular-nums underline decoration-2 antialiased opacity-50 mix-blend-multiply shadow shadow-lg ring-2 \
    inset-shadow-sm ring-offset-2 outline-2 blur-sm drop-shadow filter backdrop-blur-sm transition delay-100 \
    duration-200 ease-in will-change-transform content-none outline-none select-none group-hover:underline \
    peer-checked:flex placeholder:text-gray-400 first:mt-0 hover:bg-red-600 focus:ring-2 motion-safe:transition \
    max-md:hidden sm:p-4 md:flex lg:grid-cols-3 dark:bg-black print:hidden";
  let expected: Vec<_> = expected.split_ascii_whitespace().collect();
  let config = super::Config::new(&super::statements("@import 'tailwindcss';"), GLASS).unwrap();
  let mut seed = 3u64;
  let mut sorts: Vec<_> = (expected.iter().rev())
    .map(|class| {
      config
        .compile(class, &super::value::escape(class), false)
        .unwrap()
        .sort
    })
    .collect();
  for index in (1..sorts.len()).rev() {
    seed = seed
      .wrapping_mul(6364136223846793005)
      .wrapping_add(1442695040888963407);
    sorts.swap(index, (seed >> 33) as usize % (index + 1));
  }
  sorts.sort();
  assert_eq!(
    sorts
      .iter()
      .map(|sort| sort.name.as_str())
      .collect::<Vec<_>>(),
    expected
  );
}

#[test]
fn utilities_and_variants_sort_like_tailwind() {
  let config = super::Config::new(
    &super::statements("@import 'tailwindcss/theme';@import 'tailwindcss/utilities';"),
    GLASS,
  )
  .unwrap();
  for chain in [
    "z-9 z-10",
    "p-2 p-10",
    "text-red-50 text-red-100",
    "opacity-50 opacity-100",
    "m-[9.5px] m-[9px] m-[010px] m-[10px]",
    "data-a:p-1 data-c:p-1 data-[a]:p-1 data-[b]:p-1",
    "aria-checked:p-1 aria-[sort=ascending]:p-1",
    "supports-grid:p-1 supports-[display:flex]:p-1",
    "nth-10:p-1 nth-3:p-1 nth-[2n]:p-1",
    "max-[1100px]:p-1 max-[900px]:p-1 max-lg:p-1 max-md:p-1",
    "min-[300px]:p-1 min-[2000px]:p-1 sm:p-1 md:p-1",
    "@max-[300px]:p-1 @max-md:p-1 @[300px]:p-1 @md:p-1",
    "has-[.a]:p-1 has-[img]:p-1 has-[+p]:p-1 has-[>p]:p-1",
    "group-hover:p-1 group-hover/a:p-1 group-hover/b:p-1",
  ] {
    let sorts: Vec<_> = chain
      .split(' ')
      .map(|class| {
        config
          .compile(class, &super::value::escape(class), false)
          .unwrap()
          .sort
      })
      .collect();
    assert!(sorts.is_sorted_by(|a, b| a < b), "{chain}");
  }
}

#[test]
fn relative_and_descendant_variants_match() {
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss';</style><body>
        <button class='has-[>svg]:px-3 [&>svg]:size-4 *:p-1 **:m-2 [&_i]:inline'><svg></svg><span><i></i></span></button>
        <a class='has-[>svg]:px-3'><span></span></a>
        </body></html>",
  );
  let button = &styles[id(&doc, "button")];
  assert_eq!(px(&button["padding-left"]), 12.);
  assert_eq!(
    styles[id(&doc, "a")]
      .get("padding-left")
      .map(|left| px(left)),
    Some(0.)
  );
  let svg = &styles[id(&doc, "svg")];
  assert_eq!(px(&svg["width"]), 16.);
  assert_eq!(px(&svg["padding-top"]), 4.);
  let i = &styles[id(&doc, "i")];
  assert_eq!(px(&i["margin-top"]), 8.);
  assert_eq!(&i["display"], "inline");
}

#[test]
fn default_utilities_match_tailwind() {
  assert_generated(
    "",
    &[
      ("p-0", ".p-0{padding:0px;}"),
      ("m-1", ".m-1{margin:var(--spacing);}"),
      ("-m-px", ".-m-px{margin:-1px;}"),
      ("-w-4", ""),
      ("-opacity-50", ""),
      (
        "bg-linear-to-r/oklch",
        ".bg-linear-to-r\\/oklch{--tw-gradient-position:to right;}@supports (background-image: linear-gradient(in lab, red, red)){.bg-linear-to-r\\/oklch{--tw-gradient-position:to right in oklch;}}.bg-linear-to-r\\/oklch{background-image:linear-gradient(var(--tw-gradient-stops));}",
      ),
      (
        "bg-gradient-to-b",
        ".bg-gradient-to-b{--tw-gradient-position:to bottom in oklab;background-image:linear-gradient(var(--tw-gradient-stops));}",
      ),
      (
        "from-red-500/50",
        ".from-red-500\\/50{--tw-gradient-from:color-mix(in oklab, var(--color-red-500) 50%, transparent);--tw-gradient-stops:var(--tw-gradient-via-stops, var(--tw-gradient-position), var(--tw-gradient-from) var(--tw-gradient-from-position), var(--tw-gradient-to) var(--tw-gradient-to-position));}",
      ),
      ("via-10%", ".via-10\\%{--tw-gradient-via-position:10%;}"),
      (
        "bg-conic-90",
        ".bg-conic-90{--tw-gradient-position:from 90deg in oklab;background-image:conic-gradient(var(--tw-gradient-stops));}",
      ),
      (
        "divide-y-2",
        ":where(.divide-y-2 > :not(:last-child)){--tw-divide-y-reverse:0;border-bottom-style:var(--tw-border-style);border-top-style:var(--tw-border-style);border-top-width:calc(2px * var(--tw-divide-y-reverse));border-bottom-width:calc(2px * calc(1 - var(--tw-divide-y-reverse)));}",
      ),
      (
        "space-x-reverse",
        ":where(.space-x-reverse > :not(:last-child)){--tw-space-x-reverse:1;}",
      ),
      (
        "container",
        ".container{width:100%;}@media (width >= 40rem){.container{max-width:40rem;}}@media (width >= 48rem){.container{max-width:48rem;}}@media (width >= 64rem){.container{max-width:64rem;}}@media (width >= 80rem){.container{max-width:80rem;}}@media (width >= 96rem){.container{max-width:96rem;}}",
      ),
      (
        "auto-rows-fr",
        ".auto-rows-fr{grid-auto-rows:minmax(0, 1fr);}",
      ),
      (
        "drop-shadow-md",
        ".drop-shadow-md{--tw-drop-shadow-size:drop-shadow(0 3px 3px var(--tw-drop-shadow-color, rgb(0 0 0 / 0.12)));--tw-drop-shadow:drop-shadow(var(--drop-shadow-md));filter:var(--tw-blur,) var(--tw-brightness,) var(--tw-contrast,) var(--tw-grayscale,) var(--tw-hue-rotate,) var(--tw-invert,) var(--tw-saturate,) var(--tw-sepia,) var(--tw-drop-shadow,);}",
      ),
      (
        "inset-ring-2",
        ".inset-ring-2{--tw-inset-ring-shadow:inset 0 0 0 2px var(--tw-inset-ring-color, currentcolor);box-shadow:var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow);}",
      ),
      (
        "shadow-lg/50",
        ".shadow-lg\\/50{--tw-shadow-alpha:50%;--tw-shadow:0 10px 15px -3px var(--tw-shadow-color, oklab(from rgb(0 0 0 / 0.1) l a b / 50%)), 0 4px 6px -4px var(--tw-shadow-color, oklab(from rgb(0 0 0 / 0.1) l a b / 50%));box-shadow:var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow);}",
      ),
      (
        "shadow-black/10",
        ".shadow-black\\/10{--tw-shadow-color:color-mix(in oklab, color-mix(in oklab, var(--color-black) 10%, transparent) var(--tw-shadow-alpha), transparent);}",
      ),
      (
        "-skew-x-6",
        ".-skew-x-6{--tw-skew-x:skewX(calc(6deg * -1));transform:var(--tw-rotate-x,) var(--tw-rotate-y,) var(--tw-rotate-z,) var(--tw-skew-x,) var(--tw-skew-y,);}",
      ),
      (
        "transform-gpu",
        ".transform-gpu{transform:translateZ(0) var(--tw-rotate-x,) var(--tw-rotate-y,) var(--tw-rotate-z,) var(--tw-skew-x,) var(--tw-skew-y,);}",
      ),
      (
        "perspective-origin-top-left",
        ".perspective-origin-top-left{perspective-origin:0 0;}",
      ),
      (
        "mix-blend-multiply",
        ".mix-blend-multiply{mix-blend-mode:multiply;}",
      ),
      (
        "mask-b-from-50%",
        ".mask-b-from-50\\%{mask-image:var(--tw-mask-linear), var(--tw-mask-radial), var(--tw-mask-conic);mask-composite:intersect;--tw-mask-linear:var(--tw-mask-left), var(--tw-mask-right), var(--tw-mask-bottom), var(--tw-mask-top);--tw-mask-bottom:linear-gradient(to bottom, var(--tw-mask-bottom-from-color) var(--tw-mask-bottom-from-position), var(--tw-mask-bottom-to-color) var(--tw-mask-bottom-to-position));--tw-mask-bottom-from-position:50%;}",
      ),
      (
        "text-shadow-sm",
        ".text-shadow-sm{text-shadow:0px 1px 0px var(--tw-text-shadow-color, rgb(0 0 0 / 0.075)), 0px 1px 1px var(--tw-text-shadow-color, rgb(0 0 0 / 0.075)), 0px 2px 2px var(--tw-text-shadow-color, rgb(0 0 0 / 0.075));}",
      ),
      ("scheme-dark", ".scheme-dark{color-scheme:dark;}"),
      (
        "snap-x",
        ".snap-x{scroll-snap-type:x var(--tw-scroll-snap-strictness);}",
      ),
      (
        "touch-pan-y",
        ".touch-pan-y{--tw-pan-y:pan-y;touch-action:var(--tw-pan-x,) var(--tw-pan-y,) var(--tw-pinch-zoom,);}",
      ),
      ("bg-top-left", ".bg-top-left{background-position:left top;}"),
      (
        "object-left-top",
        ".object-left-top{object-position:left top;}",
      ),
      (
        "hyphens-auto",
        ".hyphens-auto{-webkit-hyphens:auto;hyphens:auto;}",
      ),
      (
        "font-stretch-condensed",
        ".font-stretch-condensed{font-stretch:condensed;}",
      ),
      (
        "border-spacing-2",
        ".border-spacing-2{--tw-border-spacing-x:calc(var(--spacing) * 2);--tw-border-spacing-y:calc(var(--spacing) * 2);border-spacing:var(--tw-border-spacing-x) var(--tw-border-spacing-y);}",
      ),
      (
        "box-decoration-clone",
        ".box-decoration-clone{-webkit-box-decoration-break:clone;box-decoration-break:clone;}",
      ),
      ("float-start", ".float-start{float:inline-start;}"),
      ("max-w-prose", ".max-w-prose{max-width:65ch;}"),
      (
        "@sm:flex",
        "@container (width >= 24rem){.\\@sm\\:flex{display:flex;}}",
      ),
      (
        "@max-md/main:hidden",
        "@container main (width < 28rem){.\\@max-md\\/main\\:hidden{display:none;}}",
      ),
      (
        "text-xs/none",
        ".text-xs\\/none{font-size:var(--text-xs);line-height:1;}",
      ),
    ],
  );
  assert_generated(
    "@theme{--text-tiny:10px;--text-tiny--line-height:1.1;--text-tiny--letter-spacing:0.1em;--text-tiny--font-weight:650}",
    &[(
      "text-tiny",
      ".text-tiny{font-size:var(--text-tiny);line-height:var(--tw-leading, var(--text-tiny--line-height));letter-spacing:var(--tw-tracking, var(--text-tiny--letter-spacing));font-weight:var(--tw-font-weight, var(--text-tiny--font-weight));}",
    )],
  );
}

#[test]
fn css_functions_resolve_in_values_and_author_css() {
  assert_generated(
    "",
    &[
      (
        "w-[calc(var(--a)+(--spacing(4)))]",
        ".w-\\[calc\\(var\\(--a\\)\\+\\(--spacing\\(4\\)\\)\\)\\]{width:calc(var(--a) + (calc(var(--spacing) * 4)));}",
      ),
      (
        "min-h-[calc(100svh-theme(spacing.4))]",
        ".min-h-\\[calc\\(100svh-theme\\(spacing\\.4\\)\\)\\]{min-height:calc(100svh - 1rem);}",
      ),
      (
        "[--cell-size:--spacing(8)]",
        ".\\[--cell-size\\:--spacing\\(8\\)\\]{--cell-size:calc(var(--spacing) * 8);}",
      ),
      (
        "bg-[--alpha(var(--color-red-500)/50%)]",
        ".bg-\\[--alpha\\(var\\(--color-red-500\\)\\/50\\%\\)\\]{background-color:color-mix(in oklab, var(--color-red-500) 50%, transparent);}",
      ),
      (
        "bg-[theme(colors.red.500)]",
        ".bg-\\[theme\\(colors\\.red\\.500\\)\\]{background-color:oklch(63.7% 0.237 25.331);}",
      ),
      (
        "bg-[--theme(--color-nope,blue)]",
        ".bg-\\[--theme\\(--color-nope\\,blue\\)\\]{background-color:blue;}",
      ),
    ],
  );
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss';
        p { width: --spacing(4); color: --alpha(#ff0000 / 50%); height: theme(spacing.2); margin-left: --theme(--spacing); }</style>
        <body><p>a</p></body></html>",
  );
  let p = &styles[id(&doc, "p")];
  assert_eq!(px(&p["width"]), 16.);
  assert_eq!(px(&p["height"]), 8.);
  assert_eq!(px(&p["margin-left"]), 4.);
  assert_eq!(&p["color"], "oklab(0.627955 0.224863 0.125846 / 0.5)");
}

#[test]
fn apply_expands_in_nested_at_rules_and_utilities() {
  let author = "@import 'tailwindcss';
        .med { @media (width >= 600px) { @apply pt-7 text-[#ff0000]; } }
        .sup { @supports (display: grid) { @apply pt-6; } }
        .hov { &:hover { @apply pt-8; } }
        @utility btn { @apply px-4 hover:text-[#00ff00]; border-top-width: 3px; }";
  let (doc, styles) = computed(&format!(
    "<html><style>{author}</style>
        <body><p class='med'>a</p><b class='sup'>b</b><i class='hov'>c</i><a class='btn'>d</a></body></html>"
  ));
  let top = |selector| px(&styles[id(&doc, selector)]["padding-top"]);
  assert_eq!(top("p"), 28.);
  assert_eq!(&styles[id(&doc, "p")]["color"], "#ff0000");
  assert_eq!(top("b"), 24.);
  assert_eq!(top("i"), 0.);
  let a = &styles[id(&doc, "a")];
  assert_eq!(px(&a["padding-left"]), 16.);
  assert_eq!(px(&a["border-top-width"]), 3.);
  assert_ne!(a.get("color").map(String::as_str), Some("#00ff00"));
  let css = css(author, "btn");
  for rule in [
    "@media (hover: hover){.btn:hover{color:#00ff00;}}",
    ".hov{&:hover{padding-top:calc(var(--spacing) * 8);}}",
  ] {
    assert!(css.contains(rule), "{rule} in {css}");
  }
}

#[test]
fn block_variants_variant_rules_and_reference() {
  let author = "@import 'tailwindcss';
        @custom-variant hocus { &:hover { @slot; } &:focus { @slot; } }
        @custom-variant theme-dark { &:where(.dark, .dark *) { @media (width >= 1px) { @slot; } } }
        .x { color: #000001; @variant theme-dark { color: #000002; } }
        .y { @variant hocus { color: #000003; } }";
  let (doc, styles) = computed(&format!(
    "<html class='dark'><style>{author}</style>
        <style>@reference 'tailwindcss'; .z {{ @apply pt-2; }}</style>
        <body><p class='x theme-dark:pt-3'>a</p><a class='y hocus:pt-4'>b</a><b class='z'>c</b></body></html>"
  ));
  let p = &styles[id(&doc, "p")];
  assert_eq!(&p["color"], "#000002");
  assert_eq!(px(&p["padding-top"]), 12.);
  assert_eq!(px(&styles[id(&doc, "b")]["padding-top"]), 8.);
  let css = css(author, "hocus:pt-4");
  for rule in [
    ".hocus\\:pt-4:hover{padding-top:calc(var(--spacing) * 4);}.hocus\\:pt-4:focus{padding-top:calc(var(--spacing) * 4);}",
    ".y{&:hover{ color: #000003; }&:focus{ color: #000003; }}",
  ] {
    assert!(css.contains(rule), "{rule} in {css}");
  }
  let (doc, styles) = computed(
    "<html><style>@reference 'tailwindcss'; .z { @apply pt-2; }</style><body><b class='z pt-9'>c</b></body></html>",
  );
  assert_eq!(px(&styles[id(&doc, "b")]["padding-top"]), 8.);
}

#[test]
fn theme_namespaces_clear_with_initial() {
  assert_generated(
    "@theme { --color-*: initial; --color-brand: #123456; --breakpoint-*: initial; --breakpoint-tablet: 10rem; --font-*: initial; }",
    &[
      ("bg-red-500", ""),
      (
        "bg-brand",
        ".bg-brand{background-color:var(--color-brand);}",
      ),
      ("sm:flex", ""),
      (
        "tablet:flex",
        "@media (width >= 10rem){.tablet\\:flex{display:flex;}}",
      ),
      ("font-sans", ""),
      (
        "font-bold",
        ".font-bold{--tw-font-weight:var(--font-weight-bold);font-weight:var(--font-weight-bold);}",
      ),
    ],
  );
  assert_generated(
    "@theme { --*: initial; --spacing: 2px; }",
    &[
      ("p-2", ".p-2{padding:calc(var(--spacing) * 2);}"),
      ("text-sm", ""),
    ],
  );
}

#[test]
fn theme_variables_used_outside_utilities_are_defined() {
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body>
        <p style='color: var(--color-teal-700)'>a</p><svg><rect fill='var(--color-lime-300)'></rect></svg>
        </body></html>",
  );
  let root = &styles[id(&doc, "html")];
  assert!(root.contains_key("--color-teal-700"));
  assert!(root.contains_key("--color-lime-300"));
  assert_eq!(root.get("--color-indigo-600"), None);
}

#[test]
fn arbitrary_values_keep_modifiers_and_type_hints() {
  assert_generated(
    "",
    &[
      (
        "text-[13px]/[18px]",
        ".text-\\[13px\\]\\/\\[18px\\]{font-size:13px;line-height:18px;}",
      ),
      (
        "text-[13px]/5",
        ".text-\\[13px\\]\\/5{font-size:13px;line-height:calc(var(--spacing) * 5);}",
      ),
      (
        "font-[family-name:var(--x)]",
        ".font-\\[family-name\\:var\\(--x\\)\\]{font-family:var(--x);}",
      ),
      (
        "font-[number:var(--x)]",
        ".font-\\[number\\:var\\(--x\\)\\]{--tw-font-weight:var(--x);font-weight:var(--x);}",
      ),
      (
        "text-[length:var(--x)]",
        ".text-\\[length\\:var\\(--x\\)\\]{font-size:var(--x);}",
      ),
      ("text-[color:red]", ".text-\\[color\\:red\\]{color:red;}"),
      ("text-[larger]", ".text-\\[larger\\]{font-size:larger;}"),
      (
        "bg-[length:200px]",
        ".bg-\\[length\\:200px\\]{background-size:200px;}",
      ),
      (
        "bg-[position:center]",
        ".bg-\\[position\\:center\\]{background-position:center;}",
      ),
      (
        "bg-[url(/a_b.png)]",
        ".bg-\\[url\\(\\/a_b\\.png\\)\\]{background-image:url(/a_b.png);}",
      ),
      (
        "border-[length:var(--x)]",
        ".border-\\[length\\:var\\(--x\\)\\]{border-style:var(--tw-border-style);border-width:var(--x);}",
      ),
      (
        "stroke-[number:3]",
        ".stroke-\\[number\\:3\\]{stroke-width:3;}",
      ),
      (
        "content-['\\201C']",
        ".content-\\[\\'\\\\201C\\'\\]{--tw-content:'\\201C';content:var(--tw-content);}",
      ),
    ],
  );
}

#[test]
fn bg_glass_tint_uses_tailwind_colors_modifiers_and_variants() {
  assert_generated(
    "",
    &[
      (
        "bg-glass-blue-500",
        glass_css(".bg-glass-blue-500", "var(--color-blue-500)", None),
      ),
      (
        "bg-glass-slate-950/50",
        glass_css(
          ".bg-glass-slate-950\\/50",
          "color-mix(in oklab, var(--color-slate-950) 50%, transparent)",
          None,
        ),
      ),
      (
        "bg-glass-[#123456]",
        glass_css(".bg-glass-\\[\\#123456\\]", "#123456", None),
      ),
      (
        "bg-glass-(--brand)/(--alpha)",
        glass_css(
          ".bg-glass-\\(--brand\\)\\/\\(--alpha\\)",
          "color-mix(in oklab, var(--brand) var(--alpha), transparent)",
          None,
        ),
      ),
      (
        "hover:bg-glass-red-600",
        glass_css(
          ".hover\\:bg-glass-red-600:hover",
          "var(--color-red-600)",
          Some("(hover: hover)"),
        ),
      ),
      (
        "supports-bg-glass:bg-glass-blue-500",
        glass_css(
          ".supports-bg-glass\\:bg-glass-blue-500",
          "var(--color-blue-500)",
          Some("(-macos-glass)"),
        ),
      ),
      ("bg-glass-blue", String::new()),
      ("bg-glass-[length:2px]", String::new()),
      ("-bg-glass-blue-500", String::new()),
      ("glass-tint-blue-500", String::new()),
      ("hover:glass-tint-blue-500", String::new()),
    ],
  );
  assert_generated(
    "@theme { --color-*:initial; --color-brand:#123456; } @theme inline { --color-inline:var(--brand); }",
    &[
      ("bg-glass-blue-500", String::new()),
      (
        "bg-glass-brand",
        glass_css(".bg-glass-brand", "var(--color-brand)", None),
      ),
      (
        "bg-glass-inline/25",
        glass_css(
          ".bg-glass-inline\\/25",
          "color-mix(in oklab, var(--brand) 25%, transparent)",
          None,
        ),
      ),
    ],
  );
  assert_generated(
    "@theme { --color-glass:#ffffff; --color-glass-clear:#ffffff; --color-clear:#ffffff; --color-interactive:#ffffff; --color-glass-interactive:#ffffff; --color-glass-missing:#ffffff; --color-glass-brand:#ffffff; --color-brand:#123456; }",
    &[
      ("bg-glass", String::new()),
      ("bg-glass-clear", String::new()),
      ("bg-glass-clear/50", String::new()),
      ("bg-glass-interactive", String::new()),
      ("bg-glass-interactive/50", String::new()),
      ("bg-glass-missing", String::new()),
      (
        "bg-glass-brand",
        glass_css(".bg-glass-brand", "var(--color-brand)", None),
      ),
      (
        "bg-brand",
        ".bg-brand{background-color:var(--color-brand);}".to_owned(),
      ),
    ],
  );
}

#[test]
fn bg_glass_material_comes_from_classes_and_apply() {
  for imported in [true, false] {
    let (doc, styles) = computed(&format!(
      "<style>{}.applied{{@apply bg-glass-blue-500}}</style><button id=direct class=bg-glass-blue-500></button><button id=applied class=applied></button><button id=base class=bg-glass></button>",
      if imported {
        "@import 'tailwindcss';"
      } else {
        ""
      }
    ));
    let active = cfg!(target_os = "macos") && imported;
    for node in ["#direct", "#applied"] {
      let style = &styles[id(&doc, node)];
      assert_eq!(
        style.get("-macos-glass").map(String::as_str),
        active.then_some("regular"),
        "{node}"
      );
      assert_eq!(
        style.contains_key("-macos-glass-tint-color"),
        imported,
        "{node}"
      );
      if active {
        assert_eq!(&style["appearance"], "none", "{node}");
      }
    }
    assert_eq!(
      styles[id(&doc, "#base")]
        .get("-macos-glass")
        .map(String::as_str),
      cfg!(target_os = "macos").then_some("regular")
    );
  }
}

#[test]
fn bg_glass_tint_tracks_runtime_theme_overrides_and_apply() {
  let author = "@import 'tailwindcss';
        @theme { --color-brand:#123456; --color-blue-500:#112233; }
        @theme inline { --color-inline:var(--brand); }
        :root{--brand:#345678}
        .night{--color-blue-500:#abcdef;--color-brand:#abcdef;--brand:#fedcba}
        .applied{@apply bg-brand/50 bg-glass-brand/50}";
  for (class, shade, brand, inline) in [
    ("", "#112233", "#123456", "#345678"),
    ("night", "#abcdef", "#abcdef", "#fedcba"),
  ] {
    let (doc, styles) = computed(&format!(
      "<html class='{class}'><style>{author}</style><body>
        <p id=shade class='bg-blue-500 bg-glass-blue-500'></p>
        <p id=custom class='bg-brand bg-glass-brand'></p>
        <p id=inline class='bg-inline bg-glass-inline'></p>
        <p id=applied class=applied></p>
        <p id=hover class='bg-blue-500 hover:bg-brand bg-glass-blue-500 hover:bg-glass-brand'></p>
        </body></html>"
    ));
    for (node, expected) in [
      ("#shade", Some(shade)),
      ("#custom", Some(brand)),
      ("#inline", Some(inline)),
      ("#applied", None),
      ("#hover", Some(shade)),
    ] {
      let style = &styles[id(&doc, node)];
      let tint = &style["-macos-glass-tint-color"];
      assert_eq!(tint, &style["background-color"], "{node}");
      if let Some(expected) = expected {
        assert_eq!(tint, expected, "{node}");
      }
    }
    let applied = &styles[id(&doc, "#applied")];
    let rgb = u32::from_str_radix(&brand[1..], 16).unwrap();
    assert_eq!(color(&applied["-macos-glass-tint-color"]), Some((rgb, 128)));
  }
  let css = css(author, "hover:bg-brand hover:bg-glass-brand");
  for rule in [
    "@media (hover: hover){.hover\\:bg-brand:hover{background-color:var(--color-brand);}}",
    "@media (hover: hover){.hover\\:bg-glass-brand:hover{-macos-glass-tint-color:var(--color-brand);}}",
  ] {
    assert!(css.contains(rule), "{rule} in {css}");
  }
}

#[test]
fn supports_bg_glass_variants_keep_runtime_conditions_and_stack() {
  assert_generated(
    "",
    &[
      (
        "supports-bg-glass:flex",
        "@media (-macos-glass){.supports-bg-glass\\:flex{display:flex;}}",
      ),
      (
        "not-supports-bg-glass:flex",
        "@media not (-macos-glass){.not-supports-bg-glass\\:flex{display:flex;}}",
      ),
      (
        "supports-bg-glass:hover:flex",
        "@media (-macos-glass){@media (hover: hover){.supports-bg-glass\\:hover\\:flex:hover{display:flex;}}}",
      ),
      (
        "md:hover:not-supports-bg-glass:flex",
        "@media (width >= 48rem){@media (hover: hover){@media not (-macos-glass){.md\\:hover\\:not-supports-bg-glass\\:flex:hover{display:flex;}}}}",
      ),
      (
        "supports-[glass]:flex",
        "@supports (glass: var(--tw)){.supports-\\[glass\\]\\:flex{display:flex;}}",
      ),
      (
        "not-supports-[glass]:flex",
        "@supports not (glass: var(--tw)){.not-supports-\\[glass\\]\\:flex{display:flex;}}",
      ),
      (
        "supports-[bg-glass]:flex",
        "@supports (bg-glass: var(--tw)){.supports-\\[bg-glass\\]\\:flex{display:flex;}}",
      ),
      (
        "supports-glass:flex",
        "@supports (glass: var(--tw)){.supports-glass\\:flex{display:flex;}}",
      ),
      (
        "not-supports-glass:flex",
        "@supports not (glass: var(--tw)){.not-supports-glass\\:flex{display:flex;}}",
      ),
      ("supports-bg-glass/named:flex", ""),
    ],
  );
}

#[test]
fn not_inverts_every_variant_kind() {
  assert_generated(
    "",
    &[
      (
        "not-supports-[display:grid]:flex",
        "@supports not (display:grid){.not-supports-\\[display\\:grid\\]\\:flex{display:flex;}}",
      ),
      (
        "supports-grid:flex",
        "@supports (grid: var(--tw)){.supports-grid\\:flex{display:flex;}}",
      ),
      (
        "not-supports-backdrop-filter:flex",
        "@supports not (backdrop-filter: var(--tw)){.not-supports-backdrop-filter\\:flex{display:flex;}}",
      ),
      (
        "not-data-open:flex",
        ".not-data-open\\:flex:not([data-open]){display:flex;}",
      ),
      (
        "not-aria-checked:flex",
        ".not-aria-checked\\:flex:not([aria-checked=\"true\"]){display:flex;}",
      ),
      (
        "not-hover:flex",
        ".not-hover\\:flex:not(:hover){display:flex;}@media not (hover: hover){.not-hover\\:flex{display:flex;}}",
      ),
      (
        "not-has-[>svg]:flex",
        ".not-has-\\[\\>svg\\]\\:flex:not(:has( > svg)){display:flex;}",
      ),
      (
        "not-[.x]:flex",
        ".not-\\[\\.x\\]\\:flex:not(:is(.x)){display:flex;}",
      ),
      (
        "not-md:flex",
        "@media not (width >= 48rem){.not-md\\:flex{display:flex;}}",
      ),
      (
        "not-print:flex",
        "@media not print{.not-print\\:flex{display:flex;}}",
      ),
      (
        "not-@sm/main:flex",
        "@container main not (width >= 24rem){.not-\\@sm\\/main\\:flex{display:flex;}}",
      ),
    ],
  );
}

#[test]
fn outline_hidden_only_draws_in_forced_colors() {
  assert_generated(
    "",
    &[(
      "outline-hidden",
      ".outline-hidden{--tw-outline-style:none;outline-style:none;}@media (forced-colors: active){.outline-hidden{outline:2px solid transparent;outline-offset:2px;}}",
    )],
  );
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body><p class='outline-2 outline-hidden'>a</p></body></html>",
  );
  assert_eq!(&styles[id(&doc, "p")]["outline-style"], "none");
}

#[test]
fn pseudo_element_variants_match_tailwind() {
  assert_generated(
    "",
    &[
      (
        "before:content-['x']",
        ".before\\:content-\\[\\'x\\'\\]::before{--tw-content:'x';content:var(--tw-content);}",
      ),
      (
        "after:inset-0",
        ".after\\:inset-0::after{content:var(--tw-content);inset:0px;}",
      ),
      (
        "placeholder:text-red-500",
        ".placeholder\\:text-red-500::placeholder{color:var(--color-red-500);}",
      ),
      (
        "marker:text-red-500",
        ".marker\\:text-red-500 *::marker,.marker\\:text-red-500::marker,.marker\\:text-red-500 *::-webkit-details-marker,.marker\\:text-red-500::-webkit-details-marker{color:var(--color-red-500);}",
      ),
      (
        "selection:bg-red-500",
        ".selection\\:bg-red-500 *::selection,.selection\\:bg-red-500::selection{background-color:var(--color-red-500);}",
      ),
      (
        "file:p-1",
        ".file\\:p-1::file-selector-button{padding:var(--spacing);}",
      ),
      (
        "backdrop:bg-black/50",
        ".backdrop\\:bg-black\\/50::backdrop{background-color:color-mix(in oklab, var(--color-black) 50%, transparent);}",
      ),
      (
        "first-letter:uppercase",
        ".first-letter\\:uppercase::first-letter{text-transform:uppercase;}",
      ),
      (
        "first-line:italic",
        ".first-line\\:italic::first-line{font-style:italic;}",
      ),
    ],
  );
}

#[test]
fn custom_variants_follow_classes() {
  for (class, expected) in [("dark", "#111111"), ("light", "#222222")] {
    let (doc, styles) = computed(&format!(
      "<html class='{class}'><style>@import 'tailwindcss';
                @custom-variant dark (&:is(.dark *, .dark));
                @custom-variant light (&:is(.light *));</style>
                <body><p class='dark:text-[#111111] light:text-[#222222]'>x</p></body></html>"
    ));
    assert_eq!(&styles[id(&doc, "p")]["color"], expected);
  }
}

#[test]
fn variants_reach_pseudo_elements_attributes_and_descendants() {
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body>
        <div data-state='open' class=\"after:block after:w-[3px] after:content-[''] data-[state=open]:bg-[#123456] [&_svg]:size-4 bg-[#ff0000]/50\"><svg></svg></div>
        </body></html>",
  );
  assert_eq!(&styles[id(&doc, "div")]["background-color"], "#123456");
  assert_eq!(px(&styles[id(&doc, "svg")]["width"]), 16.);
  assert_generated(
    "",
    &[
      (
        "after:block",
        ".after\\:block::after{content:var(--tw-content);display:block;}",
      ),
      (
        "after:w-[3px]",
        ".after\\:w-\\[3px\\]::after{content:var(--tw-content);width:3px;}",
      ),
      (
        "after:content-['']",
        ".after\\:content-\\[\\'\\'\\]::after{--tw-content:'';content:var(--tw-content);}",
      ),
    ],
  );
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body><div class='bg-[#ff0000]/50'></div></body></html>",
  );
  assert_eq!(
    &styles[id(&doc, "div")]["background-color"],
    "oklab(0.627955 0.224863 0.125846 / 0.5)"
  );
}

#[test]
fn utilities_sit_between_base_layer_and_author_rules() {
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss'; @layer base { p { color: red; padding: 1px } } b { color: blue }</style>
        <body><p class='text-[#00ff00] p-2'>p</p><b class='text-[#00ff00]'>b</b></body></html>",
    );
  let p = &styles[id(&doc, "p")];
  assert_eq!(&p["color"], "#00ff00");
  assert_eq!(px(&p["padding-top"]), 8.);
  assert_eq!(&styles[id(&doc, "b")]["color"], "blue");
}

#[test]
fn apply_expands_variants_into_author_rules() {
  let author = "@import 'tailwindcss';
        .link { @apply underline hover:text-[#123456]; }
        .card { &.open { @apply p-2; } }";
  let (doc, styles) = computed(&format!(
    "<html><style>{author}</style>
        <body><a class='link'>a</a><div class='card open'></div></body></html>"
  ));
  let link = &styles[id(&doc, "a")];
  assert_eq!(&link["text-decoration-line"], "underline");
  assert_ne!(link.get("color").map(String::as_str), Some("#123456"));
  assert_eq!(px(&styles[id(&doc, "div")]["padding-left"]), 8.);
  let css = css(author, "");
  assert!(
    css.contains(
      ".link{text-decoration-line:underline;@media (hover: hover){&:hover{color:#123456;}}}"
    ),
    "{css}"
  );
}

#[test]
fn custom_utilities_resolve_values_from_inline_theme() {
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss';
        @theme inline { --percentage-95: .95; --animate-in: enter var(--tw-duration,1s)var(--tw-ease,ease); }
        @utility fade-in { --tw-enter-opacity: 0; }
        @utility fade-in-* { --tw-enter-opacity: calc(--value(number)/100); --tw-enter-opacity: --value(--percentage-*,[*]); }
        @utility running { animation-play-state: running; }</style>
        <body><p class='fade-in-95 running animate-in'>a</p><b class='fade-in-[0.3] fade-in'>b</b></body></html>",
  );
  let p = &styles[id(&doc, "p")];
  assert_eq!(&p["--tw-enter-opacity"], ".95");
  assert_eq!(&p["animation-play-state"], "running");
  assert_eq!(&p["animation"], "enter 1s ease");
  let b = &styles[id(&doc, "b")];
  assert_eq!(&b["--tw-enter-opacity"], "0.3");
}

#[test]
fn preflight_resets_elements_unless_left_out() {
  let body = "<body><h1>a</h1><ul><li>b</li></ul><img><button>c</button><a href='#'>d</a><div hidden class='flex'></div></body></html>";
  let (doc, styles) = computed(&format!(
    "<html><style>@import 'tailwindcss'; @layer base {{ h1 {{ font-size: var(--text-2xl) }} }}</style>{body}"
  ));
  let style = |selector| &styles[id(&doc, selector)];
  assert_eq!(px(&style("body")["margin-top"]), 0.);
  assert_eq!(&style("h1")["font-size"], "24px");
  assert_eq!(style("h1").get("font-weight"), None);
  assert_eq!(&style("ul")["list-style-type"], "none");
  assert_eq!(&style("img")["display"], "block");
  assert_eq!(&style("button")["background-color"], "transparent");
  assert_eq!(style("a")["color"], style("body")["color"]);
  assert_eq!(&style("div")["display"], "none");
  assert!(style("html")["font-family"].starts_with("-apple-system"));
  let (doc, styles) = computed(&format!(
    "<html><style>@layer theme, base, components, utilities;
        @import 'tailwindcss/theme.css' layer(theme);
        @import 'tailwindcss/utilities.css' layer(utilities);</style>{body}"
  ));
  assert_eq!(px(&styles[id(&doc, "body")]["margin-top"]), 8.);
  assert_eq!(&styles[id(&doc, "ul")]["list-style-type"], "disc");
}

#[test]
fn gradients_and_divides_reach_computed_styles() {
  let (doc, styles) = computed(
    "<html><style>@import 'tailwindcss';</style><body>
        <div class='bg-gradient-to-br from-violet-600 to-fuchsia-500'></div>
        <ul class='divide-y divide-gray-100'><li>a</li><li>b</li></ul></body></html>",
  );
  assert_eq!(
    &styles[id(&doc, "div")]["background-image"],
    "linear-gradient(to bottom right in oklab, oklch(0.541 0.281 293.009) 0%, oklch(0.667 0.295 322.15) 100%)"
  );
  let width = |selector, side| px(&styles[id(&doc, selector)][side]);
  assert_eq!(width("li", "border-bottom-width"), 1.);
  assert_eq!(width("li", "border-top-width"), 0.);
  assert_eq!(width("li:last-child", "border-bottom-width"), 0.);
  let li = &styles[id(&doc, "li")];
  assert_eq!(&li["border-bottom-style"], "solid");
  assert_eq!(&li["border-bottom-color"], "oklch(96.7% 0.003 264.542)");
}

#[test]
fn tw_properties_get_initial_values_without_leaking() {
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss';</style><body><i class='ring-2 shadow-(--nope)'></i>
        <b class=\"shadow-sm translate-x-4 before:content-['x'] before:ring-2\"></b><p>x</p></body></html>",
  );
  let ring = "0 0 #0000, 0 0 #0000, 0 0 #0000,  0 0 0 calc(2px + 0px) #000000, 0 0 #0000";
  assert_eq!(&styles[id(&doc, "i")]["box-shadow"], ring);
  assert_generated(
    "",
    &[(
      "before:ring-2",
      ".before\\:ring-2::before{content:var(--tw-content);--tw-ring-shadow:var(--tw-ring-inset,) 0 0 0 calc(2px + var(--tw-ring-offset-width)) var(--tw-ring-color, currentcolor);box-shadow:var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow);}",
    )],
  );
  assert_eq!(&styles[id(&doc, "b")]["translate"], "calc(0.25rem * 4) 0");
  let vars = &styles[id(&doc, "p")];
  assert!(vars.keys().all(|name| !name.starts_with("--tw-")));
}

#[test]
fn relative_has_selectors_match_and_invalid_candidates_emit_nothing() {
  let (doc, styles) = computed(
        "<html><style>@import 'tailwindcss';</style><body>
        <div class='has-[>img]:p-2'><img></div><p class='p-1/2 -bg-red-500 [>img]:p-2'><img></p></body></html>",
  );
  let padding = |selector| px(&styles[id(&doc, selector)]["padding-top"]);
  assert_eq!(padding("div"), 8.);
  assert_eq!(padding("p"), 0.);
  assert_eq!(styles[id(&doc, "p")].get("background-color"), None);
}

#[test]
fn hostile_classes_stay_linear_and_bounded() {
  let start = std::time::Instant::now();
  let classes = [
    format!("{}flex", "marker:".repeat(12)),
    format!("{}flex", "[&&&&]:".repeat(12)),
    format!(
      "[color:{}x{}]",
      "--alpha(--theme(theme(".repeat(9),
      ")".repeat(27)
    ),
    format!("[x:{}]", "a-theme(".repeat(20_000)),
    format!(
      "[color:{}x{}]",
      "--alpha(".repeat(14_000),
      ")".repeat(14_000)
    ),
    "a-".repeat(40_000) + "a",
  ];
  let classes: Vec<_> = classes.iter().map(String::as_str).collect();
  let css = generated("", &classes);
  assert!(start.elapsed() < std::time::Duration::from_secs(10));
  assert_eq!(css[..2], ["", ""]);
  assert_eq!(
    generated("", &["marker:flex"]),
    [
      ".marker\\:flex *::marker,.marker\\:flex::marker,.marker\\:flex *::-webkit-details-marker,.marker\\:flex::-webkit-details-marker{display:flex;}"
    ]
  );
}

#[test]
fn custom_utilities_never_expand_forever() {
  assert_generated(
    "@utility tab-* { tab-size: --value(integer, [integer]); }
        @utility loop { @apply loop; color: red; }
        @utility a { @apply b; color: red; }
        @utility b { @apply a; width: 1px; }",
    &[
      (
        "tab-[integer:--value([integer])]",
        ".tab-\\[integer\\:--value\\(\\[integer\\]\\)\\]{tab-size:--value([integer]);}",
      ),
      ("loop", ".loop{color:red;}"),
      ("a", ".a{width:1px;color:red;}"),
    ],
  );
}

#[test]
fn fanned_out_utilities_expand_once_and_stay_bounded() {
  let mut author = String::new();
  for level in 0..=12 {
    for name in ["a", "b", "c"] {
      let body = if level == 12 {
        "color: red;".to_owned()
      } else {
        let next = level + 1;
        format!("@apply a{next} b{next} c{next};")
      };
      let _ = write!(author, "@utility {name}{level} {{ {body} }}");
    }
  }
  let start = std::time::Instant::now();
  let css = generated(&author, &["a0", "a10"]);
  assert!(start.elapsed() < std::time::Duration::from_secs(10));
  assert_eq!(css[0], "");
  assert_eq!(css[1].matches("color:red;").count(), 9);
}

#[test]
fn standalone_pages_get_their_theme_base_and_classes() {
  let css = css(
    "@import 'tailwindcss';@theme{--color-box:#1d1d20}.caret{rotate:90deg}",
    "<p class=\"flex bg-box\">const flex = `hover:text-red-500 px-[3px]`</p>",
  );
  for part in [
    "--color-box:#1d1d20",
    ".flex{display:flex",
    ".bg-box{",
    "px-\\[3px\\]",
    "box-sizing:border-box",
    ".caret{rotate:90deg",
  ] {
    assert!(css.contains(part), "{part}");
  }
  assert!(!css.contains("const"));
}

#[test]
fn arbitrary_and_bare_values_infer_like_tailwind() {
  assert_generated(
    "",
    &[
      ("bg-[auto]", ".bg-\\[auto\\]{background-size:auto;}"),
      ("bg-[13px]", ".bg-\\[13px\\]{background-position:13px;}"),
      ("bg-[cover]", ".bg-\\[cover\\]{background-size:cover;}"),
      (
        "bg-[cover,_contain]",
        ".bg-\\[cover\\,_contain\\]{background-size:cover, contain;}",
      ),
      ("mask-[13px]", ".mask-\\[13px\\]{mask-position:13px;}"),
      ("mask-[cover]", ".mask-\\[cover\\]{mask-size:cover;}"),
      (
        "mask-[url(/m.png)]",
        ".mask-\\[url\\(\\/m\\.png\\)\\]{mask-image:url(/m.png);}",
      ),
      (
        "font-[13px]",
        ".font-\\[13px\\]{--tw-font-weight:13px;font-weight:13px;}",
      ),
      (
        "font-[Georgia]",
        ".font-\\[Georgia\\]{font-family:Georgia;}",
      ),
      (
        "font-[-apple-system]",
        ".font-\\[-apple-system\\]{font-family:-apple-system;}",
      ),
      (
        "font-[var(--a),_Georgia]",
        ".font-\\[var\\(--a\\)\\,_Georgia\\]{--tw-font-weight:var(--a), Georgia;font-weight:var(--a), Georgia;}",
      ),
      (
        "font-(color:--x)",
        ".font-\\(color\\:--x\\){--tw-font-weight:var(--x);font-weight:var(--x);}",
      ),
      (
        "font-features-['smcp']",
        ".font-features-\\[\\'smcp\\'\\]{font-feature-settings:'smcp';}",
      ),
      (
        "auto-cols-3",
        ".auto-cols-3{grid-auto-columns:calc(var(--spacing) * 3);}",
      ),
      (
        "mask-radial-at-[13px]",
        ".mask-radial-at-\\[13px\\]{--tw-mask-radial-position:13px;}",
      ),
      ("rotate-3.5", ""),
      ("brightness-0.5", ""),
      ("zoom-3.5", ""),
      ("-z-auto", ""),
      ("-order-none", ""),
      (
        "backdrop-opacity-2.5",
        ".backdrop-opacity-2\\.5{--tw-backdrop-opacity:opacity(2.5%);-webkit-backdrop-filter:var(--tw-backdrop-blur,) var(--tw-backdrop-brightness,) var(--tw-backdrop-contrast,) var(--tw-backdrop-grayscale,) var(--tw-backdrop-hue-rotate,) var(--tw-backdrop-invert,) var(--tw-backdrop-opacity,) var(--tw-backdrop-saturate,) var(--tw-backdrop-sepia,);backdrop-filter:var(--tw-backdrop-blur,) var(--tw-backdrop-brightness,) var(--tw-backdrop-contrast,) var(--tw-backdrop-grayscale,) var(--tw-backdrop-hue-rotate,) var(--tw-backdrop-invert,) var(--tw-backdrop-opacity,) var(--tw-backdrop-saturate,) var(--tw-backdrop-sepia,);}",
      ),
    ],
  );
  let [divide, mask, negative] = generated(
    "",
    &["divide-x-(--w)", "mask-x-from-(--x)", "-mask-linear-[13px]"],
  )
  .try_into()
  .unwrap();
  assert!(divide.contains("border-inline-start-width:calc(var(--w) * var(--tw-divide-x-reverse))"));
  assert!(mask.contains("--tw-mask-left-from-position:var(--x)"));
  assert!(negative.contains("--tw-mask-linear-position:calc(13px * -1)"));
}

#[test]
fn custom_utilities_extend_builtins_and_take_ratios_like_tailwind() {
  assert_generated(
    "@theme { --aspect-retro: 4 / 3; } @utility w-* { --tw-custom: --value([*]); } @utility flex { --x: 1; } @utility block { --x: 1; display: grid; } @utility tab-4 { tab-size: 4; } @utility rat-* { aspect-ratio: --value(ratio); } @utility fs-* { font-size: --value([length]); line-height: --modifier([length]); }",
    &[
      ("w-[13px]", ".w-\\[13px\\]{width:13px;--tw-custom:13px;}"),
      ("w-4", ".w-4{width:calc(var(--spacing) * 4);}"),
      ("flex", ".flex{display:flex;--x:1;}"),
      ("block", ".block{--x:1;display:block;}"),
      ("tab-4", ".tab-4{tab-size:4;}"),
      (
        "aspect-retro",
        ".aspect-retro{aspect-ratio:var(--aspect-retro);}",
      ),
      ("rat-16/9", ".rat-16\\/9{aspect-ratio:16 / 9;}"),
      ("rat-16/0", ".rat-16\\/0{aspect-ratio:16 / 0;}"),
      ("rat-1.5/1", ""),
      (
        "fs-[13px]/[20px]",
        ".fs-\\[13px\\]\\/\\[20px\\]{font-size:13px;line-height:20px;}",
      ),
      ("fs-[13px]/7", ""),
    ],
  );
}

#[test]
fn apply_keeps_decimal_classes_like_tailwind() {
  let (doc, styles) =
    computed("<style>@import 'tailwindcss';.b{@apply py-1.5 px-0.5}</style><div class=b></div>");
  let b = &styles[id(&doc, ".b")];
  assert_eq!(px(&b["padding-top"]), 6.);
  assert_eq!(px(&b["padding-left"]), 2.);
}

#[test]
fn author_layers_named_before_the_import_keep_their_order() {
  let (doc, styles) = computed(
    "<style>@layer reset, theme, base, mui, components, utilities;
        @import 'tailwindcss/theme.css' layer(theme);
        @import 'tailwindcss/utilities.css' layer(utilities);
        @layer mui { .m { padding: 40px; color: red } }
        @layer reset { .m { color: blue } }</style><p class='m p-2'></p>",
  );
  let style = &styles[id(&doc, "p")];
  assert_eq!(&style["color"], "red");
  assert_eq!(px(&style["padding-left"]), 8.);
}

#[test]
fn every_theme_namespace_names_utilities() {
  assert_generated(
        "@theme { --z-index-modal: 9; --opacity-half: .5; --width-page: 5px; --radius-full: 9px; --radius: 3px;
        --transition-property-size: width; --default-border-width: 2px; --background-image-dots: url(a.png);
        --font-display: Foo; --font-display--font-feature-settings: 'ss01'; --color-brand: red; }
        @theme inline { --spacing-gutter: 7px; } @theme reference { --color-old: blue; }
        @theme default { --color-brand: green; }",
        &[
            ("z-modal", ".z-modal{z-index:var(--z-index-modal);}"),
            ("-z-modal", ".-z-modal{z-index:calc(var(--z-index-modal) * -1);}"),
            ("w-page", ".w-page{width:var(--width-page);}"),
            (
                "bg-brand/half",
                ".bg-brand\\/half{background-color:color-mix(in oklab, var(--color-brand) var(--opacity-half), transparent);}",
            ),
            ("rounded-full", ".rounded-full{border-radius:var(--radius-full);}"),
            ("rounded", ".rounded{border-radius:var(--radius);}"),
            (
                "border",
                ".border{border-style:var(--tw-border-style);border-width:2px;}",
            ),
            (
                "bg-dots",
                ".bg-dots{background-image:var(--background-image-dots);}",
            ),
            (
                "font-display",
                ".font-display{font-family:var(--font-display);font-feature-settings:var(--font-display--font-feature-settings);}",
            ),
            ("p-gutter", ".p-gutter{padding:7px;}"),
            ("text-old", ".text-old{color:var(--color-old, blue);}"),
            (
                "bg-[--theme(--color-brand/50%)]",
                ".bg-\\[--theme\\(--color-brand\\/50\\%\\)\\]{background-color:color-mix(in oklab, var(--color-brand) 50%, transparent);}",
            ),
            ("bg-[theme(colors.nope)]", ""),
            ("p-foo", ""),
        ],
    );
}

// The real files of tw-animate-css 1.4.0 and shadcn 4.23.0 (MIT, see `fixtures`). `scripts/tailwind-diff.mjs`
// shows the same rules, variables and keyframes as Tailwind 4.3.4 for these classes.
#[test]
fn tw_animate_and_shadcn_files_work() {
  let author = format!(
    "@import 'tailwindcss';{}{}",
    include_str!("fixtures/tw-animate.css"),
    include_str!("fixtures/shadcn.css")
  );
  assert_eq!(errors(&author, ""), Vec::<String>::new());
  let (doc, styles) = computed(&format!(
    "<style>{author}</style><p data-state='open' class='data-open:animate-in fade-in-0 zoom-in-95 duration-300 data-open:p-3'></p>
      <b data-closed class='data-closed:animate-out fade-out-0 animate-accordion-down'></b><i class='no-scrollbar shimmer'></i>"
  ));
  let [p, b, i] = ["p", "b", "i"].map(|tag| &styles[id(&doc, tag)]);
  assert!(p["animation"].starts_with("enter "), "{}", &p["animation"]);
  assert_eq!(px(&p["padding-left"]), 12.);
  assert_eq!(&p["--tw-enter-opacity"], "0");
  assert_eq!(&p["--tw-enter-scale"], ".95");
  assert!(b["animation"].starts_with("exit "), "{}", &b["animation"]);
  assert_eq!(&b["--tw-exit-opacity"], "0");
  assert_eq!(&i["scrollbar-width"], "none");
  assert!(i["animation"].contains("tw-shimmer"), "{}", &i["animation"]);
  let page = css(
    &author,
    "animate-in animate-out animate-accordion-down shimmer",
  );
  for (part, used) in [
    ("@keyframes enter{", true),
    ("@keyframes exit{", true),
    ("@keyframes accordion-down{", true),
    ("@keyframes tw-shimmer{", true),
    ("@keyframes accordion-up{", false),
    // `@theme inline` values go into the utilities, so the variables stay out.
    ("--animate-accordion-down:", false),
    ("--animation-delay-0:", false),
  ] {
    assert_eq!(page.contains(part), used, "{part}");
  }
}

#[test]
fn source_inline_classes_are_made_without_nodes() {
  let css = css(
    "@import 'tailwindcss/theme'; @import 'tailwindcss/utilities'; @source inline(\"underline {hover:,}bg-red-{50,{100..300..100}}\");
    @source not inline('bg-red-200');",
    "",
  );
  for rule in [
    ".underline{text-decoration-line:underline;}",
    ".bg-red-50{",
    ".bg-red-300{",
    ".hover\\:bg-red-100:hover{",
  ] {
    assert!(css.contains(rule), "{rule} {css}");
  }
  assert!(
    !css.contains(".bg-red-200{") && css.contains(".hover\\:bg-red-200:hover{"),
    "{css}"
  );
}

#[test]
fn import_options_set_prefix_importance_and_exclusions() {
  let (doc, styles) = computed(
        "<style>@import 'tailwindcss' prefix(tw) important;
        @theme { --color-brand: red; }
        @source not inline('tw:p-{2,4} tw:m-{0..10..5}');
        #a { color: blue; margin: theme(spacing.4); border-color: var(--tw-color-brand) }</style>
        <p id='a' class='tw:text-brand tw:m-5 tw:p-2 p-8 flex tw:group'><b class='tw:group-first:p-[3px] tw:ring-2'></b></p>",
  );
  let p = &styles[id(&doc, "p")];
  assert_eq!(&p["color"], "red");
  assert_eq!(&p["border-top-color"], "red");
  assert_eq!(px(&p["margin-left"]), 16.);
  assert_eq!(p.get("padding-left").map_or("0", String::as_str), "0");
  let b = &styles[id(&doc, "b")];
  assert_eq!(&b["padding-left"], "3px");
  assert!(b["box-shadow"].contains("calc(2px"), "{}", &b["box-shadow"]);
  for (layer, color) in [("", "red"), (" layer(utilities)", "blue")] {
    let (doc, styles) = computed(&format!(
      "<style>@import 'tailwindcss/theme' layer(theme); @import 'tailwindcss/utilities'{layer};
                @layer x {{ p {{ color: blue }} }} @layer utilities;</style><p class='text-[red]'></p>"
    ));
    assert_eq!(&styles[id(&doc, "p")]["color"], color, "{layer}");
  }
}

#[test]
fn variant_lists_stack_and_nest() {
  assert_generated(
    "@custom-variant busy { @variant hover, focus { @slot; } }
        @custom-variant both (&:hover, @media print);
        @utility box { @variant dark:hover, focus { color: red; } margin: 1px; }",
    &[
      (
        "busy:flex",
        "@media (hover: hover){.busy\\:flex:hover{display:flex;}}.busy\\:flex:focus{display:flex;}",
      ),
      (
        "both:flex",
        ".both\\:flex:hover{display:flex;}@media print{.both\\:flex{display:flex;}}",
      ),
      (
        "box",
        "@media (prefers-color-scheme: dark){@media (hover: hover){.box:hover{color:red;}}}.box:focus{color:red;}.box{margin:1px;}",
      ),
      (
        "in-focus:in-hover:flex",
        "@media (hover: hover){:where(:hover) :is(:where(:focus) .in-focus\\:in-hover\\:flex){display:flex;}}",
      ),
      (
        "after:hover:p-1",
        ".after\\:hover\\:p-1::after{content:var(--tw-content);}@media (hover: hover){.after\\:hover\\:p-1::after:hover{padding:var(--spacing);}}",
      ),
    ],
  );
}

#[test]
fn applied_media_rules_stay_before_later_declarations() {
  let (doc, styles) = computed(
        "<style>@import 'tailwindcss';
        .a { @apply sm:p-8; padding: 1px; } .b { padding: 1px; @apply sm:p-8; }
        @media (width >= theme(--breakpoint-sm)) { .a { color: red } }
        @media (width >= theme(--breakpoint-2xl)) { .b { color: red } }</style><p class='a'></p><b class='b'></b>",
  );
  let (a, b) = (&styles[id(&doc, "p")], &styles[id(&doc, "b")]);
  assert_eq!(&a["padding-left"], "1px");
  assert_eq!(px(&b["padding-left"]), 32.);
  assert_eq!(&a["color"], "red");
  assert_ne!(b.get("color").map(String::as_str), Some("red"));
}

#[test]
fn theme_calls_in_queries_put_the_value() {
  // From Tailwind 4.3.5: `--theme()` in a query is the value, because `var()` doesn't work there.
  let css = css(
    "@import 'tailwindcss/theme';@theme { --breakpoint-tablet: 50rem; --x: var(--y); }
    @media (width >= --theme(--breakpoint-tablet)) { .a { color: red } }
    @media (width >= --theme(--nope, 10px)) { .b { color: red } }
    @media (width >= --theme(--x)) { .c { color: red } }
    @container card (width >= --theme(--breakpoint-sm)) { .d { color: red } }
    @supports (width: --theme(--breakpoint-tablet)) { .e { color: red } }
    .f { @media (width >= --theme(--breakpoint-lg)) { color: red } }",
    "",
  );
  for query in [
    "@media (width >= 50rem){ .a",
    "@media (width >= 10px){ .b",
    "@media (width >= var(--y)){ .c",
    "@container card (width >= 40rem){ .d",
    "@supports (width: 50rem){ .e",
    "@media (width >= 64rem){",
  ] {
    assert!(css.contains(query), "{query} in {css}");
  }
}

#[test]
fn brackets_in_strings_keep_selectors_whole() {
  let rules = generated("", &["[&:focus:is([title=\"(\"])_é]:flex"]);
  assert!(rules[0].contains("display:flex"), "{rules:?}");
  assert!(super::value::dead("a:is([title=\")\"]::before b)"));
  assert!(!super::value::dead("a:focus:is([title=\"(\"]) é"));
}

#[test]
fn classes_register_the_property_groups_of_tailwind() {
  // From Tailwind 4.3.5.
  let filter = "blur brightness contrast grayscale hue-rotate invert opacity saturate sepia drop-shadow \
    drop-shadow-color drop-shadow-alpha drop-shadow-size";
  let shadow = "shadow shadow-color shadow-alpha inset-shadow inset-shadow-color inset-shadow-alpha ring-color \
    ring-shadow inset-ring-color inset-ring-shadow ring-inset ring-offset-width ring-offset-color ring-offset-shadow";
  for (class, expected) in [
    ("transition", ""),
    ("text-sm", ""),
    ("outline-none", ""),
    ("content-none", ""),
    ("ease-in", "ease"),
    ("before:block", "content"),
    ("text-shadow-lg", "text-shadow-color text-shadow-alpha"),
    ("blur-sm", filter),
    ("shadow-lg", shadow),
  ] {
    let css = css(
      "@import 'tailwindcss/theme';@import 'tailwindcss/utilities';",
      class,
    );
    let names: Vec<_> = css
      .split("@property --tw-")
      .skip(1)
      .map(|rule| &rule[..rule.find('{').unwrap()])
      .collect();
    assert_eq!(names.join(" "), expected, "{class}");
  }
}

#[test]
fn cyclic_and_fanned_out_variants_stay_bounded() {
  let chain: String = (1..40)
    .map(|i| {
      format!(
        "@custom-variant v{i} {{ @variant v{p} {{ @slot; }} @variant v{p} {{ @slot; }} }}",
        p = i - 1
      )
    })
    .collect();
  let utilities: String = (1..40)
    .map(|i| {
      format!(
        "@utility u{i} {{ @apply hover:u{p} focus:u{p} dark:u{p}; }}",
        p = i - 1
      )
    })
    .collect();
  let nested = format!(
    "{}color: red{}",
    "@variant hover, focus, dark { ".repeat(24),
    "}".repeat(24)
  );
  let start = std::time::Instant::now();
  let author = format!(
        "@custom-variant a {{ @variant b {{ @slot; }} @variant b {{ @slot; }} }}
        @custom-variant b {{ @variant a {{ @slot; }} }}
        @custom-variant dark {{ @variant dark {{ @slot; }} }}
        @custom-variant v0 (&:hover);{chain} @utility u0 {{ color: red; }} {utilities} .x {{ {nested} }}
        @source not inline('{{-9223372036854775808..9223372036854775807}} {{0..9..9223372036854775807}} {0}{0}{0}');",
        "{0..4095}"
    );
  let found = generated(&author, &["a:flex", "dark:flex", "v39:flex", "u39", "flex"]);
  assert_eq!(found[0], "");
  assert_eq!(found[1], "");
  assert_eq!(found[4], ".flex{display:flex;}");
  let long = [
    format!("{}1", "a-".repeat(100_000)),
    format!("shadow-[{}red]", "a_".repeat(50_000)),
    format!("{}m-1", "-".repeat(100_000)),
  ];
  generated("", &long.each_ref().map(String::as_str));
  assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn brace_patterns_expand_like_tailwind() {
  let expand = super::value::braces;
  assert_eq!(expand("p-{1,2}"), ["p-1", "p-2"]);
  assert_eq!(
    expand("{a,b{c,d}}-{4..0..2}"),
    [
      "a-4", "bc-4", "bd-4", "a-2", "bc-2", "bd-2", "a-0", "bc-0", "bd-0"
    ]
  );
  assert_eq!(expand("{hover:,}m"), ["hover:m", "m"]);
  assert_eq!(expand("{-1..1}"), ["-1", "0", "1"]);
}

#[test]
fn theme_writes_only_used_variables_and_keyframes() {
  let css = css(
    "@import 'tailwindcss';
    @theme { --color-a: red; --color-unused: red; --animate-x: x 1s;
      @keyframes x { to { opacity: 0 } } @keyframes y { to { opacity: 0 } } @keyframes z { to { opacity: 0 } } }
    @theme inline { --color-b: var(--color-c); --color-c: blue; --color-d: green; }
    @theme static { --color-s: red; }
    @utility u { animation: z 1s; color: var(--color-unused); }
    .q { color: var(--color-a); animation: y 1s; }",
    "<p class='animate-x bg-b'>",
  );
  let theme = css.split_once(":root,:host{").unwrap().1;
  let vars: Vec<_> = (theme[..theme.find('}').unwrap()].split(';'))
    .filter_map(|variable| Some(variable.split_once(':')?.0))
    .filter(|name| name.starts_with("--color-") || name.starts_with("--animate-"))
    .collect();
  assert_eq!(vars, ["--animate-x", "--color-a", "--color-c", "--color-s"]);
  let frames: Vec<_> = (css.split("@keyframes ").skip(1))
    .map(|rule| &rule[..rule.find('{').unwrap()])
    .collect();
  assert_eq!(frames, ["x", "y"]);
}

#[test]
fn theme_variables_are_in_the_root_unless_referenced() {
  for import in ["", " theme(inline)", " theme(static inline)"] {
    let (doc, styles) = computed(&format!(
      "<style>@import 'tailwindcss'{import}; :root {{ --bg: red }}
            @theme inline {{ --color-bg: var(--bg); }} @theme reference {{ --color-no: blue; }}
            p {{ color: var(--color-bg); background: var(--color-no, lime); border-color: var(--color-red-500) }}</style><p></p>"
    ));
    let p = &styles[id(&doc, "p")];
    assert_eq!(&p["color"], "red");
    assert_eq!(&p["background-color"], "lime");
    assert!(p["border-top-color"].starts_with("oklch"), "{import}");
  }
}

#[test]
fn packed_tables_match_the_source() {
  use super::{tables::TEXT, text};
  assert_eq!(TEXT.properties, text::PROPERTIES);
  assert_eq!(TEXT.statics, text::STATIC);
  assert_eq!(TEXT.specs, text::SPECS);
  assert_eq!(TEXT.preflight, include_str!("preflight.css"));
  assert_eq!(TEXT.static_lines.len(), text::STATIC.lines().count());
  assert!(super::ORDER_INDEX.len() == text::ORDER.split_ascii_whitespace().count());
}

#[test]
fn variant_blocks_and_definitions_parse_apart() {
  let author = "@reference 'tailwindcss'; @custom-variant a (&:hover); @custom-variant b { &:focus { @slot; } }
        @custom-variant c { color: red } @variant d { color: red; @slot; } @variant print { color: red }
        @layer l { @variant dark { @slot; } }";
  let config = super::Config::new(&super::statements(author), GLASS).unwrap();
  let variants: Vec<_> = (config.variants.iter())
    .map(|(name, body)| (name.as_str(), body.as_str()))
    .collect();
  assert_eq!(
    variants,
    [
      ("a", "&:hover"),
      ("b", "&:focus { @slot; }"),
      ("c", "color: red"),
      ("d", "color: red; @slot;"),
    ]
  );
  // The other blocks are rules. They hold what the variant matches.
  let css = css(author, "");
  assert!(
    css.starts_with("@media print{ color: red ;}@layer l{@media (prefers-color-scheme: dark){"),
    "{css}"
  );
}

// A page with its stylesheet compiled for the classes of the page.
fn page(author: &str, html: &str) -> Document {
  Document::parse(&format!("<style>{}</style>{html}", css(author, html)))
}

#[test]
fn theme_colors_and_apply_reach_the_page() {
  let doc = page(
    r#"@import "tailwindcss";
      .select2-dropdown { @apply rounded-b-lg shadow-md; }
      @theme { --color-mint-500: oklch(0.72 0.11 178); }"#,
    r#"<div class="select2-dropdown bg-mint-500 text-mint-500 border-mint-500"></div>"#,
  );
  let style = omapp_runtime::style::styles(&doc, 800., 600.)
    .pop()
    .unwrap();
  for property in ["background-color", "color", "border-top-color"] {
    assert_eq!(style[property], "oklch(0.72 0.11 178)");
    assert!(color(&style[property]).is_some());
  }
  assert_eq!(px(&style["border-bottom-left-radius"]), 8.);
  assert_eq!(px(&style["border-bottom-right-radius"]), 8.);
  assert!(!style.contains_key("border-top-left-radius"));
  assert!(
    style["box-shadow"].contains("0 4px 6px -1px"),
    "{}",
    style["box-shadow"]
  );
}

#[test]
fn theme_tokens_apply_order_and_scoped_overrides() {
  let doc = page(
    r#"@import "tailwindcss";
      @theme {
        --color-mint-500: oklch(0.72 0.11 178);
        --color-accent: var(--color-mint-500);
        --spacing: 5px;
        --spacing-card: 23px;
        --radius-lg: 10px;
        --text-title: 2rem;
        --font-body: Helvetica;
        --font-weight-heavy: 850;
        --shadow-card: 0 2px 4px rgba(0, 0, 0, 0.25);
        --breakpoint-wide: 50rem;
      }
      .box {
        @apply rounded-b-lg bg-accent p-4;
        padding-left: 3px;
        @apply pl-2;
        color: blue !important;
        @apply text-mint-500;
        &.selected { --color-accent: #123456; }
      }"#,
    r#"<div class="box selected w-card -mt-card -mb-2 text-title font-body font-heavy shadow-card wide:w-8"></div>"#,
  );
  let style = omapp_runtime::style::styles(&doc, 799., 600.)
    .pop()
    .unwrap();
  let px = |key: &str| length(&style[key], 799., 32., 799., 600.);
  assert_eq!(style["background-color"], "#123456");
  assert_eq!(style["color"], "blue");
  assert_eq!(style["border-bottom-left-radius"], "10px");
  assert_eq!(length(&style["font-size"], 0., 16., 799., 600.), 32.);
  assert_eq!(style["font-family"], "Helvetica");
  assert_eq!(style["font-weight"], "850");
  let sides = ["top", "right", "bottom", "left"];
  assert_eq!(
    sides.map(|side| px(&format!("padding-{side}"))),
    [20., 20., 20., 10.]
  );
  assert_eq!(
    sides.map(|side| px(&format!("margin-{side}"))),
    [-23., 0., -10., 0.]
  );
  assert_eq!(px("width"), 23.);
  assert!(style["box-shadow"].contains("0 2px 4px rgba(0, 0, 0, 0.25)"));
  let wide = omapp_runtime::style::styles(&doc, 800., 600.)
    .pop()
    .unwrap();
  assert_eq!(length(&wide["width"], 800., 32., 800., 600.), 40.);
}

#[test]
fn import_is_opt_in_and_preserves_following_rules() {
  let html = "<div class='box h-4 w-4 flex'></div>";
  for import in [
    "",
    "/* @import \"tailwindcss\"; */",
    "p { content: '@import \"tailwindcss\";' }",
  ] {
    let author = format!("{import} .box {{ color: blue }}");
    assert_eq!(css(&author, html), author);
  }
  for import in ["@import \"tailwindcss\";", "@import 'tailwindcss';"] {
    let doc = page(&format!("{import} .box {{ color: blue }}"), html);
    let style = omapp_runtime::style::styles(&doc, 800., 600.)
      .pop()
      .unwrap();
    assert_eq!(px(&style["height"]), 16.);
    assert_eq!(px(&style["width"]), 16.);
    assert_eq!(style["display"], "flex");
    assert_eq!(style["color"], "blue");
  }
}

#[test]
fn classes_have_stable_order_and_respond_to_width() {
  for classes in [
    "p-8 px-4 pl-2 gap-4 gap-x-2 size-8 w-4 sm:w-8 md:w-12 lg:w-16",
    "lg:w-16 md:w-12 sm:w-8 w-4 size-8 gap-x-2 gap-4 pl-2 px-4 p-8",
  ] {
    let doc = page(
      "@import 'tailwindcss';",
      &format!("<div class='{classes}'></div>"),
    );
    for (width, expected) in [(639., 16.), (640., 32.), (768., 48.), (1024., 64.)] {
      let style = omapp_runtime::style::styles(&doc, width, 600.)
        .pop()
        .unwrap();
      let px = |key: &str| length(&style[key], 0., 16., width, 600.);
      assert_eq!(px("width"), expected);
      assert_eq!(px("height"), 32.);
      assert_eq!(
        ["top", "right", "bottom", "left"].map(|side| px(&format!("padding-{side}"))),
        [32., 16., 32., 8.]
      );
      assert_eq!(px("row-gap"), 16.);
      assert_eq!(px("column-gap"), 8.);
    }
  }
}

#[test]
fn sizes_colors_and_unknown_classes() {
  let doc = page(
    "@import 'tailwindcss';",
    "<div class='grid grid-cols-2 min-h-screen max-w-full w-1/2 h-[30px] -mt-2 mx-auto border-2 border-[#123456] rounded-xl bg-[#abcdef] text-lg font-semibold hover:hidden w-NaN w-1/0 p--4 custom'></div>",
  );
  let style = omapp_runtime::style::styles(&doc, 800., 600.)
    .pop()
    .unwrap();
  let px = |key: &str| length(&style[key], 800., 16., 800., 600.);
  assert_eq!(style["display"], "grid");
  assert_eq!(style["grid-template-columns"], "repeat(2, minmax(0, 1fr))");
  assert_eq!(style["min-height"], "100vh");
  assert_eq!(style["max-width"], "100%");
  assert_eq!(px("width"), 400.);
  assert_eq!(style["height"], "30px");
  assert_eq!(px("margin-top"), -8.);
  assert_eq!(style["margin-left"], "auto");
  assert_eq!(style["margin-right"], "auto");
  assert_eq!(style["border-left-width"], "2px");
  assert_eq!(style["border-bottom-color"], "#123456");
  assert_eq!(px("border-bottom-left-radius"), 12.);
  assert_eq!(style["background-color"], "#abcdef");
  assert_eq!(px("font-size"), 18.);
  assert_eq!(style["font-weight"], "600");
  assert_eq!(style["padding-top"], "0");
}

#[test]
fn at_rules_in_any_case_and_css_escapes_compile() {
  let doc = page(
    r#"@IMPORT "tailwindcss";
      @THEME { --color-brand: #123456; }
      .box/**/.active {
        @APPLY bg-brand p-[calc(1px_+_2px)];
        COLOR: red !/**/IMPORTANT;
        @MEDIA SCREEN/**/and (MIN-WIDTH: 500px) {
          width: 10px;
          > span { height: 20px; }
        }
        color: blue;
      }
      @unknown { .box { width: 999px; } }
      .box/**/span { height: 999px; }
      @m\65 dia (max-width: 499px) { .box { width: 5px; } }"#,
    r#"<div class="box active"><span></span></div>"#,
  );
  for (width, expected) in [(400., "5px"), (800., "10px")] {
    let styles = omapp_runtime::style::styles(&doc, width, 600.);
    let style = &styles[id(&doc, ".box")];
    assert_eq!(style["color"], "red");
    assert_eq!(style["width"], expected);
    assert_eq!(style["background-color"], "#123456");
    for side in ["top", "right", "bottom", "left"] {
      assert_eq!(px(&style[&format!("padding-{side}")]), 3.);
    }
    assert_eq!(
      styles[id(&doc, "span")].contains_key("height"),
      width >= 500.
    );
  }
}

#[test]
fn glass_tints_follow_theme_variables_and_color_utilities() {
  for dark in [false, true] {
    let doc = page(
      r#"@import 'tailwindcss';
        @theme { --color-brand: #123456; }
        @theme inline { --color-accent: var(--accent); }
        .theme { --accent: #112233; color: #fedcba; }
        .theme.dark { --color-brand: #abcdef; --accent: #654321; }
        #applied { @apply bg-glass-brand/50; }
        #reset { @apply bg-glass-brand/50 bg-white border-2 appearance-auto; }"#,
      &format!(
        "<section class='theme {}'>
          <button id=brand class='bg-glass-brand'></button>
          <button id=alpha class='bg-glass-brand/50'></button>
          <button id=inline class='bg-glass-accent'></button>
          <button id=current class='bg-glass-current/50'></button>
          <button id=applied></button>
          <button id=reset></button>
          <button id=explicit class='bg-glass-brand bg-white border-2 appearance-auto'></button>
          <button id=variant class='bg-glass-[#123abc] hover:bg-glass-brand'></button>
          <button id=hoveronly class='hover:bg-glass-brand bg-glass-interactive'></button>
          <button id=legacy class='bg-glass-blue'></button>
        </section>",
        if dark { "dark" } else { "" }
      ),
    );
    let styles = omapp_runtime::style::styles(&doc, 800., 600.);
    let brand = if dark { 0xabcdef } else { 0x123456 };
    for (selector, expected) in [
      ("#brand", (brand, 255)),
      ("#alpha", (brand, 128)),
      ("#inline", (if dark { 0x654321 } else { 0x112233 }, 255)),
      ("#current", (0xfedcba, 128)),
      ("#applied", (brand, 128)),
      ("#variant", (0x123abc, 255)),
    ] {
      let style = &styles[id(&doc, selector)];
      assert_eq!(
        style
          .get("-macos-glass-tint-color")
          .and_then(|value| color(value)),
        Some(expected),
        "{selector}, dark={dark}"
      );
      assert_eq!(
        style.get("-macos-glass").map(String::as_str),
        GLASS.then_some("regular")
      );
      if GLASS {
        assert_eq!(style["background-color"], "transparent");
        assert_eq!(style["appearance"], "none");
        assert_eq!(style["border-top-width"], "0");
      }
    }
    let legacy = &styles[id(&doc, "#legacy")];
    assert!(!legacy.contains_key("-macos-glass-tint-color"));
    assert!(!legacy.contains_key("-macos-glass"));
    for selector in ["#reset", "#explicit"] {
      let style = &styles[id(&doc, selector)];
      assert_eq!(style["background-color"], "#fff");
      assert_eq!(style["border-top-width"], "2px");
      assert_eq!(style["appearance"], "auto");
    }
    assert!(!styles[id(&doc, "#hoveronly")].contains_key("-macos-glass"));
  }
}
