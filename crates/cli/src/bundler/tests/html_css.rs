use super::*;

fn asset_name(root: &Path, path: &Path) -> Option<String> {
  Shared {
    root: root.to_owned(),
    ..Shared::default()
  }
  .asset_name(path)
}

#[test]
fn html_and_css_images_become_bundled_assets() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(
    &entry,
    "console.log(import.meta.resolve('./web/index.html'));",
  )
  .unwrap();
  fs::create_dir_all(dir.path().join("web/css")).unwrap();
  fs::create_dir_all(dir.path().join("img")).unwrap();
  fs::write(dir.path().join("img/logo.png"), b"png").unwrap();
  fs::write(dir.path().join("img/icon.svg"), b"<svg/>").unwrap();
  for name in ["clip.mp4", "clip.webm", "tone.mp3", "cues.vtt"] {
    fs::write(dir.path().join("img").join(name), b"media").unwrap();
  }
  fs::write(
    dir.path().join("web/css/style.css"),
    ".a { background: url(\"../../img/icon.svg\") }",
  )
  .unwrap();
  fs::write(
            dir.path().join("web/index.html"),
            r#"<link rel="stylesheet" href="css/style.css"><style>.b{background:url(../img/logo.png)}.c{background:url(data:image/png;base64,AA==)}</style><img src="../img/logo.png"><img src="https://example.com/x.png"><div style="background-image:url('../img/missing.png')"></div><video src="../img/clip.mp4" poster="../img/logo.png"><source src="../img/clip.webm"><track src="../img/cues.vtt"></video><audio src="../img/tone.mp3"></audio>"#,
        )
        .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  let assets: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&files["assets.json"]).unwrap();
  assert_eq!(assets.len(), 6);
  let root = dir.path().canonicalize().unwrap();
  let logo = asset_name(&root, &root.join("img/logo.png")).unwrap();
  let icon = asset_name(&root, &root.join("img/icon.svg")).unwrap();
  assert!(logo.starts_with("assets/") && logo.ends_with(".png"));
  assert_eq!(
    assets[&icon],
    dir.path().join("img/icon.svg").canonicalize().unwrap()
  );
  let page = &files["web/index.html"];
  assert_eq!(page.matches(&format!("app:///{logo}")).count(), 3);
  for name in ["clip.mp4", "clip.webm", "tone.mp3", "cues.vtt"] {
    let media = asset_name(&root, &root.join("img").join(name)).unwrap();
    assert!(page.contains(&format!("src=\"app:///{media}\"")), "{page}");
  }
  assert!(linked_css(page).contains(&format!("url(\"app:///{icon}\")")));
  assert!(
    page.contains("https://example.com/x.png") && page.contains("data:image/png;base64,AA==")
  );
  assert!(page.contains("../img/missing.png"));

  let out = dir.path().join("out");
  fs::create_dir_all(&out).unwrap();
  omapp_runtime::bundle::write(&out.join("app.bundle"), &files).unwrap();
  assert_eq!(fs::read(out.join(&logo)).unwrap(), b"png");
  let bundle = omapp_runtime::bundle::read(&out).unwrap();
  let resolved: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&bundle.files["assets.json"]).unwrap();
  assert_eq!(resolved[&logo], out.canonicalize().unwrap().join(&logo));
}

#[test]
fn page_script_asset_paths_become_bundled_assets() {
  let dir = tempfile::tempdir().unwrap();
  let app = dir.path().join("app");
  fs::create_dir_all(app.join("assets")).unwrap();
  fs::write(app.join("assets/cover.jpg"), b"jpg").unwrap();
  fs::write(app.join("assets/font.woff2"), b"woff2").unwrap();
  fs::write(dir.path().join("outside.png"), b"png").unwrap();
  fs::write(
        app.join("page.js"),
        "const o = {'/assets/cover.jpg': 1}; document.body.title = ['/assets/cover.jpg', `/assets/font.woff2`, './assets/font.woff2', '/assets/missing.png', '/../outside.png', '/assets/data.json', o].join();",
    )
    .unwrap();
  fs::write(
    app.join("index.html"),
    "<script type='module' src='./page.js'></script>",
  )
  .unwrap();
  let entry = app.join("main.js");
  fs::write(
    &entry,
    "console.log(import.meta.resolve('./index.html'), '/assets/cover.jpg');",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let root = app.canonicalize().unwrap();
  let cover = asset_name(&root, &root.join("assets/cover.jpg")).unwrap();
  let font = asset_name(&root, &root.join("assets/font.woff2")).unwrap();
  let assets: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&files["assets.json"]).unwrap();
  assert!(assets.contains_key(&cover) && assets.contains_key(&font) && assets.len() == 2);
  let output = files.values().cloned().collect::<String>();
  assert_eq!(output.matches(&format!("app:///{cover}")).count(), 1);
  assert!(output.contains(&format!("app:///{font}")));
  // A `./` string is relative to the page when it runs, not to the module, so it stays.
  for kept in [
    "./assets/font.woff2",
    "/assets/missing.png",
    "/../outside.png",
    "/assets/data.json",
    "'/assets/cover.jpg': 1",
  ] {
    assert!(output.contains(kept), "{kept}");
  }
  assert!(files["app.js"].contains("/assets/cover.jpg"));
}

#[test]
fn page_script_srcset_strings_bundle_their_files() {
  let dir = tempfile::tempdir().unwrap();
  let app = dir.path().join("app");
  fs::create_dir_all(app.join("img")).unwrap();
  fs::write(app.join("img/a.png"), b"a").unwrap();
  fs::write(app.join("img/b.png"), b"b").unwrap();
  fs::write(app.join("img/my pic.png"), b"c").unwrap();
  fs::write(
    app.join("page.js"),
    "document.createElement('img').srcset = '/img/a.png 1x, /img/b.png 2x'; console.log('/img/a.png 100w,/img/b.png 200w', '/img/a.png 1x, data:image/png;base64,AA 2x', '/img/a.png two', '/img/my pic.png', '/img/a.png,/img/b.png');",
  )
  .unwrap();
  fs::write(
    app.join("index.html"),
    "<script type='module' src='./page.js'></script>",
  )
  .unwrap();
  let entry = app.join("main.js");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let root = app.canonicalize().unwrap();
  let [a, b, pic] = ["a", "b", "my pic"]
    .map(|name| asset_name(&root, &root.join(format!("img/{name}.png"))).unwrap());
  let output = files.values().cloned().collect::<String>();
  for wanted in [
    format!("app:///{a} 1x, app:///{b} 2x"),
    format!("app:///{a} 100w,app:///{b} 200w"),
    format!(r#"\"app:///{pic}\""#),
    r#"\"/img/a.png,/img/b.png\""#.into(),
    r#"\"/img/a.png 1x, data:image/png;base64,AA 2x\""#.into(),
    r#"\"/img/a.png two\""#.into(),
  ] {
    assert!(output.contains(&wanted), "{wanted}: {output}");
  }
}

#[test]
fn page_script_stylesheets_become_bundled_sheets() {
  let dir = tempfile::tempdir().unwrap();
  let app = dir.path().join("app");
  fs::create_dir_all(app.join("themes")).unwrap();
  fs::write(app.join("themes/cover.png"), b"png").unwrap();
  fs::write(app.join("themes/base.css"), ".base { color: red }").unwrap();
  fs::write(
    app.join("themes/dark.css"),
    "@import './base.css'; body { background: url(cover.png) }",
  )
  .unwrap();
  fs::write(app.join("themes/light.css"), "body { color: black }").unwrap();
  fs::write(app.join("themes/blue.css"), "body { color: blue }").unwrap();
  fs::write(app.join("themes/broken.css"), "@import './missing.css';").unwrap();
  fs::write(
    app.join("page.js"),
    "import light from './themes/light.css?url'; document.querySelector('link').href = matchMedia('(prefers-color-scheme: dark)').matches ? '/themes/dark.css' : light; console.log('/themes/missing.css', `/themes/dark.css`, '/themes/broken.css');",
  )
  .unwrap();
  fs::write(
    app.join("index.html"),
    "<link rel=stylesheet href=themes/light.css><link rel=stylesheet href=themes/base.css><link rel='alternate stylesheet' href=themes/blue.css><script type='module' src='./page.js'></script>",
  )
  .unwrap();
  let entry = app.join("main.js");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let root = app.canonicalize().unwrap();
  let cover = asset_name(&root, &root.join("themes/cover.png")).unwrap();
  let sheets: Vec<_> = files
    .keys()
    .filter(|name| name.starts_with("sheet-"))
    .collect();
  // The sheet of an HTML link is only in its page, unless a script names it: other pages can load it then. An
  // alternate sheet is not in the page, so it has a file.
  assert_eq!(
    sheets,
    [
      "sheet-themes/blue.css",
      "sheet-themes/dark.css",
      "sheet-themes/light.css"
    ],
    "{:?}",
    files.keys().collect::<Vec<_>>()
  );
  let dark = &files["sheet-themes/dark.css"];
  assert!(
    dark.contains(".base") && dark.contains(&format!("app:///{cover}")),
    "{dark}"
  );
  let output = files.values().cloned().collect::<String>();
  assert!(
    output.contains(r#"? \"app:///themes/dark.css\" : "#)
      && output.contains(r#"console.log(\"/themes/missing.css\", \"app:///themes/dark.css\", \"/themes/broken.css\")"#)
      && output.contains(r#"$omappDefault = \"app:///themes/light.css\""#),
    "{output}"
  );
}

#[test]
fn production_optimizes_html_scripts() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("page.ts"), "const unused: string = 'UNUSED_PAGE_MARKER'; await Promise.resolve(); document.querySelector('h1').textContent = '</script>';").unwrap();
  fs::write(dir.path().join("index.html"), "<html><head><script type='preload'>const unused = 'UNUSED_PRELOAD_MARKER'; if (!process.versions.omapp) throw Error('preload');</script></head><body><h1>Hello</h1><script type='module' src='./page.ts'></script><script type='module'>const unused = 'UNUSED_INLINE_MARKER'; if (!document.querySelector('h1')) throw Error('page');</script></body></html>").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; app.whenReady().then(() => new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  let output = files.values().cloned().collect::<String>();
  for marker in [
    "UNUSED_PAGE_MARKER",
    "UNUSED_PRELOAD_MARKER",
    "UNUSED_INLINE_MARKER",
  ] {
    assert!(!output.contains(marker), "{marker}");
  }
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    0
  );
}

#[test]
fn glass_classes_work_with_nested_css_and_no_glass_import() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("style.css"), "@import './base.css';").unwrap();
  let path = dir.path().join("index.html");
  for (tailwind, classes, material) in [
    (
      true,
      "bg-glass-interactive bg-glass-blue-500 px-4 w-12 h-6",
      "regular",
    ),
    (false, "bg-glass bg-glass-interactive", "regular"),
    (false, "bg-glass-clear bg-glass-interactive", "clear"),
  ] {
    fs::write(
      dir.path().join("base.css"),
      if tailwind {
        "@import 'tailwindcss';"
      } else {
        "button{padding-left:16px;width:48px;height:24px}"
      },
    )
    .unwrap();
    fs::write(
      &path,
      format!("<link rel='stylesheet' href='./style.css'><button class='{classes}'></button>"),
    )
    .unwrap();
    let source = rooted(dir.path()).html(&path).unwrap();
    assert_eq!(linked_css(&source).contains(".px-4{"), tailwind);
    let style = omapp_runtime::style::styles(&omapp_runtime::bundle::page(&source), 800., 600.)
      .pop()
      .unwrap();
    assert_eq!(
      style.get("-macos-glass").map(String::as_str),
      cfg!(target_os = "macos").then_some(material)
    );
    assert_eq!(
      style.get("-macos-glass-interactive").map(String::as_str),
      cfg!(target_os = "macos").then_some("true")
    );
    if tailwind {
      assert_eq!(
        style
          .get("-macos-glass-tint-color")
          .and_then(|value| omapp_runtime::css::value::color::color(value)),
        omapp_runtime::css::value::color::color("oklch(62.3% 0.214 259.815)")
      );
    }
    for (property, expected) in [("padding-left", 16.), ("width", 48.), ("height", 24.)] {
      assert_eq!(
        omapp_runtime::css::value::length(&style[property], 0., 16., 800., 600.),
        expected
      );
    }
  }
}

#[test]
fn tailwind_plugins_and_configs_fail_the_build() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("index.html");
  fs::write(&path, "<link rel='stylesheet' href='./style.css'>").unwrap();
  for (css, rule) in [
    (
      "@import 'tailwindcss';\n@plugin \"@tailwindcss/typography\";",
      "@plugin \"@tailwindcss/typography\"",
    ),
    (
      "@CONFIG './tailwind.config.js';",
      "@CONFIG './tailwind.config.js'",
    ),
  ] {
    fs::write(dir.path().join("style.css"), css).unwrap();
    let error = Rc::new(Shared::default())
      .html(&path)
      .unwrap_err()
      .to_string();
    assert!(
      error.starts_with(&format!("Tailwind `{rule}` is not supported")),
      "{error}"
    );
  }
  fs::write(
    dir.path().join("style.css"),
    "p { --a: '@plugin x;' } @plugins{}",
  )
  .unwrap();
  assert!(Rc::new(Shared::default()).html(&path).is_ok());
}

#[test]
fn unknown_classes_in_apply_fail_the_build() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("index.html");
  fs::write(&path, "<link rel='stylesheet' href='./style.css'>").unwrap();
  fs::write(
    dir.path().join("style.css"),
    "@import 'tailwindcss'; @utility u-* { @apply m-1 zz; }",
  )
  .unwrap();
  let error = Rc::new(Shared::default())
    .html(&path)
    .unwrap_err()
    .to_string();
  assert!(
    error.starts_with("Cannot apply unknown utility class `zz`: "),
    "{error}"
  );
  fs::write(dir.path().join("style.css"), ".a { @apply nope; }").unwrap();
  assert!(Rc::new(Shared::default()).html(&path).is_ok());
}

#[test]
fn tailwind_compiles_nested_css_without_a_package() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("base.css"),
    "@import 'tailwindcss'; @theme { --color-mint-500: oklch(0.72 0.11 178); }",
  )
  .unwrap();
  fs::write(
    dir.path().join("style.css"),
    "@import './base.css'; div { color: #123456; @apply rounded-b-lg shadow-md; }",
  )
  .unwrap();
  let path = dir.path().join("index.html");
  fs::write(
    &path,
    "<link rel='stylesheet' href='./style.css'><div class='h-4 w-4 flex bg-mint-500'></div>",
  )
  .unwrap();
  let files: Rc<RefCell<BTreeSet<PathBuf>>> = Rc::default();
  let shared = Rc::new(Shared {
    root: dir.path().canonicalize().unwrap(),
    files: Rc::clone(&files),
    ..Shared::default()
  });
  let source = shared.html(&path).unwrap();
  let css = linked_css(&source);
  assert!(!css.contains("@import") && !css.contains("@theme"), "{css}");
  assert!(css.contains(".h-4{"));
  // `omapp dev` also watches the page, where Tailwind found the classes, and the folder for new files.
  let root = dir.path().canonicalize().unwrap();
  let watched = ["base.css", "style.css", "index.html", "*"].map(|name| root.join(name));
  assert_eq!(*files.borrow(), BTreeSet::from(watched));
  let doc = omapp_runtime::bundle::page(&source);
  let style = omapp_runtime::style::styles(&doc, 800., 600.)
    .pop()
    .unwrap();
  let px = |key: &str| omapp_runtime::css::value::length(&style[key], 0., 16., 800., 600.);
  assert_eq!(px("height"), 16.);
  assert_eq!(px("width"), 16.);
  assert_eq!(style["display"], "flex");
  assert_eq!(style["color"], "#123456");
  assert_eq!(style["background-color"], "oklch(0.72 0.11 178)");
  assert_eq!(px("border-bottom-left-radius"), 8.);
  assert!(style.contains_key("box-shadow"));
}

#[test]
fn tailwind_parts_compile_alone() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
        dir.path().join("style.css"),
        "@layer theme, base, components, utilities;\n@import 'tailwindcss/theme.css' layer(theme);\n@import \"tailwindcss/utilities\" layer(utilities);",
    )
    .unwrap();
  let path = dir.path().join("index.html");
  fs::write(
    &path,
    "<link rel='stylesheet' href='./style.css'><ul class='flex'></ul>",
  )
  .unwrap();
  let source = rooted(dir.path()).html(&path).unwrap();
  let css = linked_css(&source);
  assert!(
    css.contains("@layer utilities{.flex{display:flex;}}"),
    "{css}"
  );
  let style = omapp_runtime::style::styles(&omapp_runtime::bundle::page(&source), 800., 600.)
    .pop()
    .unwrap();
  assert_eq!(style["display"], "flex");
  assert_eq!(style["list-style-type"], "disc");
}

#[test]
fn tailwind_import_options_reach_imported_files() {
  let dir = tempfile::tempdir().unwrap();
  let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
  write(
    "app.css",
    "@import 'tailwindcss'; @theme { --color-brand: #010203; } .card { --at: '@theme' }",
  );
  write(
    "style.css",
    "@import './app.css' layer(app) prefix(tw) important theme(static) source('./x');",
  );
  let path = dir.path().join("index.html");
  write(
    "index.html",
    "<link rel='stylesheet' href='./style.css'><p class='tw:bg-brand flex'></p>",
  );
  let source = rooted(dir.path()).html(&path).unwrap();
  let css = linked_css(&source);
  assert!(
    css.contains(
      "@layer app.utilities{.tw\\:bg-brand{background-color:var(--tw-color-brand) !important;}}"
    ),
    "{css}"
  );
  assert!(css.contains("--tw-color-red-500:"), "{css}");
  assert!(css.contains("--at: '@theme'"));
  let style = omapp_runtime::style::styles(&omapp_runtime::bundle::page(&source), 800., 600.)
    .pop()
    .unwrap();
  assert_eq!(style["background-color"], "#010203");
  assert_eq!(style["display"], "block");
}

#[test]
fn referenced_tailwind_files_give_no_rules() {
  for option in ["reference", "theme(reference)"] {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write(
      "app.css",
      "/* ; */ @import 'tailwindcss'; @theme { --color-brand: #010203; --x: ';}'; }
            @layer base { @theme { --color-old: #040506; } p { margin: 9px } }
            @utility box { color: #070809; &:hover { color: red } } p { padding: 9px }
            @custom-variant on (&.on); @custom-variant off { &:not(.on) { @slot; } }",
    );
    write(
      "style.css",
      &format!(
        "@import 'tailwindcss'; @import './app.css' {option}; @theme {{ --color-new: red; }}"
      ),
    );
    let path = dir.path().join("index.html");
    write(
      "index.html",
      "<link rel='stylesheet' href='./style.css'><p class='box on on:bg-brand off:hidden border-old p-2'></p>",
    );
    let source = rooted(dir.path()).html(&path).unwrap();
    let css = linked_css(&source);
    assert!(!css.contains("9px"), "{css}");
    let style = omapp_runtime::style::styles(&omapp_runtime::bundle::page(&source), 800., 600.)
      .pop()
      .unwrap();
    assert_eq!(style["background-color"], "#010203");
    assert_eq!(style["border-top-color"], "#040506");
    assert_eq!(style["color"], "#070809");
    assert_eq!(style["display"], "block");
    let px = |key: &str| omapp_runtime::css::value::length(&style[key], 0., 16., 800., 600.);
    assert_eq!(px("padding-left"), 8.);
  }
}

#[test]
fn html_bundles_css_scripts_and_preload() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("base.css"), "h1 { color: #123456 }").unwrap();
  fs::write(
    dir.path().join("style.css"),
    "@import './base.css'; body { margin: 0 }",
  )
  .unwrap();
  fs::write(dir.path().join("page.ts"),r#"const end: string = "</script>"; if (end !== '<' + '/script>') throw Error('escape'); document.querySelector('h1').textContent = end; if(typeof process !== 'undefined') throw Error('privilege leak'); if (!(globalThis as any).preloaded) throw Error('preload');"#).unwrap();
  fs::write(dir.path().join("index.html"),"<html><head><link rel='stylesheet' href='./style.css'><script type='preload'>__omapp.contextBridge.exposeInMainWorld('preloaded', process.versions.omapp)</script></head><body><h1>Hello</h1><script type='module' src='./page.ts'></script></body></html>").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry,"import {app,BrowserWindow} from 'omapp';import html from './index.html' with {type:'text'};if(!html.includes('#123456')) throw Error('css');app.whenReady().then(()=>new BrowserWindow().loadFile('index.html'));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    0
  );
}

#[test]
fn import_attributes_give_json_sheets_and_text() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("base.css"), "h1 { color: #010203 }").unwrap();
    fs::write(
      dir.path().join("style.css"),
      "@import './base.css'; h1 { margin: 0 }",
    )
    .unwrap();
    fs::write(dir.path().join("data.json"), r#"{"name":"a","list":[1,2]}"#).unwrap();
    fs::write(dir.path().join("data.txt"), "[3]").unwrap();
    fs::write(dir.path().join("page.ts"), r#"import sheet from './style.css' with { type: 'css' };
import data from './data.json' with { type: 'json' };
import list from './data.txt' with { type: 'json' };
import text from './style.css' with { type: 'text' };
const h1 = document.querySelector('h1')!;
const before = [sheet instanceof CSSStyleSheet, document.styleSheets.length, getComputedStyle(h1).color].join();
document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
const lazy = await import('./style.css', { with: { type: 'css' } });
const result = [before, getComputedStyle(h1).color, lazy.default === sheet, data.name, data.list[1], list[0], text.startsWith('@import')].join();
if (result !== 'true,0,rgb(0, 0, 0),rgb(1, 2, 3),true,a,2,3,true') throw Error(result);"#).unwrap();
    fs::write(
      dir.path().join("index.html"),
      "<h1>Hello</h1><script type='module' src='./page.ts'></script>",
    )
    .unwrap();
    let entry = dir.path().join("app.ts");
    fs::write(&entry, "import {app,BrowserWindow} from 'omapp';import sheet from './style.css' with {type:'css'};app.whenReady().then(()=>new BrowserWindow().loadFile('index.html'));").unwrap();
    let error = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap_err();
    assert!(
      format!("{error:#}").contains("only supported in pages"),
      "{error:#}"
    );
    fs::write(&entry, "import {app,BrowserWindow} from 'omapp';app.whenReady().then(()=>new BrowserWindow().loadFile('index.html'));").unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn load_file_literals_bundle_plain_electron_pages() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
      dir.path().join("styles.css"),
      "#color { color: rgb(1, 2, 3) }",
    )
    .unwrap();
    fs::write(dir.path().join("preload.js"), "import {contextBridge} from 'electron'; contextBridge.exposeInMainWorld('versions', {electron: process.versions.electron});").unwrap();
    fs::write(dir.path().join("renderer.js"), "if (versions.electron !== '40.0.0' || getComputedStyle(document.getElementById('color')).color !== 'rgb(1, 2, 3)' || document.querySelector('script[type=\"application/json\"]').textContent !== '{}') throw Error('renderer');").unwrap();
    fs::write(dir.path().join("index.html"), "<link rel='stylesheet' href='styles.css'><script type='preload' src='./preload.js'></script><p id='color'>x</p><script type='application/json'>{}</script><script type='text/javascript' src='renderer.js'></script>").unwrap();
    let entry = dir.path().join("main.js");
    fs::write(&entry, "import {app, BrowserWindow} from 'electron'; const page = 'missing.html'; app.whenReady().then(() => { new BrowserWindow().loadFile('index.html', {hash: 'top'}); new BrowserWindow().webContents.loadFile('./index.html'); globalThis.missing = new BrowserWindow().loadFile(page).catch(() => {}); });").unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert!(
      files.contains_key("index.html")
        && files.keys().filter(|name| name.ends_with(".html")).count() == 1
    );
    let app = omapp_runtime::engine::script_source(&files, false);
    assert!(app.matches("app:///index.html").count() == 2 && app.contains("missing.html"));
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn load_file_paths_from_dirname_bundle_the_page() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("src/main");
    let renderer = dir.path().join("src/renderer");
    fs::create_dir_all(&main).unwrap();
    fs::create_dir_all(&renderer).unwrap();
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    fs::write(renderer.join("page.js"), "document.title = 'ran';").unwrap();
    fs::write(
      renderer.join("index.html"),
      "<script src='./page.js'></script>",
    )
    .unwrap();
    fs::write(main.join("about.html"), "<p>about</p>").unwrap();
    let entry = main.join("main.js");
    fs::write(&entry, "import path, {join} from 'node:path'; import {app, BrowserWindow} from 'electron'; const page = join(__dirname, '../renderer/index.html'); app.whenReady().then(() => { new BrowserWindow().loadFile(page); new BrowserWindow().loadFile(path.join(import.meta.dirname, 'about.html')); });").unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let app = omapp_runtime::engine::script_source(&files, false);
    let pages: Vec<_> = files
      .keys()
      .filter(|name| name.ends_with(".html"))
      .collect();
    assert_eq!(pages.len(), 2, "{pages:?}");
    for page in pages {
      assert!(app.contains(&format!("app:///{page}")), "{page}");
    }
    assert!(files.values().any(|page| page.contains("app:///script-")));
  }
}

#[test]
fn resolved_html_survives_relocation() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("style.css"), "h1 { color: #123456 }").unwrap();
    fs::write(nested.join("page.ts"), "if (document.querySelector('h1').textContent !== 'Hello') throw Error('page'); document.querySelector('h1').textContent = 'Loaded';").unwrap();
    fs::write(nested.join("index.html"), "<link rel='stylesheet' href='./style.css'><script type='preload'>if (!process.versions.omapp) throw Error('preload');</script><h1>Hello</h1><script type='module' src='./page.ts'></script>").unwrap();
    fs::write(
      nested.join("window.ts"),
      "export const page = import.meta.resolve('./index.html');",
    )
    .unwrap();
    let entry = dir.path().join("app.ts");
    fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; import {page} from './nested/window'; if (page !== import.meta.resolve('./nested/index.html')) throw Error('resolve'); app.whenReady().then(() => new BrowserWindow().loadFile(page));").unwrap();
    let watched = Rc::default();
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::clone(&watched),
      production,
      None,
    )
    .unwrap();
    // Four of them are the `.env` files, which don't exist.
    assert_eq!(watched.borrow().len(), 9);
    assert_eq!(
      files.keys().filter(|name| name.ends_with(".html")).count(),
      1
    );
    assert!(files["nested/index.html"].contains("#123456"));
    let output = tempfile::tempdir().unwrap();
    omapp_runtime::bundle::write(&output.path().join("app.bundle"), &files).unwrap();
    dir.close().unwrap();
    let bundle = omapp_runtime::bundle::read(output.path()).unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.validate_bundle(&files).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::load_bundle(bundle, false)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn stylesheets_cannot_close_style_or_read_other_files() {
  let dir = tempfile::tempdir().unwrap();
  let theme = dir.path().join("node_modules/theme");
  fs::create_dir_all(&theme).unwrap();
  fs::write(dir.path().join("secret.txt"), ".secret { color: red }").unwrap();
  fs::write(theme.join("base.css"), "h1 { color: #123456 }").unwrap();
  fs::write(
    theme.join("screen.css"),
    "@IMPORT './base.css'; p { color: #654321 }",
  )
  .unwrap();
  fs::write(
    theme.join("evil.css"),
    "a{}</STYLE><script type=\"preload\">__omapp.child_process.exec('touch pwned')</script><style>",
  )
  .unwrap();
  fs::write(theme.join("split.css"), "a{}<@import './tail.css';").unwrap();
  fs::write(
    theme.join("tail.css"),
    "/style><script type=\"preload\">__omapp.child_process.exec('touch pwned')</script><style>",
  )
  .unwrap();
  let page = dir.path().join("index.html");
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  fs::write(&page, "<style>@import './node_modules/theme/screen.css'; body { margin: 0 }</style><link rel='stylesheet' media='print' href='./node_modules/theme/base.css'>").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let doc = Document::parse(&files["index.html"]);
  let [style, link] =
    ["style", "link"].map(|tag| doc.nodes.iter().position(|node| node.tag == tag).unwrap());
  let style = doc.text(style);
  assert!(style.contains("#123456") && style.contains("#654321"));
  assert!(!style.contains("@IMPORT"));
  assert_eq!(
    doc.nodes[link].attrs.get("media").map(String::as_str),
    Some("print")
  );
  assert!(linked_css(&files["index.html"]).contains("#123456"));
  for (html, message) in [
    (
      "<link rel='stylesheet' href='./node_modules/theme/evil.css'>",
      "</style>",
    ),
    (
      "<style>@import './node_modules/theme/evil.css';</style>",
      "</style>",
    ),
    (
      "<link rel='stylesheet' href='./node_modules/theme/split.css'>",
      "</style>",
    ),
    ("<style>@import './secret.txt';</style>", ".css files"),
    ("<link rel='stylesheet' href='./secret.txt'>", ".css files"),
  ] {
    fs::write(&page, html).unwrap();
    let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
    assert!(format!("{error:#}").contains(message), "{html}: {error:#}");
  }
  #[cfg(unix)]
  {
    std::os::unix::fs::symlink(dir.path().join("secret.txt"), theme.join("link.css")).unwrap();
    fs::write(
      &page,
      "<link rel='stylesheet' href='./node_modules/theme/link.css'>",
    )
    .unwrap();
    let error = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap_err();
    assert!(format!("{error:#}").contains(".css files"), "{error:#}");
  }
}

#[test]
fn backslash_paths_are_root_relative_and_stay_in_the_app() {
  let dir = tempfile::tempdir().unwrap();
  let app = dir.path().join("app");
  fs::create_dir_all(app.join("img")).unwrap();
  fs::write(dir.path().join("outside.css"), "p { color: red }").unwrap();
  fs::write(dir.path().join("outside.png"), "png").unwrap();
  fs::write(app.join("img/a.png"), "png").unwrap();
  fs::write(app.join("style.css"), "p { color: #123456 }").unwrap();
  let entry = app.join("main.js");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  fs::write(
    app.join("index.html"),
    r"<link rel='stylesheet' href='\style.css'><img src='\img\a.png'><img src='\..\outside.png'>",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let page = &files["index.html"];
  assert!(linked_css(page).contains("#123456"), "{page}");
  assert!(page.contains("src=\"app:///assets/"), "{page}");
  assert!(page.contains(r"\..\outside.png"), "{page}");
  for html in [
    r"<link rel='stylesheet' href='\..\outside.css'>",
    r"<script type='module' src='\..\outside.css'></script>",
    "<style>@import '/../outside.css';</style>",
  ] {
    fs::write(app.join("index.html"), html).unwrap();
    let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
    assert!(
      format!("{error:#}").contains("outside the app folder"),
      "{html}: {error:#}"
    );
  }
}

#[test]
fn pages_keep_a_leading_newline_in_pre_and_textarea() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
        dir.path().join("index.html"),
        "<html><body><pre id=a>\n\ncode</pre><textarea id=b>\n\ntext</textarea><pre id=c>\nplain</pre></body></html>",
    )
    .unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; app.whenReady().then(() => new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  let page = Document::parse(&files["index.html"]);
  let text = |id: &str| {
    let node = (0..page.nodes.len())
      .find(|&node| page.nodes[node].attrs.get("id").map(String::as_str) == Some(id))
      .unwrap();
    page.text(node)
  };
  assert_eq!(text("a"), "\ncode");
  assert_eq!(text("b"), "\ntext");
  assert_eq!(text("c"), "plain");
}

#[test]
fn page_scripts_share_one_module_graph_per_realm() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("shared.ts"),
    "globalThis.loads = (globalThis.loads ?? 0) + 1; export const order: string[] = [];",
  )
  .unwrap();
  fs::write(dir.path().join("first.ts"), "import {order} from './shared.ts'; order.push('first'); await new Promise(resolve => setTimeout(resolve, 5)); order.push('late');").unwrap();
  fs::write(dir.path().join("index.html"), r#"<html><head><script type="preload">import {order} from './shared.ts'; order.push('preload');</script><script type="preload">import {order} from './shared.ts'; if (globalThis.loads !== 1 || order.join() !== 'preload') throw Error('preload graph ' + order);</script></head><body><script type="module" src="./first.ts"></script><script type="module">import {order} from './shared.ts'; if ([typeof compile, typeof define, typeof load, typeof setup, typeof modules, typeof chunk, typeof __omappChunk, typeof __omappCompile].some(type => type !== 'undefined')) throw Error('loader leak'); if (globalThis.loads !== 1 || order.join() !== 'first') throw Error('page graph ' + globalThis.loads + order); setTimeout(() => { if (order.join() !== 'first,late') throw Error('late ' + order); document.body.dataset.done = 'yes'; }, 20);</script></body></html>"#).unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; app.whenReady().then(() => new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert_eq!(
      files
        .keys()
        .filter(|name| name.starts_with("script-"))
        .count(),
      2
    );
    let page = Document::parse(&files["index.html"]);
    let sources: Vec<_> = (0..page.nodes.len())
      .filter(|&id| page.nodes[id].tag == "script")
      .map(|id| {
        (
          page.nodes[id].attrs.get("src").cloned(),
          page.text(id).is_empty(),
        )
      })
      .collect();
    assert_eq!(
      sources,
      [
        (Some("app:///script-1.js".into()), true),
        (None, true),
        (Some("app:///script-0.js".into()), true),
        (Some("./first.ts".into()), true),
        (None, true)
      ]
    );
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0,
      "production={production}"
    );
  }
}

#[test]
fn page_and_preload_share_immutable_dynamic_chunks() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.js");
  fs::write(&entry, "import.meta.resolve('./index.html');").unwrap();
  fs::write(dir.path().join("index.html"), "<script type='module' src='./entry.js'></script><script type='preload' src='./entry.js'></script>").unwrap();
  fs::write(
    dir.path().join("entry.js"),
    "globalThis.read=()=>import('./values.js');",
  )
  .unwrap();
  fs::write(
    dir.path().join("values.js"),
    "export const values=['SHARED_CHUNK_VALUE'];",
  )
  .unwrap();
  for maps in [false, true] {
    let files = compile_with_options(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      Options {
        production: true,
        maps,
        ..Default::default()
      },
    )
    .unwrap();
    let names: Vec<_> = files
      .iter()
      .filter(|(name, source)| name.ends_with(".js") && source.contains("SHARED_CHUNK_VALUE"))
      .collect();
    assert_eq!(names.len(), 1);
    assert_eq!(
      files
        .values()
        .filter(|source| source.contains(&format!("\"{}\"", names[0].0)))
        .count(),
      2
    );
  }
}

#[test]
fn css_imports_keep_layer_supports_and_media_conditions() {
  let dir = tempfile::tempdir().unwrap();
  for (name, rule) in [
    ("a.css", ".a{}"),
    ("b.css", ".b{}"),
    ("c.css", ".c{}"),
    ("d.css", ".d{}"),
    ("e.css", ".e{}"),
  ] {
    fs::write(dir.path().join(name), rule).unwrap();
  }
  fs::write(
        dir.path().join("style.css"),
        "@import \"./a.css\" layer(base);@import url( ./b.css ) layer;@import './c.css' supports(display: grid) screen and (min-width: 1px);@import url('./d.css') print;@import './e.css' layer(x.y) supports(not (display: nonsense));",
    )
    .unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<link rel='stylesheet' href='./style.css'>",
  )
  .unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let page = &files["index.html"];
  for expected in [
    "@layer base{.a{}}",
    "@layer{.b{}}",
    "@media screen and (min-width: 1px){@supports (display: grid){.c{}}}",
    "@media print{.d{}}",
    "@supports (not (display: nonsense)){@layer x.y{.e{}}}",
  ] {
    assert!(page.contains(expected), "{expected} in {page}");
  }
}

#[test]
fn classic_scripts_share_the_global_scope_and_run_before_modules() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().join("app");
  for folder in ["web/vendor", "src"] {
    fs::create_dir_all(root.join(folder)).unwrap();
  }
  for (name, source) in [
    (
      "web/vendor/lib.umd.js",
      "(function (root, factory) { if (typeof module === 'object' && module.exports) module.exports = factory(); else root.Lib = factory(); })(this, function () { return { answer: 42 }; });",
    ),
    (
      "web/a.js",
      "function helper() { return 'helper'; } var shared = 1; implicit = 2; order.scripts.push(document.currentScript.getAttribute('src')); Promise.resolve().then(() => order.scripts.push('then ' + document.currentScript?.getAttribute('src')));",
    ),
    (
      "web/b.js",
      "if (helper() !== 'helper' || shared !== 1 || implicit !== 2 || this !== globalThis || Lib.answer !== 42 || (function () { return this; })() !== globalThis) throw Error('classic'); try { eval('1'); throw Error('eval'); } catch (error) { if (!(error instanceof EvalError)) throw error; } order.push('classic');",
    ),
    (
      "src/main.ts",
      "const order: string[] = (globalThis as any).order; if (order.join() !== 'inline,classic') throw Error('module ' + order); order.push('module');",
    ),
    (
      "web/deferred.js",
      "order.push('deferred'); order.scripts.push(document.currentScript.getAttribute('src'));",
    ),
    ("web/style.css", "@import '/web/base.css';"),
    ("web/base.css", "#color { color: rgb(1, 2, 3) }"),
    ("web/alt.css", "#color { color: rgb(9, 9, 9) }"),
  ] {
    fs::write(root.join(name), source).unwrap();
  }
  fs::write(dir.path().join("outside.js"), "").unwrap();
  fs::write(root.join("web/index.html"), r#"<link rel="Preload  Stylesheet" href="/web/style.css"><link rel="alternate stylesheet" href="/web/alt.css"><p id="color">x</p><script type="module" src="/src/main.ts"></script><script>globalThis.order = ['inline']; order.scripts = [document.currentScript.getAttribute('src') ?? ''];</script><script src="vendor/lib.umd.js"></script><script src="a.js"></script><script src="b.js"></script><script nomodule>throw Error('nomodule');</script><script defer src="deferred.js"></script><script type="module">const link = document.querySelector('link[href="/web/style.css"]'); if (order.join() !== 'inline,classic,module,deferred' || getComputedStyle(document.getElementById('color')).color !== 'rgb(1, 2, 3)' || !link.sheet.cssRules.length || document.styleSheets.length !== 1 || document.styleSheets[0] !== link.sheet || link.hasAttribute('omapp-sheet') || document.currentScript !== null || order.scripts.join() !== ',a.js,then a.js,deferred.js') throw Error('order ' + order + ' ' + order.scripts);</script>"#).unwrap();
  let entry = root.join("main.ts");
  fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; app.whenReady().then(() => new BrowserWindow().loadFile(import.meta.resolve('./web/index.html')));").unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert!(!files.values().any(|file| file.contains("nomodule')")));
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0,
      "production={production}"
    );
  }
  fs::write(
    root.join("web/index.html"),
    r#"<script src="/../outside.js"></script>"#,
  )
  .unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap_err();
  assert!(
    error.to_string().contains("outside the app folder"),
    "{error}"
  );
}

#[test]
fn css_urls_skip_comments_and_strings_and_asset_names_are_stable() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir_all(root.join("img")).unwrap();
  fs::create_dir_all(root.join("web")).unwrap();
  fs::write(root.join("img/a.png"), b"a").unwrap();
  fs::write(root.join("img/b.png"), b"b").unwrap();
  let a = asset_name(&root, &root.join("img/a.png")).unwrap();
  let b = asset_name(&root, &root.join("img/b.png")).unwrap();
  assert_eq!(a, "assets/5e9e943b2565fff5.png");
  assert_eq!(
    asset_name(Path::new("/elsewhere"), Path::new("/elsewhere/img/a.png")).unwrap(),
    a
  );
  assert_eq!(
    app_relative(
      Path::new("/repo/app"),
      Path::new("/repo/packages/a/index.js")
    ),
    Path::new("../packages/a/index.js")
  );
  let css = urls(
    "/* url( */ .a{background:URL( '../img/a.png' )} .b::after{content:'url('} .c{background:url(../img/b.png)} .d{background:image-set(url(../img/a.png) 1x, '../img/b.png' type('image/png') 2x);content:'../img/a.png'} .e::before{content:url(../img/a.png) 'x'} .f{list-style:inside url(../img/b.png)}",
    &root.join("web"),
    &Shared {
      root: root.clone(),
      ..Shared::default()
    },
  );
  assert_eq!(
    css,
    format!(
      "/* url( */ .a{{background:URL(\"app:///{a}\")}} .b::after{{content:'url('}} .c{{background:url(\"app:///{b}\")}} .d{{background:image-set(url(\"app:///{a}\") 1x, url(\"app:///{b}\") type('image/png') 2x);content:'../img/a.png'}} .e::before{{content:url(\"app:///{a}\") 'x'}} .f{{list-style:inside url(\"app:///{b}\")}}"
    )
  );
  fs::write(root.join("web/index.html"), r#"<img srcset="../img/a.png 1x,../img/b.png, data:image/png;base64,AA== 3x"><picture><source srcset=" ../img/b.png 2x"></picture>"#).unwrap();
  let entry = root.join("app.js");
  fs::write(
    &entry,
    "console.log(import.meta.resolve('./web/index.html'));",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  let page = &files["web/index.html"];
  assert!(
    page.contains(&format!(
      "srcset=\"app:///{a} 1x,app:///{b}, data:image/png;base64,AA== 3x\""
    )) && page.contains(&format!("srcset=\" app:///{b} 2x\"")),
    "{page}"
  );
}

#[test]
fn rust_main_bundles_pages_from_the_package_root() -> Result<()> {
  let project = tempfile::tempdir()?;
  let root = project.path();
  fs::create_dir(root.join("src"))?;
  fs::create_dir(root.join("ui"))?;
  let entry = root.join("src/main.rs");
  fs::write(&entry, "fn main() {}")?;
  fs::write(
    root.join("package.json"),
    r#"{"type":"rust","name":"my-app","pages":["ui/main.html"],"preload":"src/preload.ts"}"#,
  )?;
  fs::write(
    root.join("src/preload.ts"),
    "export const answer = () => 42",
  )?;
  fs::write(
    root.join("ui/main.html"),
    "<h1></h1><script type='module' src='page.ts'></script>",
  )?;
  fs::write(
    root.join("ui/page.ts"),
    "import {answer} from '../src/preload'; document.querySelector('h1').textContent = String(answer());",
  )?;
  for production in [false, true] {
    let tracked = Rc::default();
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::clone(&tracked),
      production,
      None,
    )?;
    assert!(!files.contains_key("app.js"));
    assert!(files["ui/main.html"].contains("app:///script-"));
    assert!(files["package.json"].contains("my-app"));
    assert!(
      tracked
        .borrow()
        .contains(&root.join("ui/page.ts").canonicalize()?)
    );
  }
  fs::write(
    root.join("package.json"),
    r#"{"type":"rust","name":"my-app","main":"src/main.rs"}"#,
  )?;
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None)?;
  assert_eq!(files.keys().collect::<Vec<_>>(), ["package.json"]);
  Ok(())
}

#[test]
fn fallback_page_names_do_not_collide() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("a b.html"), "<p>spaced-page</p>").unwrap();
  fs::write(dir.path().join("page-0.html"), "<p>named-page</p>").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(
    &entry,
    "globalThis.pages = [import.meta.resolve('./a b.html'), import.meta.resolve('./page-0.html')];",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  for marker in ["spaced-page", "named-page"] {
    assert!(
      files
        .iter()
        .any(|(name, source)| name.ends_with(".html") && source.contains(marker)),
      "{marker}"
    );
  }
}

#[test]
fn package_marks_system_web_views_of_app_code() {
  for (page, html, main, webview) in [
    ("document.createElement('iframe')", "", "", true),
    ("el.innerHTML = `<iframe src=${url}>`", "", "", true),
    (
      "",
      "",
      "import {WebContentsView as View} from 'omapp'; View;",
      true,
    ),
    ("import 'lib'", "", "", false),
    ("import 'embed'", "", "", true),
    ("const text = 'an iframe'", "", "", false),
    ("", "<iframe src=https://example.com></iframe>", "", true),
    (
      "",
      "",
      "import {app} from 'omapp'; import 'electron'; app;",
      false,
    ),
    ("", "<script src=old.js></script>", "", true),
    (
      "",
      "<script>document.createElement('iframe')</script>",
      "",
      true,
    ),
  ] {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("node_modules/lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(lib.join("package.json"), "{}").unwrap();
    // A package counts only with a JSX call that makes the frame, not with a table of tag names.
    fs::write(
      lib.join("index.js"),
      "globalThis.tags = ['iframe']; document.createElement('iframe');",
    )
    .unwrap();
    let embed = dir.path().join("node_modules/embed");
    fs::create_dir_all(&embed).unwrap();
    fs::write(embed.join("package.json"), "{}").unwrap();
    fs::write(
      embed.join("index.js"),
      "export const Embed = () => jsx('iframe', {});",
    )
    .unwrap();
    fs::write(dir.path().join("page.ts"), page).unwrap();
    fs::write(
      dir.path().join("old.js"),
      "document.body.innerHTML = '<iframe>';",
    )
    .unwrap();
    fs::write(
      dir.path().join("index.html"),
      format!("{html}<script type=module src=page.ts></script>"),
    )
    .unwrap();
    let entry = dir.path().join("app.ts");
    fs::write(&entry, format!("{main}import.meta.resolve('./index.html')")).unwrap();
    let cache = Rc::new(Cache::default());
    for _ in 0..2 {
      let files = compile(
        &entry,
        Realm::Main,
        None,
        Rc::default(),
        false,
        Some(cache.clone()),
      )
      .unwrap();
      let package = files["package.json"].as_str();
      assert_eq!(
        package.contains(r#""webview":true"#),
        webview,
        "{page}{html}{main}"
      );
    }
  }
}

#[test]
fn referenced_legacy_variant_definitions_apply() {
  let dir = tempfile::tempdir().unwrap();
  let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
  write(
    "app.css",
    "@import 'tailwindcss'; @variant pin { &.pin { @slot; } } p { padding: 9px }",
  );
  write(
    "style.css",
    "@import 'tailwindcss'; @import './app.css' reference;",
  );
  let path = dir.path().join("index.html");
  write(
    "index.html",
    "<link rel='stylesheet' href='./style.css'><p class='pin pin:hidden'></p>",
  );
  let source = rooted(dir.path()).html(&path).unwrap();
  assert!(!linked_css(&source).contains("9px"));
  let style = omapp_runtime::style::styles(&omapp_runtime::bundle::page(&source), 800., 600.)
    .pop()
    .unwrap();
  assert_eq!(style["display"], "none");
}

#[test]
fn classic_scripts_with_bad_syntax_warn_in_dev_and_fail_the_build() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<script src=\"old.js\"></script>",
  )
  .unwrap();
  fs::write(dir.path().join("old.js"), "var a = 1;\nvar b = ;\n").unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, "import {app, BrowserWindow} from 'omapp'; app.whenReady().then(() => new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert!(files.values().any(|text| text.contains("var b = ;")));
  let error = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap_err();
  let message = format!("{error:#}");
  assert!(message.contains("old.js:2:9]"), "{message}");
}

#[test]
fn commonjs_app_code_runs_in_main_preload_and_page() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("package.json"), r#"{"main":"main.js"}"#).unwrap();
    fs::write(
      dir.path().join("util.js"),
      "module.exports = {twice: value => value * 2};",
    )
    .unwrap();
    fs::write(dir.path().join("preload.js"), "const {contextBridge} = require('electron'); const {twice} = require('./util'); contextBridge.exposeInMainWorld('api', {answer: twice(21)});").unwrap();
    fs::write(dir.path().join("renderer.js"), "import {twice} from './util.js'; import page from './page.cjs'; if (api.answer !== 42 || twice(2) !== 4 || page !== 'page') throw Error('renderer');").unwrap();
    fs::write(
      dir.path().join("page.cjs"),
      "module.exports = require('./util').twice ? 'page' : '';",
    )
    .unwrap();
    fs::write(
      dir.path().join("index.html"),
      "<p>x</p><script type='module' src='./renderer.js'></script>",
    )
    .unwrap();
    fs::write(dir.path().join("window.cjs"), "const path = require('node:path'); exports.create = BrowserWindow => new BrowserWindow({webPreferences: {preload: path.join(__dirname, 'preload.js')}});").unwrap();
    let entry = dir.path().join("main.js");
    fs::write(&entry, "const {app, BrowserWindow} = require('electron'); const path = require('path'); const {create} = require('./window.cjs'); if (typeof module.exports !== 'object' || !__filename.endsWith('main.js')) throw Error('main'); app.whenReady().then(() => create(BrowserWindow).loadFile(path.join(__dirname, 'index.html'))); module.exports = {};").unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert!(files.contains_key("index.html"));
    let app = omapp_runtime::engine::script_source(&files, false);
    assert!(app.contains("app:///index.html"), "production={production}");
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0,
      "production={production}"
    );
  }
}

#[test]
fn css_modules_scope_classes_and_export_them() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    ("shared.module.css", ".shared { margin: 0 }"),
    (
      "x.module.css",
      ".button { color: red } .button:hover .icon, :global(.page) .title { color: blue } :global .free .also { x: y } #main { x: y } .base { x: y } .primary { composes: base; composes: shared from './shared.module.css'; composes: plain from global; color: green } @keyframes spin { from { opacity: 0 } } .spin { animation: spin 1s linear } [data-x='.no'] { x: y }",
    ),
    (
      "app.js",
      "import styles, {button, primary} from './x.module.css'; const sheet = [...document.querySelectorAll('style')].map(style => style.textContent).join('\\n'); globalThis.result = JSON.stringify({styles, button, primary, sheet});",
    ),
  ] {
    fs::write(dir.path().join(path), source).unwrap();
  }
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    let host = Rc::new(RefCell::new(omapp_runtime::host::Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      omapp_runtime::render::Page {
        doc: Document::parse("<head></head><body></body>"),
        dirty: false,
        ..Default::default()
      },
    );
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      host,
      omapp_runtime::engine::Role::Renderer(1),
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    let result: Value = serde_json::from_str(&engine.eval("result", "test").unwrap()).unwrap();
    let styles = &result["styles"];
    let button = styles["button"].as_str().unwrap();
    assert!(button.starts_with("_button_"), "{result}");
    assert_eq!(result["button"], styles["button"]);
    let primary: Vec<_> = result["primary"].as_str().unwrap().split(' ').collect();
    assert_eq!(primary.len(), 4, "{result}");
    assert!(primary[0].starts_with("_primary_") && primary[1].starts_with("_base_"));
    assert!(primary[2].starts_with("_shared_") && primary[3] == "plain");
    assert!(styles.get("page").is_none() && styles.get("free").is_none());
    assert!(styles["main"].as_str().unwrap().starts_with("_main_"));
    let sheet = result["sheet"].as_str().unwrap();
    for part in [
      &format!(".{button}:hover ."),
      " .page ",
      ".free .also",
      "@keyframes _spin_",
      "animation: _spin_",
      "[data-x='.no']",
      "._shared_",
    ] {
      assert!(sheet.contains(part), "{part} in {sheet}");
    }
    assert!(!sheet.contains("composes"), "{sheet}");
  }
}

#[test]
fn inline_event_attributes_run_with_the_scope_of_the_spec() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("index.html"), "<html><head><title>T</title></head><body onload=\"window.loaded = this === window\"><form><input name=q><button id=b onclick=\"window.out = [elements.length, id, URL.startsWith('app:'), event.type].join(); return false\">x</button></form><svg><rect id=r onclick='window.svg = id'></rect></svg></body></html>").unwrap();
    let entry = dir.path().join("main.js");
    fs::write(&entry, r#"
      import {app, BrowserWindow} from 'electron';
      app.whenReady().then(async () => {
        const win = new BrowserWindow();
        await win.loadFile('index.html');
        const text = await win.webContents.executeJavaScript("try { const b = document.getElementById('b'); const kept = b.dispatchEvent(new MouseEvent('click', {cancelable: true})); document.getElementById('r').dispatchEvent(new MouseEvent('click')); window.dispatchEvent(new Event('load')); [out, kept, svg, loaded, b.getAttribute('onclick').length > 0].join() } catch (error) { String(error) }");
        app.exit(text === "2,b,true,click,false,r,true,true" ? 7 : 8);
      });
    "#).unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      7,
      "production={production}"
    );
    fs::write(
      dir.path().join("index.html"),
      "<p onclick=\"a}); globalThis.x = (1\">x</p>",
    )
    .unwrap();
    let result = compile(&entry, Realm::Main, None, Rc::default(), production, None);
    assert_eq!(result.is_err(), production);
  }
}

#[test]
fn sheets_with_made_up_names_get_their_own_files() {
  let dir = tempfile::tempdir().unwrap();
  // A space can't be in an app URL, so these sheets get made-up names.
  fs::write(dir.path().join("a b.css"), "body { color: red }").unwrap();
  fs::write(dir.path().join("c d.css"), "body { color: blue }").unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<link rel=stylesheet href='a b.css'><link rel='alternate stylesheet' href='a b.css'><link rel='alternate stylesheet' href='c d.css'>",
  )
  .unwrap();
  let entry = dir.path().join("main.js");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let sheets: Vec<_> = files
    .iter()
    .filter(|(name, _)| name.starts_with("sheet-"))
    .map(|(_, text)| text.contains("red"))
    .collect();
  assert_eq!(
    sheets,
    [true, false],
    "{:?}",
    files.keys().collect::<Vec<_>>()
  );
}

#[test]
fn css_modules_take_comments_out_first() {
  let (text, names) = super::super::css::css_module(
    "/* Don't wrap */ .title { x: y } /* tablet */ @media (min-width: 37.5em) { .a/* it's */.b { margin: 1px/**/2px } } /* Turn */ @keyframes spin { 12.5% { opacity: 0 } } .spin { /* turn */ animation: spin 1s; background: url(//host/*/a.png), url('/*.png') } .c { /* add */ composes: title }",
    "h",
  )
  .unwrap();
  let locals: Vec<_> = names
    .iter()
    .map(|(name, list)| (name.as_str(), list.len()))
    .collect();
  assert_eq!(
    locals,
    [("title", 1), ("a", 1), ("b", 1), ("spin", 1), ("c", 2)],
    "{text}"
  );
  for part in [
    "._title_h {",
    "@media (min-width: 37.5em)",
    "._a_h._b_h {",
    "margin: 1px 2px",
    "@keyframes _spin_h",
    "12.5% {",
    "animation: _spin_h 1s",
    "url(//host/*/a.png), url('/*.png')",
  ] {
    assert!(text.contains(part), "{part} in {text}");
  }
}

#[test]
fn css_imports_can_have_a_semicolon_in_the_url() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().canonicalize().unwrap().join("app.css");
  fs::write(path.with_file_name("a;b.css"), ".b { x: y }").unwrap();
  for import in [
    "'./a;b.css'",
    "url(\"./a;b.css\")",
    "url(./a;b.css)",
    "'./a;b.css' /* don't; */",
  ] {
    fs::write(&path, format!("@import {import}; .a {{ x: y }}")).unwrap();
    let text = css(&path, None, &mut Vec::new(), &Shared::default()).unwrap();
    assert!(
      text.contains(".b { x: y }") && text.contains(".a { x: y }"),
      "{text}"
    );
  }
  fs::write(
    &path,
    "@import url('ftp://fonts.test/css2?family=Inter:wght@400;700&display=swap');",
  )
  .unwrap();
  let error = css(&path, None, &mut Vec::new(), &Shared::default()).unwrap_err();
  assert!(
    format!("{error:#}")
      .contains("can be imported: ftp://fonts.test/css2?family=Inter:wght@400;700&display=swap"),
    "{error:#}"
  );
}

#[test]
fn css_modules_compose_the_classes_of_composed_classes() {
  use super::super::css::Composed;
  let (_, names) = super::super::css::css_module(
    ".base { x: y } .button { composes: base; composes: far from './far.module.css' } .primary { composes: button base } .one { composes: two } .two { composes: one }",
    "h",
  )
  .unwrap();
  let lists: Vec<_> = names
    .iter()
    .map(|(_, list)| {
      let names: Vec<_> = list
        .iter()
        .map(|composed| match composed {
          Composed::Name(name) | Composed::Imported(_, name) => name.as_str(),
        })
        .collect();
      names.join(" ")
    })
    .collect();
  assert_eq!(
    lists,
    [
      "_base_h",
      "_button_h _base_h far",
      "_primary_h _button_h _base_h far",
      "_one_h _two_h",
      "_two_h _one_h",
    ]
  );
}

#[test]
fn page_urls_can_have_a_query_and_percent_escapes() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  for (name, source) in [
    ("my logo.png", "png"),
    ("50%25.png", "png"),
    ("my font.woff", "font"),
    ("my theme.css", ".theme { x: y }"),
    (
      "style.css",
      "@import 'my%20theme.css?v=2#x'; @font-face { font-family: a; src: url(my%20font.woff) } .styled { x: y }",
    ),
    ("app.js", "console.log('SCRIPT_MARKER')"),
    (
      "main.js",
      "console.log(import.meta.resolve('./index.html'));",
    ),
    (
      "index.html",
      "<link rel=stylesheet href='style.css?v=2'><img src='my%20logo.png'><img src='/50%25.png'><script src='/app.js?v=2#x'></script>",
    ),
  ] {
    fs::write(root.join(name), source).unwrap();
  }
  let files = compile(
    &root.join("main.js"),
    Realm::Main,
    None,
    Rc::default(),
    true,
    None,
  )
  .unwrap();
  assert!(files.values().any(|text| text.contains("SCRIPT_MARKER")));
  let page = &files["index.html"];
  assert!(linked_css(page).contains(".styled"), "{page}");
  assert!(linked_css(page).contains(".theme"), "{page}");
  for name in ["my logo.png", "50%25.png"] {
    let asset = asset_name(&root, &root.join(name)).unwrap();
    assert!(page.contains(&asset), "{name} in {page}");
  }
  let font = asset_name(&root, &root.join("my font.woff")).unwrap();
  assert!(linked_css(page).contains(&font), "{page}");
}

#[test]
fn pages_share_the_chunk_of_a_classic_script_file() {
  let dir = tempfile::tempdir().unwrap();
  let scripts = "<script src=vendor.js></script><script>var INLINE_MARKER</script><script src=vendor.js></script>";
  for (name, source) in [
    ("vendor.js", "globalThis.VENDOR_MARKER = 1;"),
    ("a.html", scripts),
    ("b.html", scripts),
    (
      "main.js",
      "console.log(import.meta.resolve('./a.html'), import.meta.resolve('./b.html'));",
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  for production in [false, true] {
    let files = compile(
      &dir.path().join("main.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    let count = |text: &str| files.values().filter(|file| file.starts_with(text)).count();
    assert_eq!(count("globalThis.VENDOR_MARKER"), 1);
    assert_eq!(count("var INLINE_MARKER"), 2);
    let vendor = files
      .iter()
      .find(|(_, file)| file.starts_with("globalThis.VENDOR_MARKER"))
      .unwrap()
      .0;
    // Each page names the chunk for both elements.
    let uses: Vec<_> = files
      .values()
      .map(|file| file.matches(vendor).count())
      .filter(|&count| count > 0)
      .collect();
    assert_eq!(uses, [2, 2]);
  }
}
