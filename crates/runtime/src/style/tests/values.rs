use super::*;

#[test]
fn custom_property_initial_uses_the_var_fallback() {
  let doc = Document::parse(
    "<style>section{--ink:#f00;--background:#fff}.corner{background-color:var(--ink,var(--background))}#reset{--ink:initial}#inherit{--ink:unset}</style><section><div id=reset class=corner><span class=corner></span></div><div id=inherit class=corner></div></section>",
  );
  let styles = styles(&doc, 800., 600.);
  assert_eq!(styles[element(&doc, "#reset")]["background-color"], "#fff");
  assert_eq!(styles[element(&doc, "span")]["background-color"], "#fff");
  assert!(!styles[element(&doc, "#reset")].contains_key("--ink"));
  assert_eq!(
    styles[element(&doc, "#inherit")]["background-color"],
    "#f00"
  );
}

#[test]
fn keywords_from_var_fallbacks_act_on_the_custom_property() {
  let mut doc = Document::parse(
    "<style>@property --n{syntax:'*';inherits:false}@property --r{syntax:'<color>';inherits:true;initial-value:red}#p{--x:red;--n:red;--r:lime}#a{--x:var(--no,initial);color:var(--x,blue)}#b{--x:var(--no, inherit );color:var(--x,blue)}#c{--n:var(--no,inherit);color:var(--n,blue)}#d{--n:var(--no,unset);color:var(--n,blue)}#e{--r:var(--no,initial);color:var(--r)}</style><div id=p><i id=a></i><i id=b></i><i id=c></i><i id=d></i><i id=e></i></div>",
  );
  let all = styles(&doc, 800., 600.);
  for (id, color) in [
    ("#a", "blue"),
    ("#b", "red"),
    ("#c", "red"),
    ("#d", "blue"),
    ("#e", "rgb(255, 0, 0)"),
  ] {
    assert_eq!(all[element(&doc, id)]["color"], color, "{id}");
  }
  // A new value of the parent reaches the children that take it.
  let [p, b, c] = ["#p", "#b", "#c"].map(|id| element(&doc, id));
  let (mut cache, mut last) = (StyleCache::default(), None);
  for ink in ["red", "green", "yellow"] {
    let source = format!("--x:{ink};--n:{ink}");
    doc.nodes[p].attrs.set("style", &source);
    let context = StyleContext {
      previous: last.take(),
      ..Default::default()
    };
    let new = compute_styles(
      &doc,
      800.,
      600.,
      None,
      &mut HashMap::new(),
      &mut cache,
      Some(&context),
    );
    cache.finish();
    for id in [b, c] {
      assert_eq!(new.values[id].get(Prop::COLOR), Some(ink));
    }
    last = Some(Rc::new(new));
  }
}

#[test]
fn registered_properties_of_any_syntax_can_be_empty() {
  let doc = Document::parse(
    "<style>@property --x{syntax:'*';inherits:true}@property --y{syntax:'*';inherits:false;initial-value:red}#p{--x:red}#c{--x:;--y:;margin-left:1px var(--x,);width:calc(1px var(--y))}#c::before{content:'a' var(--x,'b') var(--y,'c')}</style><div id=p><div id=c></div></div>",
  );
  let c = &styles(&doc, 800., 600.)[element(&doc, "#c")];
  assert_eq!(c.get("--x").map(String::as_str), Some(""));
  assert_eq!(c.get("--y").map(String::as_str), Some(""));
}

// The values are from Chrome 156.
#[test]
fn if_takes_the_first_branch_whose_test_is_true() {
  let doc = Document::parse(
    "<style>#a{--c:red;--empty:;color:if(style(--c: red): rgb(0, 128, 0); else: blue);width:if(media(width > 100px): 50px; else: 10px);height:if(media(width < 100px): 50px);margin-left:if(style(--c): 3px; else: 4px);margin-top:if(not style(--c: red): 1px; style(--c: red) and media(width > 1px): 2px);padding-left:if(supports(display: grid): 5px; else: 6px);padding-top:if(else: 7px);padding-right:if(style(--zz): 8px);--x:if(style(--zz): 8px);--t:if(style(--c:red):1px;);--u:if(style(--c:red):1px; else: 2px; else: 3px);--v:IF(style(--c: red): up);--k:if(style(--c: rgb(255,0,0)): rgb; else: no);--o:if((style(--c)): paren; else: no);--q:if(style(--c) or media(print): or; else: no);--e:if(style(--empty): e; else: noe);--s:x if(style(--c:red): a b) y;--g:if(media(print): p; media(screen): s; else: n);border-left:if(style(--c: red): 2px solid) red}#b{width:calc(if(style(--c: red): 3px) + var(--d, 1px))}</style><div id=a><p id=b></p></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let a = &styles[element(&doc, "#a")];
  for (name, value) in [
    ("color", "rgb(0, 128, 0)"),
    ("width", "50px"),
    ("margin-left", "3px"),
    ("margin-top", "2px"),
    ("padding-left", "5px"),
    ("padding-top", "7px"),
    ("--x", ""),
    ("--t", "1px"),
    ("--u", "1px"),
    ("--v", "up"),
    ("--k", "no"),
    ("--o", "paren"),
    ("--q", "or"),
    ("--e", "e"),
    ("--s", "x a b y"),
    ("--g", "n"),
    ("border-left-width", "2px"),
    ("border-left-color", "red"),
  ] {
    assert_eq!(a.get(name).map(String::as_str), Some(value), "{name}");
  }
  assert!(!a.contains_key("height") && !a.contains_key("padding-right"));
  assert_eq!(styles[element(&doc, "#b")]["width"], "calc(3px + 1px)");
  for (value, valid) in [
    ("if(style(--x): red)", true),
    ("if(style(--x): red;)", true),
    ("if(else: red)", true),
    ("if(foo(): red)", true),
    ("if((width>1px): red)", true),
    ("if(style(--x):)", true),
    ("if(style(--x): red; else: blue; style(--y): green)", true),
    ("if(style(--x) red)", false),
    ("if()", false),
    ("if(;)", false),
    ("if(foo: 1px; else: 2px)", false),
    ("if(style(--x) and style(--y) or style(--z): red)", false),
  ] {
    assert_eq!(
      crate::css::value::grammar::supports("color", value),
      Some(valid),
      "{value}"
    );
  }
}

#[test]
fn if_media_follows_the_viewport() {
  let doc = Document::parse(
    "<style>div{width:if(media(width > 500px): 50px; else: 10px);--m:if(media(width > 500px): wide)}</style><div></div>",
  );
  let (mut sheets, mut cache) = (HashMap::new(), StyleCache::default());
  let div = element(&doc, "div");
  for (width, value, var) in [
    (800., "50px", Some("wide")),
    (400., "10px", None),
    (900., "50px", Some("wide")),
  ] {
    let computed = compute_styles(&doc, width, 600., None, &mut sheets, &mut cache, None);
    assert_eq!(computed.values[div].get(Prop::WIDTH), Some(value));
    assert_eq!(
      crate::style::vars::var(&computed.vars[div], Prop::new("--m"))
        .map(|value| &**value)
        .filter(|value| !value.is_empty()),
      var
    );
  }
}

// The values are from Chrome 156.
#[test]
fn functions_of_function_rules_compute_their_result() {
  let doc = Document::parse(
    "<style>@function --double(--x <length>) returns <length> { result: calc(var(--x) * 2); }
@function --pick(--a, --b: 9px) { --l: var(--b); result: var(--l); }
@function --wide() { result: narrow; @media (width > 100px) { result: wide; } }
@function --bad(--x <length>) returns <length> { result: var(--x); }
@function --nores() { --q: 1; }
@function --ctx() { result: var(--c); }
@function --cond(--k) { result: if(style(--k: 1): one; else: other); }
@function --list(--a) { result: var(--a); }
@function --rec() { result: --rec(); }
@function --ty(--x <number>: 3) returns <number> { result: var(--x); }
#a{--c: ctx; width: --double(5px); height: --pick(1px); --p: --pick(1px, 2px); --w: --wide(); --b: --bad(red); --n: --nores(); --x: --ctx(); --k1: --cond(1); --k2: --cond(2); --li: --list({a, b}); --r: --rec(); --u: --undefined(1); --t: --ty(); --tt: --ty(4)}</style><div id=a></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let a = &styles[element(&doc, "#a")];
  for (name, value) in [
    ("width", Some("10px")),
    ("height", Some("9px")),
    ("--p", Some("2px")),
    ("--w", Some("wide")),
    ("--b", None),
    ("--n", None),
    ("--x", Some("ctx")),
    ("--k1", Some("one")),
    ("--k2", Some("other")),
    ("--li", Some("a, b")),
    ("--r", None),
    ("--u", None),
    ("--t", Some("3")),
    ("--tt", Some("4")),
  ] {
    assert_eq!(a.get(name).map(String::as_str), value, "{name}");
  }
}

// Like Chrome 156, each element and property has its own value, a key shares one, and a custom property keeps the
// text.
#[test]
fn random_gives_each_element_its_own_value() {
  let doc = Document::parse(
    "<style>div{width:random(0px, 100px);height:random(0px, 100px);margin-right:random(--k, 0px, 100px);margin-top:random(--k, 0px, 100px);padding-left:random(fixed 0.5, 0px, 100px);order:round(random(1, 10));--v:random(1, 10);margin-left:calc(var(--v) * 1px)}</style><div></div><div></div><div></div><div></div>",
  );
  let (mut sheets, mut cache) = (HashMap::new(), StyleCache::default());
  let divs: Vec<usize> = (0..doc.nodes.len())
    .filter(|&id| doc.nodes[id].tag == "div")
    .collect();
  let first = compute_styles(&doc, 800., 600., None, &mut sheets, &mut cache, None);
  let get = |id: usize, prop: &str| first.values[id].get(Prop::new(prop)).unwrap().to_owned();
  let widths: std::collections::HashSet<_> = divs.iter().map(|&id| get(id, "width")).collect();
  assert!(widths.len() > 1);
  assert_ne!(get(divs[0], "width"), get(divs[0], "height"));
  for &id in &divs {
    let width = get(id, "width");
    let number: f64 = width.strip_suffix("px").unwrap().parse().unwrap();
    assert!((0. ..100.).contains(&number), "{width}");
    assert_eq!(get(id, "margin-right"), get(divs[0], "margin-top"));
    assert_eq!(get(id, "padding-left"), "50px");
    assert!(!get(id, "margin-left").contains("random("));
    assert_eq!(
      crate::style::vars::var(&first.vars[id], Prop::new("--v")).map(|value| &**value),
      Some("random(1, 10)")
    );
  }
  let again = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut sheets,
    &mut StyleCache::default(),
    None,
  );
  assert_eq!(first.values, again.values);
  for (value, valid) in [
    ("random(0px, 1px)", true),
    ("random(auto, 0px, 1px)", true),
    ("random(0px)", false),
    ("random(0px, 1s)", false),
    ("random(--a --b, 0px, 1px)", false),
  ] {
    assert_eq!(
      crate::css::value::grammar::supports("width", value),
      Some(valid),
      "{value}"
    );
  }
}

// Like Chrome 156, the custom property keeps the text and the element that uses it counts.
#[test]
fn sibling_index_in_a_custom_property_counts_where_it_is_used() {
  let doc = Document::parse(
    "<style>ul{--s:sibling-index()} li{order:var(--s)} #x{--s:sibling-index()} #x{z-index:var(--s)}</style><i></i><ul><li></li><li></li><li id=l3></li></ul><b></b><b id=x></b>",
  );
  let styles = styles(&doc, 800., 600.);
  let l3 = &styles[element(&doc, "#l3")];
  assert_eq!(l3["order"], "3");
  assert_eq!(l3["--s"], "sibling-index()");
  assert_eq!(styles[element(&doc, "#x")]["z-index"], "4");
}

#[test]
fn a_stronger_transition_shorthand_resets_the_longhands() {
  let doc = Document::parse(
    r#"<style>
            div { transition-property: transform; transition-duration: 1s; }
            #c { transition: opacity 2s; transition-duration: 3s; }
        </style><div id="a" style="transition: none"></div><div id="b"></div><div id="c"></div>"#,
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let style = |selector| &computed.values[element(&doc, selector)];
  assert_eq!(style("#a").get(Prop::TRANSITION), Some("none"));
  assert_eq!(style("#a").get(Prop::TRANSITION_PROPERTY), None);
  assert_eq!(
    style("#b").get(Prop::TRANSITION_PROPERTY),
    Some("transform")
  );
  assert_eq!(style("#c").get(Prop::TRANSITION), Some("opacity 2s"));
  assert_eq!(style("#c").get(Prop::TRANSITION_DURATION), Some("3s"));
  assert_eq!(style("#c").get(Prop::TRANSITION_PROPERTY), None);
}

#[test]
fn relative_and_mixed_colors_resolve_with_current_color() {
  let doc = Document::parse(
    r#"<style>
            .item { color: hsl(from red h s l); border-color: color-mix(in srgb, currentColor 50%, transparent); background-color: oklch(from CurrentColor l c h / 0.5); }
            .item span { color: color-mix(in srgb, currentColor, white); fill: lab(from currentcolor l a b); --mix-color: color-mix(in srgb, red, blue); }
        </style><div class="item"><span>text</span></div>"#,
  );
  let computed = styles(&doc, 800., 600.);
  let item = element(&doc, ".item");
  let span = element(&doc, "span");
  assert_eq!(
    [
      &computed[item]["color"],
      &computed[item]["border-top-color"],
      &computed[item]["background-color"],
      &computed[span]["color"],
      &computed[span]["fill"]
    ],
    [
      "color(srgb 1 0 0)",
      "color(srgb 1 0 0 / 0.5)",
      "oklch(0.627955 0.257683 29.2339 / 0.5)",
      "color(srgb 1 0.5 0.5)",
      "lab(68.6724 49.4694 23.9289)"
    ]
  );
  assert_eq!(
    computed[span]["--mix-color"],
    "color-mix(in srgb, red, blue)"
  );
}

#[test]
fn declaration_tokens_preserve_strings_blocks_and_priority() {
  let style = declarations(
    r#"/* leading ; } */ COLOR: red ! /* priority */ IMPORTANT;
            color: blue; p\61 dding: 2px /* gap */ 4px;
            --Case: { key: [a;b]; nested: fn(";}"); };
            --case: "/* text */;escaped\"}";
            --tokens: one/**/two;
            content: "!important"; width: calc(10px /* math */ + 2px);"#,
  );
  assert_eq!(&style["color"], "red !important");
  assert_eq!(&style["padding-top"], "2px");
  assert_eq!(&style["padding-right"], "4px");
  assert_eq!(&style["--Case"], r#"{ key: [a;b]; nested: fn(";}"); }"#);
  assert_eq!(&style["--case"], r#""/* text */;escaped\"}""#);
  assert_eq!(&style["--tokens"], "one/**/two");
  assert_eq!(&style["content"], r#""!important""#);
  assert_eq!(length(&style["width"], 0., 16., 800., 600.), 12.);
}

#[test]
fn invalid_declarations_recover_at_the_next_property() {
  let style = declarations(
    "color: red; broken; width: ]; height: 7px; content: \"bad\n; \
             padding: 3px; background: url(bad\"url); margin: 4px; \
             @unknown { color: blue; } border-width: 2px; \
             color: green !important extra; opacity:; --empty:;",
  );
  assert_eq!(&style["color"], "red");
  assert_eq!(&style["height"], "7px");
  assert_eq!(&style["padding-left"], "3px");
  assert_eq!(&style["margin-bottom"], "4px");
  assert_eq!(&style["border-top-width"], "2px");
  assert_eq!(&style["--empty"], "");
  for key in ["width", "content", "background", "opacity"] {
    assert!(
      Prop::find(key).is_none_or(|prop| !style.contains(prop)),
      "{key}"
    );
  }
}

#[test]
fn oklch_and_rgb_colors_have_expected_channels_and_alpha() {
  assert_eq!(color("oklch(0 0 0)"), Some((0, 255)));
  assert_eq!(color("oklch(100% 0 0 / 50%)"), Some((0xffffff, 128)));
  assert_eq!(
    color("oklch(0.62795536 0.25768331 29.233885)"),
    Some((0xff0000, 255))
  );
  assert_eq!(color("rgb(100% 0% 0% / 25%)"), Some((0xff0000, 64)));
  assert_eq!(color("rgba(0, 128, 255, 0.5)"), Some((0x0080ff, 128)));
  assert_eq!(color("oklch(NaN 0 0)"), None);
  assert_eq!(color("oklch(0.5 0)"), None);
  let doc = Document::parse(
    "<div style='color: var(--missing, oklch(0 0 0)); background: var(--missing, var(--fallback, #123456))'></div>",
  );
  let style = styles(&doc, 800., 600.).pop().unwrap();
  assert_eq!(style["color"], "oklch(0 0 0)");
  assert_eq!(style["background-color"], "#123456");
}

#[test]
fn filters_parse_into_color_matrices() {
  let units = Lengths::new(16., 800., 600.);
  let parse = |value: &str| Filter::parse(value, &units);
  let (gray, opacity) = parse("grayscale(100%)");
  let gray = gray.unwrap();
  assert!(gray.0.iter().all(|row| row[..3] == gray.0[0][..3]));
  assert_eq!(opacity, 1.);
  assert_eq!(parse("opacity(50%)"), (None, 0.5));
  let (ink, alpha) = gray.color((0xff0000, 128));
  assert_eq!(
    (ink >> 16, ink >> 8 & 255, ink & 255, alpha),
    (54, 54, 54, 128)
  );
  assert_eq!(
    parse("invert(1)").0.unwrap().color((0x00ff80, 255)),
    (0xff007f, 255)
  );
  assert_eq!(
    parse("contrast(0)").0.unwrap().color((0x123456, 255)),
    (0x808080, 255)
  );
  assert_eq!(
    parse("brightness(2)").0.unwrap().color((0x123456, 255)),
    (0x2468ac, 255)
  );
  assert_eq!(parse("hue-rotate(0deg)").0, None);
  assert_eq!(parse("saturate(1)").0, None);
  assert_eq!(parse("grayscale(-1)").0, None);
  assert_eq!(parse("unknown(2)"), (None, 1.));
  assert_eq!(parse("blur(2px)"), (None, 1.));
}

#[test]
fn nested_parser_handles_values_comments_and_invalid_rules() {
  let doc = Document::parse(
    r#"<style>
                .card {
                    --quoted: "escaped\"}; /* text */";
                    --block: { one: [a;b]; two: { three: four; }; };
                    background-image: url(data:image/svg+xml;a={b});
                    /* } ; { */
                    &/* comment */.active { padding: 4px; }
                    &:unsupported { width: 99px; & { height: 99px; } }
                    &suffix { margin: 99px; }
                    > { color: red; }
                    color: blue;
                    .child { height: 10px }
                    width: 20px
                }
                .after { width: 30px; }
            </style><div class="card active"><div class="child"></div></div><div class="after"></div>"#,
  );
  let computed = styles(&doc, 800., 600.);
  let card = element(&doc, ".card");
  assert_eq!(computed[card]["--quoted"], r#""escaped\"}; /* text */""#);
  assert_eq!(
    computed[card]["--block"],
    "{ one: [a;b]; two: { three: four; }; }"
  );
  assert_eq!(
    computed[card]["background-image"],
    "url(data:image/svg+xml;a={b})"
  );
  assert_eq!(computed[card]["padding-left"], "4px");
  assert_eq!(computed[card]["color"], "blue");
  assert_eq!(computed[card]["width"], "20px");
  assert!(!computed[card].contains_key("height"));
  assert!(!computed[card].contains_key("margin"));
  let child = element(&doc, ".child");
  assert_eq!(computed[child]["height"], "10px");
  let after = element(&doc, ".after");
  assert_eq!(computed[after]["width"], "30px");
}

#[test]
fn cascade_variables_media_and_specificity() {
  let doc = Document::parse(
    "<html><head><style>:root{--ink:#123456}.box{color:red} #one{color:var(--ink)!important} .box{display:grid;grid-template-columns:repeat(2,1fr)} @media(max-width:500px){.box{grid-template-columns:1fr}}</style></head><body><div class='box' id='one' style='color:blue'>A</div></body></html>",
  );
  let id = doc
    .nodes
    .iter()
    .position(|n| n.attrs.get("id").is_some_and(|s| s == "one"))
    .unwrap();
  let wide = styles(&doc, 800., 600.);
  assert_eq!(wide[id]["color"], "#123456");
  assert_eq!(wide[id]["grid-template-columns"], "repeat(2,1fr)");
  let narrow = styles(&doc, 400., 600.);
  assert_eq!(narrow[id]["grid-template-columns"], "1fr");
}

#[test]
fn declarations_of_one_block_keep_their_order() {
  let doc = Document::parse(
    "<style>#l1{margin-inline-start:10px;margin-left:20px} #l2{margin-left:1px;margin-inline-start:5px} #r1{direction:rtl;padding-inline-end:7px;padding-left:3px} #a1{color:red;all:unset} #a2{all:unset;color:red} #t1{transition-duration:2s;transition:opacity 1s} #n1{animation-name:x;animation:none} #b1{border-inline-start:4px solid red;border-left:1px solid blue} #s1{inset-inline:5px;left:2px} #g1{grid-row-start:3;all:initial} #p1::before{content:'';margin-inline-start:9px;margin-left:8px}</style><body style='color:green'><div id=l1></div><div id=l2></div><div id=r1></div><div id=a1></div><div id=a2></div><div id=t1></div><div id=n1></div><div id=b1></div><div id=s1></div><div id=g1></div><div id=p1></div><div id=i1 style='margin-inline-start:10px;margin-left:20px;color:red;all:unset'></div><div id=i2 style='margin-left:20px !important;margin-inline-start:10px !important'></div></body>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector: &str, prop: Prop| computed.values[element(&doc, selector)].get(prop);
  assert_eq!(get("#l1", Prop::MARGIN_LEFT), Some("20px"));
  assert_eq!(get("#l2", Prop::MARGIN_LEFT), Some("5px"));
  assert_eq!(get("#r1", Prop::PADDING_LEFT), Some("3px"));
  assert_ne!(get("#a1", Prop::COLOR), Some("red"));
  assert_eq!(get("#a2", Prop::COLOR), Some("red"));
  assert_ne!(get("#t1", Prop::TRANSITION_DURATION), Some("2s"));
  assert_ne!(get("#n1", Prop::ANIMATION_NAME), Some("x"));
  assert_eq!(get("#b1", Prop::BORDER_LEFT_WIDTH), Some("1px"));
  assert_eq!(get("#s1", Prop::LEFT), Some("2px"));
  assert_ne!(get("#g1", Prop::GRID_ROW_START), Some("3"));
  assert_ne!(get("#i1", Prop::MARGIN_LEFT), Some("20px"));
  assert_ne!(get("#i1", Prop::COLOR), Some("red"));
  assert_eq!(get("#i2", Prop::MARGIN_LEFT), Some("10px"));
  assert_eq!(
    computed.generated(element(&doc, "#p1")).unwrap()[0].get(Prop::MARGIN_LEFT),
    Some("8px")
  );
  assert_eq!(std::mem::size_of::<CascadeRank>(), 48);
}

#[test]
fn registered_values_compute_strings_keep_var_and_rules_follow_layers() {
  let doc = Document::parse(
    r#"<style>@property --p{syntax:'<percentage>';inherits:false;initial-value:1%}@property --t{syntax:'<time>';inherits:false;initial-value:1s}@property --i{syntax:'<integer>';inherits:false;initial-value:1}@property --l{syntax:'<length>+';inherits:true;initial-value:1px}@property --c{syntax:'<color>';inherits:true;initial-value:red}@property --n{syntax:'<number>';inherits:false;initial-value:0}@property --e{syntax:'<length>';inherits:false;initial-value:1em}@property --u{syntax:'*';inherits:false;initial-value:a  b}
        @property --z{syntax:'<length>';inherits:false;initial-value:1px}@layer x{@property --z{syntax:'<length>';inherits:false;initial-value:2px}@keyframes k{to{width:2px}}}@keyframes k{to{width:1px}}@layer y{@keyframes k{to{width:3px}}}
        #a{--p:calc(10% * 2);--t:calc(1s + 500ms);--i:calc(3 / 2);--l:1in  calc(2px + 1px);--c:rgb(0 0 255 / 50%);--n:1e2;--u:var(--n)  x;--k:x;content:"var(--k)";quotes:var(--none, ")" "(");width:var(--z)}
        #b{--p:10px;--t:1;--i:2.5;--l:red;--c:currentcolor;--n:3px}
        #f{font-kerning:none;font-variant-numeric:tabular-nums;font-optical-sizing:none;font:12px serif}</style><div id=a><p id=c></p></div><div id=b></div><div id=f></div>"#,
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  let all = |selector| {
    ["--p", "--t", "--i", "--l", "--c", "--n"].map(|name| get(selector, name).unwrap_or_default())
  };
  assert_eq!(
    all("#a"),
    [
      "20%",
      "1.5s",
      "2",
      "96px 3px",
      "rgba(0, 0, 255, 0.5)",
      "100"
    ]
  );
  assert_eq!(all("#b"), ["1%", "1s", "1", "1px", "currentcolor", "0"]);
  assert_eq!(get("#c", "--l").as_deref(), Some("96px 3px"));
  assert_eq!(get("#c", "--c").as_deref(), Some("rgba(0, 0, 255, 0.5)"));
  assert_eq!(get("#a", "--e"), None);
  assert_eq!(get("#a", "--u").as_deref(), Some("100  x"));
  assert_eq!(get("#a", "width").as_deref(), Some("1px"));
  assert_eq!(get("#a", "content").as_deref(), Some(r#""var(--k)""#));
  assert_eq!(get("#a", "quotes").as_deref(), Some(r#"")" "(""#));
  for (name, value) in [
    ("font-kerning", "auto"),
    ("font-variant-numeric", "normal"),
    ("font-optical-sizing", "auto"),
    ("font-size", "12px"),
  ] {
    assert_eq!(get("#f", name).as_deref(), Some(value), "{name}");
  }
  let mut cache = StyleCache::default();
  compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut cache,
    None,
  );
  let frames = &cache.scopes.last().unwrap().keyframes["k"];
  assert_eq!(frames[0].1.resolve()["width"], *"1px");
  let style = declarations("transform-origin:top");
  for (value, expected) in [
    ("top", "100px 0px"),
    ("bottom left", "0px 100px"),
    ("right", "200px 50px"),
    ("left 10px", "0px 10px"),
  ] {
    let mut style = style.clone();
    style.insert(Prop::TRANSFORM_ORIGIN, value);
    assert_eq!(
      resolved(
        &style,
        &Lengths::new(16., 800., 600.),
        "transform-origin",
        Some([200., 100.]),
        &|| [200., 100.],
        &Registry::default()
      ),
      expected
    );
  }
}

#[test]
fn animations_leave_important_declarations() {
  let doc = Document::parse(
    "<style>@keyframes w{from{width:0px;opacity:0}to{width:100px;opacity:1}}div{animation:w 1s linear;width:7px !important}</style><div></div>",
  );
  let id = element(&doc, "div");
  let styles = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  assert_eq!(
    styles.extras(id).important.as_ref().unwrap()[..],
    [Prop::WIDTH]
  );
  let start = std::time::Instant::now();
  let mut motion = animation::Motion::default();
  let visible = vec![true; doc.nodes.len()];
  let sample = |motion: &mut animation::Motion, seconds: f64| {
    let animated = motion
      .update(
        &doc,
        &styles,
        &visible,
        &|_, _| None,
        &|_| f32::INFINITY,
        start + std::time::Duration::from_secs_f64(seconds),
        false,
        &mut Vec::new(),
      )
      .animated;
    let style = animated.into_iter().find(|entry| entry.0 == id).unwrap().1;
    [Prop::WIDTH, Prop::OPACITY].map(|prop| style.get(prop).map(str::to_owned))
  };
  sample(&mut motion, 0.);
  assert_eq!(
    sample(&mut motion, 0.5),
    [Some("7px".into()), Some("0.5".into())]
  );
}

#[test]
fn invalid_variables_act_as_unset_and_cycles_use_fallbacks() {
  let fan = vec!["var(--x)"; 85].join(" ");
  let chain: String = (1..=24)
    .map(|i| format!("--l{i}:var(--l{0}) var(--l{0});", i - 1))
    .collect();
  let doc = Document::parse(&format!(
    "<style>#c3{{--a:var(--b);--b:var(--a);color:var(--a,red)}}#c4{{--a:var(--b,1px);--b:var(--a,2px)}}#c7{{--b:var(--a) var(--d);--a:var(--b);--d:3px}}#c8{{border:var(--nope) solid}}#c6{{--x:1px;--y:{fan};width:var(--nope2,var(--y2,3px))}}#c1{{--a:var(--nope)}}#e{{--l0:{};{chain}}}</style><div style=color:red><span id=s style=color:var(--nope)></span></div><div id=c3></div><div id=c4></div><div id=c7></div><div id=c8></div><div id=c6></div><div style=--a:red><p id=c1></p></div><div id=e></div>",
    "x".repeat(1024)
  ));
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#s", "color").as_deref(), Some("red"));
  assert_eq!(get("#c3", "color").as_deref(), Some("red"));
  assert_eq!(get("#c3", "--a"), None);
  assert_eq!((get("#c4", "--a"), get("#c4", "--b")), (None, None));
  assert_eq!(get("#c7", "--d").as_deref(), Some("3px"));
  assert_eq!(get("#c7", "--a"), None);
  assert_eq!(get("#c8", "border-top-style"), None);
  let fanned = get("#c6", "--y").unwrap();
  assert_eq!(fanned, vec!["1px"; 85].join(" "));
  assert_eq!(get("#c6", "width").as_deref(), Some("3px"));
  assert_eq!(get("#c1", "--a"), None);
  assert!(get("#e", "--l9").is_some_and(|value| value.len() > 500_000));
  assert_eq!(get("#e", "--l24"), None);
}

#[test]
fn registered_properties_follow_syntax_inheritance_and_initial_values() {
  let doc = Document::parse(
        "<style>@property --r{syntax:'<length>';inherits:false;initial-value:5px}@property --tw-border-style{syntax:'*';inherits:false;initial-value:solid}@property --q{syntax:'<color>';inherits:true;initial-value:blue}@property --bad{syntax:'<length>'}@property --tw-shadow{syntax:'*';inherits:false;initial-value:0 0 #0000}
        #p9{--r:7px}#c9,#p9{width:var(--r)}.border{border-style:var(--tw-border-style);border-width:1px}#c10{--r:red;width:var(--r)}#p11{--q:green}#c11{--q:var(--nope)}#c12{--q:2px}#p13{--bad:1px}.shadow{--tw-shadow:0 1px 2px red;box-shadow:var(--tw-shadow)}.child{box-shadow:var(--tw-shadow)}</style><div id=p9><div id=c9></div></div><div id=b class=border></div><div id=c10></div><div id=p11><div id=c11></div></div><div id=c12></div><div id=p13><i id=c13></i></div><div class=shadow id=sh><div class=child id=ch></div></div>",
    );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#p9", "width").as_deref(), Some("7px"));
  assert_eq!(get("#c9", "width").as_deref(), Some("5px"));
  assert_eq!(get("#c9", "--r"), None);
  assert_eq!(get("#b", "border-top-style").as_deref(), Some("solid"));
  assert_eq!(get("#c10", "width").as_deref(), Some("5px"));
  assert_eq!(get("#c11", "--q").as_deref(), Some("rgb(0, 128, 0)"));
  assert_eq!(get("#c12", "--q").as_deref(), Some("rgb(0, 0, 255)"));
  assert_eq!(get("#c13", "--bad").as_deref(), Some("1px"));
  assert_eq!(get("#sh", "box-shadow").as_deref(), Some("0 1px 2px red"));
  assert_eq!(get("#ch", "box-shadow").as_deref(), Some("0 0 #0000"));
  assert!(
    !Stylesheet::parse("@property --x{syntax:'<length>';inherits:true;initial-value:1em}")
      .source()
      .contains("@property --x")
  );
}

#[test]
fn scroll_spacing_and_carets_parse_like_chrome() {
  for (name, value, valid) in [
    ("scroll-margin-top", "-5px", true),
    ("scroll-margin-top", "5%", false),
    ("scroll-margin-block", "5px 6px", true),
    ("scroll-margin-inline-start", "auto", false),
    ("scroll-padding-top", "10%", true),
    ("scroll-padding-top", "-2px", false),
    ("scroll-padding-inline", "auto 5px", true),
    ("caret-shape", "underscore", true),
    ("caret-shape", "box", false),
    ("caret-animation", "manual", true),
    ("caret-animation", "none", false),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
  let doc = Document::parse(
    "<style>div{scroll-margin-inline-start:5px;scroll-margin-block:3px 4px;scroll-padding-inline:1px 2px;caret-shape:block}</style><div id=l></div><div id=r dir=rtl><p id=p></p></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  for (id, name, value) in [
    ("#l", "scroll-margin-left", "5px"),
    ("#l", "scroll-margin-top", "3px"),
    ("#l", "scroll-margin-bottom", "4px"),
    ("#l", "scroll-padding-left", "1px"),
    ("#r", "scroll-margin-right", "5px"),
    ("#r", "scroll-padding-right", "1px"),
    ("#r", "scroll-padding-left", "2px"),
    ("#p", "caret-shape", "block"),
  ] {
    assert_eq!(get(id, name).as_deref(), Some(value), "{id} {name}");
  }
  assert_eq!(get("#p", "scroll-margin-top"), None);
}

#[test]
fn inline_logical_properties_follow_the_direction() {
  let doc = Document::parse(
    "<style>.m{margin-inline-start:50px;padding-inline:1px 2px;border-inline-start:3px solid red;inset-inline-end:4px;border-start-start-radius:5px}.override{margin-inline-start:50px}.override{margin-right:7px}</style><div id=l class=m></div><div dir=rtl><div id=r class=m></div><p id=o class=override></p></div><div style='direction:rtl'><span id=s class=m></span></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#l", "margin-left").as_deref(), Some("50px"));
  assert_eq!(get("#l", "padding-left").as_deref(), Some("1px"));
  assert_eq!(get("#l", "border-left-width").as_deref(), Some("3px"));
  assert_eq!(get("#l", "right").as_deref(), Some("4px"));
  assert_eq!(get("#l", "border-top-left-radius").as_deref(), Some("5px"));
  assert_eq!(get("#r", "direction").as_deref(), Some("rtl"));
  assert_eq!(get("#r", "margin-right").as_deref(), Some("50px"));
  assert_eq!(get("#r", "margin-left"), None);
  assert_eq!(get("#r", "padding-right").as_deref(), Some("1px"));
  assert_eq!(get("#r", "padding-left").as_deref(), Some("2px"));
  assert_eq!(get("#r", "border-right-style").as_deref(), Some("solid"));
  assert_eq!(get("#r", "left").as_deref(), Some("4px"));
  assert_eq!(get("#r", "border-top-right-radius").as_deref(), Some("5px"));
  assert_eq!(get("#s", "margin-right").as_deref(), Some("50px"));
  assert_eq!(get("#o", "margin-right").as_deref(), Some("7px"));
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let r = element(&doc, "#r");
  assert_eq!(
    resolved(
      &computed.values[r],
      &computed.lengths[r],
      "margin-inline-start",
      None,
      &|| [200., 100.],
      &Registry::default()
    ),
    "50px"
  );
}

#[test]
fn substituted_values_the_property_rejects_are_invalid_at_computed_value_time() {
  let doc = Document::parse(
    "<style>@property --tw-gradient-stops{syntax:'*';inherits:false}#a{--s:;background-image:linear-gradient(var(--s))}#b{background-image:linear-gradient(var(--tw-gradient-stops))}#c{--w:red;width:var(--w);color:var(--w)}#d{--g:red,blue;background-image:linear-gradient(var(--g))}</style><div id=a></div><div id=b></div><div id=c></div><div id=d></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#a", "background-image"), None);
  assert_eq!(get("#b", "background-image"), None);
  assert_eq!(get("#c", "width"), None);
  assert_eq!(get("#c", "color").as_deref(), Some("red"));
  assert_eq!(
    get("#d", "background-image").as_deref(),
    Some("linear-gradient(red,blue)")
  );
}

#[test]
fn list_style_images_take_urls_gradients_and_image_sets() {
  let doc = Document::parse(
    "<style>#a{list-style-image:url(a.png)}#b{list-style:inside linear-gradient(red,blue) circle}#c{list-style:image-set('a.png' 1x) none}#d{list-style-image:12px}</style><ul><li id=a><li id=b><li id=c><li id=d></ul>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#a", "list-style-image").as_deref(), Some("url(a.png)"));
  assert_eq!(
    get("#b", "list-style-image").as_deref(),
    Some("linear-gradient(red,blue)")
  );
  assert_eq!(get("#b", "list-style-type").as_deref(), Some("circle"));
  assert_eq!(
    get("#c", "list-style-image").as_deref(),
    Some("image-set('a.png' 1x)")
  );
  assert_eq!(get("#c", "list-style-type").as_deref(), Some("none"));
  assert_eq!(get("#d", "list-style-image"), None);
}

#[test]
fn shorthands_keep_vendor_keywords_out_of_lengths() {
  let doc = Document::parse(
    "<style>#a{outline:5px auto -webkit-focus-ring-color}#b{outline:-1px solid red;border:+2px solid red}</style><div id=a></div><div id=b></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#a", "outline-width").as_deref(), Some("5px"));
  assert_eq!(get("#a", "outline-style").as_deref(), Some("auto"));
  assert_eq!(get("#b", "outline-width"), None);
  assert_eq!(get("#b", "border-top-width").as_deref(), Some("+2px"));
}

#[test]
fn computed_values_serialize_shorthands_and_color_spaces_like_webkit() {
  let doc = Document::parse(
    "<style>#a{font:italic bold 14px/20px Georgia,serif;background:red url(x.png) no-repeat center / 10px 20px;border:2px solid blue;outline:1px dashed green;transition:opacity 1s ease-in 2s, color .5s;animation:spin 2s linear infinite;list-style:square inside;columns:3 100px;flex-flow:row}#g{grid-template-areas:'a b' 'c d';grid-template-rows:auto 50px;grid-template-columns:100px 1fr;grid-auto-flow:column}#gi{grid-area:a;grid-row:1 / 3;grid-column:2}#c1{color:oklch(0.6 0.2 30)}#c2{color:lab(50% 40 30)}#c3{color:color(display-p3 1 0 0 / .25)}#c4{color:hsl(120 50% 50%)}#c5{color:color-mix(in srgb, red 50%, blue)}#c6{color:color(xyz 0.5 0.2 0.1)}</style><div id=a></div><div id=g></div><div id=gi></div><p id=c1></p><p id=c2></p><p id=c3></p><p id=c4></p><p id=c5></p><p id=c6></p>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (name, expected) in [
    ("font", "italic 700 14px / 20px Georgia, serif"),
    (
      "background",
      "rgb(255, 0, 0) url(x.png) no-repeat scroll 50% 50% / 10px 20px padding-box border-box",
    ),
    ("border", "2px solid rgb(0, 0, 255)"),
    ("outline", "rgb(0, 128, 0) dashed 1px"),
    ("transition", "opacity 1s ease-in 2s, color 0.5s"),
    ("animation", "2s linear infinite spin"),
    ("list-style", "inside none square"),
    ("columns", "100px 3"),
    ("flex-flow", "row nowrap"),
  ] {
    assert_eq!(get("#a", name), expected, "{name}");
  }
  assert_eq!(
    get("#g", "grid-template"),
    "\"a b\" \"c d\" 50px / 100px 1fr"
  );
  assert_eq!(get("#gi", "grid-area"), "1 / 2 / 3");
  assert_eq!(get("#gi", "grid-row"), "1 / 3");
  for (selector, expected) in [
    ("#c1", "oklch(0.6 0.2 30)"),
    ("#c2", "lab(50 40 30)"),
    ("#c3", "color(display-p3 1 0 0 / 0.25)"),
    ("#c4", "rgb(64, 191, 64)"),
    ("#c5", "color(srgb 0.5 0 0.5)"),
    ("#c6", "color(xyz-d65 0.5 0.2 0.1)"),
  ] {
    assert_eq!(get(selector, "color"), expected, "{selector}");
  }
}

#[test]
fn elliptical_border_radii_keep_both_axes() {
  let doc = Document::parse(
    "<style>#a{border-radius:10px 60px 20px 40px / 40px 10px 30px 20px}#b{border-radius:50%/25%}#c{border-radius:calc(4px / 2) 3px}</style><p id=a></p><p id=b></p><p id=c></p>",
  );
  let computed = styles(&doc, 800., 600.);
  let corners = |selector| {
    let style = &computed[element(&doc, selector)];
    [
      "border-top-left-radius",
      "border-top-right-radius",
      "border-bottom-right-radius",
      "border-bottom-left-radius",
    ]
    .map(|name| style[name].clone())
  };
  assert_eq!(
    corners("#a"),
    ["10px 40px", "60px 10px", "20px 30px", "40px 20px"]
  );
  assert_eq!(corners("#b")[0], "50% 25%");
  assert_eq!(corners("#c")[..2], ["calc(4px / 2)", "3px"]);
}

#[test]
fn shadows_with_no_color_take_the_current_color() {
  let doc = Document::parse(
    "<style>div{color:red;box-shadow:1px 2px, inset 0 0 3px blue;filter:drop-shadow(1px 1px) blur(1px)}.b{color:lime}</style><div id=a></div><div id=b class=b></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let style = |selector| &computed.values[element(&doc, selector)];
  assert_eq!(
    style("#a").get(Prop::BOX_SHADOW),
    Some("red 1px 2px, inset 0 0 3px blue")
  );
  assert_eq!(
    style("#a").get(Prop::FILTER),
    Some("drop-shadow(red 1px 1px) blur(1px)")
  );
  assert_eq!(
    style("#b").get(Prop::BOX_SHADOW),
    Some("lime 1px 2px, inset 0 0 3px blue")
  );
}

#[test]
fn display_with_more_keywords_computes_to_one_word() {
  for (value, expected) in [
    ("flow", "block"),
    ("inline flow", "inline"),
    ("block flow", "block"),
    ("inline flow-root", "inline-block"),
    ("FLEX INLINE", "inline-flex"),
    ("inline grid", "inline-grid"),
    ("inline table", "inline-table"),
    ("block flex", "flex"),
    ("list-item flow block", "list-item"),
    ("list-item inline flow", "inline list-item"),
    ("list-item flow-root", "flow-root list-item"),
    ("inline list-item flow-root", "inline flow-root list-item"),
    ("ruby inline", "ruby"),
  ] {
    assert_eq!(supports("display", value), Some(true), "{value}");
    assert_eq!(fold("display", value).as_deref(), Some(expected), "{value}");
  }
  for value in [
    "inline block",
    "flex grid",
    "block block",
    "inline flex list-item",
  ] {
    assert_eq!(supports("display", value), Some(false), "{value}");
  }
  let doc = Document::parse(
    "<style>p{display:inline flow-root}</style><p></p><div style='--x:flex;display:inline var(--x)'></div>",
  );
  assert_eq!(
    styles_of(&doc, "p", "display").as_deref(),
    Some("inline-block")
  );
  assert_eq!(
    styles_of(&doc, "div", "display").as_deref(),
    Some("inline-flex")
  );
  // The list item is a flag beside the display, and a float blockifies the outer display only.
  let doc = Document::parse(
    "<span id=a style='display:inline list-item'></span><span id=b style='display:inline flow-root list-item;float:left'></span>",
  );
  use crate::css::properties::Display;
  for (value, display) in [
    ("list-item", Display::Block),
    ("inline list-item", Display::Inline),
    ("flow-root list-item", Display::FlowRoot),
    ("inline flow-root list-item", Display::InlineBlock),
  ] {
    let mut style = Style::new();
    style.insert(Prop::DISPLAY, value);
    assert!(style.list_item(), "{value}");
    assert_eq!(style.display(), Some(display), "{value}");
  }
  assert_eq!(
    styles_of(&doc, "#a", "display").as_deref(),
    Some("inline list-item")
  );
  assert_eq!(
    styles_of(&doc, "#b", "display").as_deref(),
    Some("flow-root list-item")
  );
}

#[test]
fn scroll_snap_type_takes_a_keyword_and_a_var() {
  assert_eq!(
    supports("scroll-snap-type", "x var(--tw-scroll-snap-strictness)"),
    Some(true)
  );
  assert_eq!(supports("scroll-snap-type", "x y"), Some(false));
  assert_eq!(supports("scroll-snap-type", "mandatory"), Some(false));
  let doc =
    Document::parse("<style>div{--s:mandatory;scroll-snap-type:both var(--s)}</style><div></div>");
  assert_eq!(
    styles_of(&doc, "div", "scroll-snap-type").as_deref(),
    Some("both mandatory")
  );
}

#[test]
fn overscroll_behavior_sets_both_axes() {
  let axes = |source: &str| {
    let style = declarations(source);
    [Prop::OVERSCROLL_BEHAVIOR_X, Prop::OVERSCROLL_BEHAVIOR_Y]
      .map(|prop| style.get(prop).map(str::to_owned))
  };
  let pair = |x: &str, y: &str| [Some(x.to_owned()), Some(y.to_owned())];
  assert_eq!(axes("overscroll-behavior: none"), pair("none", "none"));
  assert_eq!(
    axes("overscroll-behavior: contain none"),
    pair("contain", "none")
  );
  assert_eq!(
    axes("overscroll-behavior-inline: contain; overscroll-behavior-block: none"),
    pair("contain", "none")
  );
  assert_eq!(supports("overscroll-behavior", "auto contain"), Some(true));
  assert_eq!(supports("overscroll-behavior-y", "none"), Some(true));
  assert_eq!(supports("overscroll-behavior-block", "contain"), Some(true));
  assert_eq!(supports("overscroll-behavior", "scroll"), Some(false));
  assert_eq!(
    declare("overscroll-behavior-block: none")[0][0],
    "overscroll-behavior-y"
  );
}

#[test]
fn nested_var_fallbacks_resolve_and_stay_bounded() {
  let deep = format!("{}red{}", "var(--u, ".repeat(120), ")".repeat(120));
  let doc = Document::parse(&format!(
    "<p id=a style='color:var(--a, var(--b, var(--c, red)))'></p><p id=b style='--x:{deep};color:var(--x, blue)'></p>"
  ));
  let computed = styles(&doc, 800., 600.);
  assert_eq!(computed[element(&doc, "#a")]["color"], "red");
  assert!(computed[element(&doc, "#b")].contains_key("color"));
}

#[test]
fn env_safe_area_insets_are_zero_and_other_names_take_their_fallback() {
  let style = declarations(
    "padding-left: max(22px, env(safe-area-inset-left)); margin-top: env(titlebar-area-height, 7px); --x: var(--y, env(safe-area-inset-right)); width: env(unknown)",
  );
  assert_eq!(style.get(Prop::PADDING_LEFT), Some("max(22px, 0px)"));
  assert_eq!(style.get(Prop::MARGIN_TOP), Some("7px"));
  assert_eq!(style.get(Prop::new("--x")), Some("var(--y, 0px)"));
  assert_eq!(style.get(Prop::WIDTH), Some("env(unknown)"));
}

#[test]
fn invalid_declarations_are_dropped_at_parse_time() {
  let doc = Document::parse(
        "<style>#a{color:red;color:notacolor;width:10px;width:-5px;opacity:.5;opacity:abc;z-index:3;z-index:1.5;padding:2px;padding:red;margin:1px;margin:1px 2px 3px 4px 5px;border:1px solid green;border:1px solid red blue;flex:2;flex:1 2 3px 4}
        #b{width:fit-content;width:-moz-fit-content;position:sticky;position:-webkit-sticky;display:flex;display:-moz-box;padding-left:5px;padding-left:-3px}
        #b{color:green !important} #b{color:bogus !important}
        #c{display:-webkit-box;outline:5px auto -webkit-focus-ring-color;color:var(--nope, red);--raw:not a color;unknown-thing:1;-webkit-user-select:none}
        #d{transition-duration:calc(1s * 2);background-color:oklch(from currentcolor l c h / .5);display:table-cell}
        #d{transition-timing-function:cubic-bezier(1,0,0,1);animation-timing-function:ease;animation-timing-function:cubic-bezier(2,0,0,1)}</style>
        <div id=a style='color:blue;color:notacolor;margin:1px 2px 3px 4px 5px'></div><div id=b></div><div id=c></div><div id=d></div>",
    );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  for (selector, name, value) in [
    ("#a", "color", Some("blue")),
    ("#a", "width", Some("10px")),
    ("#a", "opacity", Some(".5")),
    ("#a", "z-index", Some("3")),
    ("#a", "padding-top", Some("2px")),
    ("#a", "margin-left", Some("1px")),
    ("#a", "border-top-color", Some("green")),
    ("#a", "flex-grow", Some("2")),
    ("#b", "width", Some("fit-content")),
    ("#b", "position", Some("sticky")),
    ("#b", "display", Some("flex")),
    ("#b", "padding-left", Some("5px")),
    ("#b", "color", Some("green")),
    // An old flexible box lays out as a flex box, and keeps its display for `getComputedStyle()`.
    ("#c", "display", Some("flex")),
    ("#c", "-internal-box", Some("-webkit-box")),
    ("#c", "outline-width", Some("5px")),
    ("#c", "color", Some("red")),
    ("#c", "--raw", Some("not a color")),
    ("#c", "unknown-thing", Some("1")),
    ("#c", "user-select", Some("none")),
    ("#d", "transition-duration", Some("calc(1s * 2)")),
    // A cell lays out as a block, and `getComputedStyle()` reports `table-cell` from its role.
    ("#d", "display", Some("block")),
    (
      "#d",
      "transition-timing-function",
      Some("cubic-bezier(1,0,0,1)"),
    ),
    ("#d", "animation-timing-function", Some("ease")),
  ] {
    assert_eq!(get(selector, name).as_deref(), value, "{selector} {name}");
  }
  assert!(get("#d", "background-color").is_some());
  for (name, value, expected) in [
    ("margin", "1px 2px 3px 4px 5px", Some(false)),
    ("margin", "1px 2px 3px 4px", Some(true)),
    ("border", "1px solid red blue", Some(false)),
    ("flex", "1 2 3px 4", Some(false)),
    ("flex", "1 1 0%", Some(true)),
    ("width", "-5px", Some(false)),
    ("margin-left", "-5px", Some(true)),
    ("display", "table", Some(true)),
    ("display", "-moz-box", Some(false)),
    ("animation-duration", "calc(1s + 1s)", Some(true)),
    ("corner-shape", "squircle", Some(true)),
    (
      "corner-shape",
      "bevel scoop notch superellipse(-0.5)",
      Some(true),
    ),
    ("corner-shape", "round round round round round", Some(false)),
    ("corner-shape", "superellipse(2px)", Some(false)),
    (
      "corner-top-left-shape",
      "superellipse(-infinity)",
      Some(true),
    ),
    ("corner-top-left-shape", "bevel round", Some(false)),
    ("corner-top-shape", "bevel round", Some(true)),
  ] {
    assert_eq!(supports(name, value), expected, "{name}: {value}");
  }
}

#[test]
fn integer_and_number_math_folds_to_plain_numbers() {
  let doc = Document::parse(
        "<html><style>#v{--n:3; z-index:calc(var(--n) * -1); flex-shrink:calc(var(--n) / 2)}
        #a{position:relative; z-index:calc(10 * -1); order:calc(1 * -1); grid-column-start:calc(1 * -1); grid-row-end:calc(2 * -1)}
        #b{z-index:calc(1 + 1); flex-grow:calc(1 + 1); opacity:calc(0.25 * 2)}</style><body>
        <div id=a></div>
        <div id=b></div>
        <div id=v></div></body></html>",
    );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#a", "z-index", "-10"),
    ("#a", "order", "-1"),
    ("#a", "grid-row-end", "-2"),
    ("#a", "grid-column-start", "-1"),
    ("#b", "z-index", "2"),
    ("#b", "opacity", "0.5"),
    ("#b", "flex-grow", "2"),
    ("#v", "z-index", "-3"),
    ("#v", "flex-shrink", "1.5"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
}

#[test]
fn grid_column_and_mask_shorthands_expand_to_longhands() {
  let doc = Document::parse(
        "<html><style>#t{grid-column-start:2} @media (width >= 48rem){#t{grid-column:1 / -1}}
        #a{display:grid;grid-template-columns:1fr 1fr} #a{grid-template:'x y' 10px / 100px 1fr}
        #b{grid-row-start:2} #b{grid-row:5 / 6} #c{grid-area:main}
        #d{column-count:2;column-rule-style:solid} #d{columns:3;column-rule:2px dotted red}
        #e{mask:url(m.png) no-repeat center / 10px} #f{grid:auto-flow dense 20px / 1fr 1fr}
        #g{grid-row:span 2} #h{grid-column:1 / 3;grid-column-end:4}</style><body>
        <div id=a></div><div id=b></div><div id=c></div><div id=d></div><div id=e></div><div id=f></div><div id=g></div><div id=h></div>
        <div style='display:grid;grid-template-columns:repeat(3, minmax(0, 1fr))'><i id=t></i></div></body></html>",
    );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#a", "grid-template-columns", "100px 1fr"),
    ("#a", "grid-template-rows", "10px"),
    ("#a", "grid-template-areas", "\"x y\""),
    ("#b", "grid-row-start", "5"),
    ("#b", "grid-row-end", "6"),
    ("#b", "grid-row", "5 / 6"),
    ("#c", "grid-column-end", "main"),
    // Like Chrome, lines that the first line implies are left out.
    ("#c", "grid-area", "main"),
    ("#d", "column-count", "3"),
    ("#d", "column-width", "auto"),
    ("#d", "columns", "3"),
    ("#d", "column-rule-style", "dotted"),
    ("#d", "column-rule-width", "2px"),
    ("#e", "mask-image", "url(m.png)"),
    ("#e", "mask-repeat", "no-repeat"),
    ("#e", "mask-size", "10px auto"),
    ("#f", "grid-auto-flow", "dense"),
    ("#f", "grid-auto-rows", "20px"),
    ("#f", "grid-template-columns", "1fr 1fr"),
    ("#g", "grid-row-start", "span 2"),
    ("#g", "grid-row-end", "auto"),
    ("#h", "grid-column-start", "1"),
    ("#h", "grid-column-end", "4"),
    ("#t", "grid-column-start", "1"),
    ("#t", "grid-column-end", "-1"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
  assert_eq!(
    computed.values[element(&doc, "#e")].get(Prop::MASK),
    Some("url(m.png) no-repeat center / 10px")
  );
}

#[test]
fn invalid_background_shorthands_keep_the_earlier_value_like_chrome() {
  let doc = Document::parse(
    "<style>#a{background:red;background:lolwut(1 2 3)}#b{background:red;background:linear-gradient(red,blue) space / 30px 20px}\
         #c{background:red;background:bogus}#d{background:url(a.png) center / cover, color-mix(in srgb, currentColor 30%, white)}\
         #e{background:red;background:url(a.png) red, blue}</style>\
         <div id=a></div><div id=b></div><div id=c></div><div id=d></div><div id=e></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  for selector in ["#a", "#b", "#c", "#e"] {
    assert_eq!(
      get(selector, "background-color").as_deref(),
      Some("red"),
      "{selector}"
    );
    assert_eq!(
      get(selector, "background-image").as_deref(),
      Some("none"),
      "{selector}"
    );
  }
  assert_eq!(get("#d", "background-size").as_deref(), Some("cover, auto"));
  assert_eq!(
    get("#d", "background-color").as_deref(),
    Some("color(srgb 0.7 0.7 0.7)")
  );
}

#[test]
fn svg_width_and_height_attributes_are_css_lengths_like_chrome() {
  let doc = Document::parse(
    r#"<style>#c { width: 30px }</style><svg id="a" width="1em" height="50%"></svg><svg id="b" width="20" height="bad"></svg><svg id="c" width="10"></svg>"#,
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let size = |selector| {
    [Prop::WIDTH, Prop::HEIGHT].map(|prop| {
      computed.values[element(&doc, selector)]
        .get(prop)
        .map(str::to_owned)
    })
  };
  assert_eq!(size("#a"), [Some("1em".into()), Some("50%".into())]);
  assert_eq!(size("#b"), [Some("20px".into()), None]);
  assert_eq!(size("#c")[0].as_deref(), Some("30px"));
}

#[test]
fn computed_defaults_and_logical_names_read_like_chrome() {
  let doc = Document::parse(
    "<style>#p{color:rgb(1,2,3)} #c{color:initial;text-decoration:underline dotted;outline:2px dashed red;border-block-end:3px solid;font-stretch:condensed;caret-color:auto}</style><div id=p><p id=c></p></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#p", "transition", "all"),
    ("#p", "animation", "none"),
    ("#p", "text-decoration", "none"),
    ("#p", "outline", "rgb(1, 2, 3) none 3px"),
    ("#p", "caret-color", "rgb(1, 2, 3)"),
    ("#p", "font-stretch", "100%"),
    ("#p", "border-spacing", "0px"),
    ("#p", "caption-side", "top"),
    ("#p", "margin-block", "0px"),
    ("#c", "color", "rgb(0, 0, 0)"),
    ("#c", "text-decoration", "underline dotted"),
    ("#c", "outline", "rgb(255, 0, 0) dashed 2px"),
    ("#c", "border-block-end-width", "3px"),
    ("#c", "font-stretch", "75%"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
}

#[test]
fn border_shorthands_set_and_reset_border_images_like_chrome() {
  let doc = Document::parse(
    "<style>#a{border-image:linear-gradient(red,blue) 1;border:1px solid}#b{border:1px solid;border-image:url(a.png) 30 / 2px round}\
         #c{border-image:url(a.png) 30;border-image:red 1}#d{border-image:linear-gradient(red,blue) 1;border-image-slice:20 fill}</style>\
         <div id=a></div><div id=b></div><div id=c></div><div id=d></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#a", "border-image-source"), None);
  assert_eq!(
    get("#b", "border-image-source").as_deref(),
    Some("url(a.png)")
  );
  assert_eq!(get("#b", "border-image-width").as_deref(), Some("2px"));
  assert_eq!(get("#b", "border-image-repeat").as_deref(), Some("round"));
  assert_eq!(get("#c", "border-image-slice").as_deref(), Some("30"));
  assert_eq!(get("#d", "border-image-slice").as_deref(), Some("20 fill"));
}

#[test]
fn computed_times_resolve_math_like_chrome() {
  let doc = Document::parse(
    "<style>i{--i:2;animation:spin calc(420ms + var(--i) * 37ms) infinite;animation-delay:calc(var(--i) * -91ms);transition-duration:max(1s, 200ms)}</style><i id=a></i>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let id = element(&doc, "#a");
  let get = |name| {
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  assert_eq!(
    [
      "animation-duration",
      "animation-delay",
      "transition-duration"
    ]
    .map(get),
    ["0.494s", "-0.182s", "1s"]
  );
}

#[test]
fn registered_properties_in_var_cycles_are_unset() {
  let doc = Document::parse(
    "<style>@property --a{syntax:'<length>';inherits:true;initial-value:1px}@property --b{syntax:'<length>';inherits:false;initial-value:2px}#p{--a:5px;--b:6px}#c{--a:var(--b);--b:var(--a);--u:var(--v);--v:var(--u);width:var(--a);height:var(--b);min-width:var(--u,7px)}</style><div id=p><div id=c></div></div>",
  );
  assert_eq!(styles_of(&doc, "#c", "width").as_deref(), Some("5px"));
  assert_eq!(styles_of(&doc, "#c", "height").as_deref(), Some("2px"));
  assert_eq!(styles_of(&doc, "#c", "min-width").as_deref(), Some("7px"));
}

#[test]
fn computed_lengths_svg_lengths_weights_and_math_print_like_chrome() {
  let doc = Document::parse(
    "<style>#a{line-height:1e6;stroke-width:2;stroke-dasharray:1 2;r:5;font-weight:300;font-weight:1001;min-width:calc((50% + 10px) * 2);max-width:min(10%, 20px)}#b{font-size:13px;line-height:1.15;stroke-dasharray:10%,2px;stroke-dashoffset:3;font-weight:calc(2000);width:calc(100% - (2 * 10px));margin-left:calc(10% + 5px);transform:rotate(90deg);display:none}#c{line-height:1e40;font-weight:300;font-weight:0.5;column-gap:calc(1em + 10%)}#d{line-height:1e-10;font-weight:calc(0.5)}</style><div id=a></div><div id=b></div><div id=c></div><div id=d></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#a", "line-height", "1.6e+07px"),
    ("#a", "stroke-width", "2px"),
    ("#a", "stroke-dasharray", "1px, 2px"),
    ("#a", "r", "5px"),
    ("#a", "cx", "0px"),
    ("#a", "rx", "auto"),
    ("#a", "font-weight", "300"),
    ("#a", "min-width", "calc(100% + 20px)"),
    ("#a", "max-width", "min(10%, 20px)"),
    ("#b", "line-height", "14.95px"),
    ("#b", "stroke-dasharray", "10%, 2px"),
    ("#b", "stroke-dashoffset", "3px"),
    ("#b", "font-weight", "1000"),
    ("#b", "width", "calc(100% - 20px)"),
    ("#b", "margin-left", "calc(10% + 5px)"),
    ("#b", "transform", "none"),
    ("#c", "line-height", "3.40282e+38px"),
    ("#c", "font-weight", "300"),
    ("#c", "column-gap", "calc(10% + 16px)"),
    ("#d", "line-height", "1.6e-09px"),
    ("#d", "font-weight", "1"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
  for (name, value, expected) in [
    ("width", "calc(1e1px + 2e0%)", "calc(2% + 10px)"),
    ("width", "calc(2px + 1em + 3px)", "calc(1em + 5px)"),
    (
      "width",
      "calc(10px + 2% - 1vw + 1em + 1rem)",
      "calc(2% + 1em + 10px + 1rem - 1vw)",
    ),
    ("width", "calc((50% + 10px) * 2)", "calc(100% + 20px)"),
    ("width", "calc(1em - 1em)", "calc(0em)"),
    ("width", "calc(1in + 1em)", "calc(1em + 96px)"),
    ("width", "calc(10px/3 + 1em)", "calc(1em + 3.33333px)"),
    (
      "width",
      "calc(0.5 * (1vw + 1vh) - 1px)",
      "calc(-1px + 0.5vh + 0.5vw)",
    ),
    (
      "width",
      "calc(10px - min(1em, 5px))",
      "calc(10px - min(1em, 5px))",
    ),
    (
      "width",
      "calc(2 * min(1em, 5px))",
      "calc(2 * min(1em, 5px))",
    ),
    (
      "width",
      "clamp(1em, 10px + 2%, 3em)",
      "clamp(1em, 2% + 10px, 3em)",
    ),
    (
      "width",
      "round(up, 10px + 1em, 1em)",
      "round(up, 1em + 10px, 1em)",
    ),
    ("margin-left", "calc(-1 * (1em + 2px))", "calc(-1em - 2px)"),
    (
      "transform",
      "translate(calc(2px + 1em), calc(10% + 10%))",
      "translate(calc(1em + 2px), calc(20%))",
    ),
    ("padding-left", "CALC(1EM + 2PX)", "calc(1em + 2px)"),
  ] {
    assert_eq!(specified(name, value), expected, "{name}: {value}");
  }
  for (weight, kept) in [
    ("1001", false),
    ("0", false),
    ("100 1001", false),
    ("200 900", true),
    ("1000", true),
  ] {
    let face = Declarations::descriptors(&format!("font-weight:{weight}"));
    assert_eq!(face.0.len(), usize::from(kept), "{weight}");
  }
}

#[test]
fn computed_numbers_print_like_chrome() {
  let doc = Document::parse(
    "<style>#a{z-index:1.5e1;order:+5;column-count:03;flex-grow:2e0;flex-shrink:.25;animation-iteration-count:2,3.0}#b{z-index:-0;column-count:2E1;flex-grow:1.0;order:99999999999;opacity:1e-10}#c{z-index:-2147483649;flex-grow:1e40;flex-shrink:1e-10;opacity:1e40}#d{flex-grow:3.4e38;flex-shrink:1234567;order:1e1}#e{flex-grow:1e7;flex-shrink:1e-7;tab-size:0.1234567}#f{flex-grow:0.00001;flex-shrink:0.0001}</style><div id=a></div><div id=b></div><div id=c></div><div id=d></div><div id=e></div><div id=f></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#a", "z-index", "auto"),
    ("#a", "order", "5"),
    ("#a", "column-count", "3"),
    ("#a", "flex-grow", "2"),
    ("#a", "flex-shrink", "0.25"),
    ("#a", "animation-iteration-count", "2, 3"),
    ("#b", "z-index", "0"),
    ("#b", "column-count", "auto"),
    ("#b", "flex-grow", "1"),
    ("#b", "order", "2147483647"),
    ("#b", "opacity", "1e-10"),
    ("#c", "z-index", "-2147483648"),
    ("#c", "flex-grow", "3.40282e+38"),
    ("#c", "flex-shrink", "1e-10"),
    ("#c", "opacity", "1"),
    ("#d", "flex-grow", "3.4e+38"),
    ("#d", "flex-shrink", "1.23457e+06"),
    ("#d", "order", "0"),
    ("#e", "flex-grow", "1e+07"),
    ("#e", "flex-shrink", "1e-07"),
    ("#e", "tab-size", "0.123457"),
    ("#f", "flex-grow", "1e-05"),
    ("#f", "flex-shrink", "0.0001"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
}

#[test]
fn content_visibility_and_intrinsic_sizes_parse_like_chrome() {
  for (name, value, valid) in [
    ("content-visibility", "auto", true),
    ("content-visibility", "foo", false),
    ("contain-intrinsic-size", "auto 10px", true),
    ("contain-intrinsic-size", "auto none", true),
    ("contain-intrinsic-size", "10px 20px 30px", false),
    ("contain-intrinsic-size", "auto 1px auto 2px", true),
    ("contain-intrinsic-size", "auto", false),
    ("contain-intrinsic-width", "auto none", true),
    ("contain-intrinsic-width", "10px 20px", false),
    ("contain-intrinsic-height", "-1px", false),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
  let doc = Document::parse(
    "<style>#a{contain-intrinsic-size:auto 70px}#b{contain-intrinsic-size:80px 40px}#c{contain-intrinsic-block-size:auto 5px;contain-intrinsic-inline-size:none}</style><div id=a></div><div id=b></div><div id=c hidden=until-found></div><div id=d hidden></div><div id=e style='--s:10px 20px;contain-intrinsic-size:var(--s)'></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector, name| {
    let id = element(&doc, selector);
    resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    )
  };
  for (selector, name, expected) in [
    ("#a", "contain-intrinsic-size", "auto 70px"),
    ("#a", "contain-intrinsic-height", "auto 70px"),
    ("#b", "contain-intrinsic-size", "80px 40px"),
    ("#c", "contain-intrinsic-size", "none auto 5px"),
    ("#c", "display", "block"),
    ("#c", "content-visibility", "hidden"),
    ("#d", "display", "none"),
    ("#d", "content-visibility", "visible"),
    ("#e", "contain-intrinsic-width", "10px"),
    ("#e", "contain-intrinsic-height", "20px"),
  ] {
    assert_eq!(get(selector, name), expected, "{selector} {name}");
  }
}

#[test]
fn registered_syntax_idents_are_case_sensitive() {
  let doc = Document::parse(
    "<style>@property --a{syntax:'Foo';inherits:false;initial-value:Foo}@property --b{syntax:'foo+';inherits:false;initial-value:foo}@property --c{syntax:'<length> | Auto';inherits:false;initial-value:1px}#t{--a:foo;--b:foo FOO;--c:auto}#u{--a:Foo;--b:foo foo;--c:Auto}</style><div id=t></div><div id=u></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("#t", "--a").as_deref(), Some("Foo"));
  assert_eq!(get("#t", "--b").as_deref(), Some("foo"));
  assert_eq!(get("#t", "--c").as_deref(), Some("1px"));
  assert_eq!(get("#u", "--a").as_deref(), Some("Foo"));
  assert_eq!(get("#u", "--b").as_deref(), Some("foo foo"));
  assert_eq!(get("#u", "--c").as_deref(), Some("Auto"));
  for (syntax, initial, valid) in [
    ("Foo", "foo", false),
    ("foo", "FOO", false),
    ("Foo+", "Foo foo", false),
    ("foo | <length>", "FOO", false),
    ("Foo-Bar", "Foo-Bar", true),
    ("Foo#", "Foo,Foo", true),
  ] {
    let rule = format!("@property --x{{syntax:'{syntax}';inherits:false;initial-value:{initial}}}");
    assert_eq!(
      Stylesheet::parse(&rule).source().contains("@property --x"),
      valid,
      "{rule}"
    );
  }
}

#[test]
fn registered_values_compute_as_their_first_matching_type() {
  use crate::css::value::grammar::computed;
  let of = |syntax: &str, value: &str| computed(syntax, value, None).0;
  assert_eq!(of("<custom-ident> | <color>", "red"), "red");
  assert_eq!(of("<color> | <custom-ident>", "red"), "rgb(255, 0, 0)");
  assert_eq!(of("<length> | <color>", "red"), "rgb(255, 0, 0)");
  assert_eq!(of("<length-percentage>", "max(1px, 5%)"), "max(1px, 5%)");
  assert_eq!(
    of("<length-percentage>", "calc(5% - 1px)"),
    "calc(5% - 1px)"
  );
}

#[test]
fn keyword_properties_that_only_compute_pass_supports_like_chrome() {
  for (name, value, supported) in [
    ("touch-action", "none", true),
    ("touch-action", "pan-x pinch-zoom", true),
    ("touch-action", "manipulation", true),
    ("touch-action", "left", false),
    ("touch-action", "pan-x pan-left", false),
    ("touch-action", "pan-left pan-up pinch-zoom", true),
    ("touch-action", "pinch-zoom pinch-zoom", false),
    ("print-color-adjust", "exact", true),
    ("-webkit-print-color-adjust", "exact", true),
    ("print-color-adjust", "none", false),
    ("forced-color-adjust", "none", true),
    ("text-size-adjust", "100%", true),
    ("-webkit-text-size-adjust", "none", true),
    ("text-size-adjust", "10px", false),
    ("text-orientation", "upright", true),
    ("speak", "none", true),
  ] {
    assert_eq!(
      crate::css::value::grammar::supports(name, value),
      Some(supported),
      "{name}: {value}"
    );
  }
}

#[test]
fn text_and_font_values_parse_and_compute_like_chrome() {
  for (name, value, supported) in [
    ("font-variant", "all-small-caps tabular-nums", true),
    ("font-variant", "normal none", false),
    ("font-variant-caps", "super", false),
    ("font-variant-numeric", "lining-nums oldstyle-nums", false),
    ("font-size-adjust", "cap-height .7", true),
    ("font-size-adjust", "from-font", false),
    ("hyphens", "auto", true),
    ("hyphens", "all", false),
    ("hyphenate-character", "'='", true),
    ("hyphenate-character", "'=' '-'", false),
    ("text-indent", "hanging 2em each-line", true),
    ("text-indent", "hanging", false),
    ("text-underline-position", "under left", true),
    ("text-underline-position", "left right", false),
    ("text-decoration-skip-ink", "none", true),
    ("text-emphasis", "filled red", true),
    ("text-emphasis", "red open circle", true),
    ("text-emphasis", "filled red dot", false),
    ("text-emphasis", "red blue", false),
    ("text-emphasis-style", "'x'", true),
    ("text-emphasis-style", "filled 'x'", false),
    ("text-emphasis-style", "dot circle", false),
    ("text-emphasis-position", "left under", true),
    ("text-emphasis-position", "left", false),
    ("-webkit-text-emphasis-color", "red", true),
  ] {
    assert_eq!(
      crate::css::value::grammar::supports(name, value),
      Some(supported),
      "{name}: {value}"
    );
  }
  let doc = Document::parse(
    "<p style='font:italic small-caps 20px Times;font-variant-position:super'><b style='font-variant:ruby unicase'></b></p>\
         <i style='font:20px Times;text-indent:each-line 1em'></i>",
  );
  let styles = styles(&doc, 800., 600.);
  let get = |selector, name| styles[element(&doc, selector)].get(name).cloned();
  assert_eq!(get("p", "font-variant-caps").as_deref(), Some("small-caps"));
  assert_eq!(get("p", "font-variant-position").as_deref(), Some("super"));
  assert_eq!(get("b", "font-variant-caps").as_deref(), Some("unicase"));
  assert_eq!(get("b", "font-variant-east-asian").as_deref(), Some("ruby"));
  assert_eq!(get("b", "font-variant-position").as_deref(), Some("normal"));
  assert_eq!(get("i", "font-variant-caps").as_deref(), Some("normal"));
  assert_eq!(get("i", "text-indent").as_deref(), Some("20px each-line"));
}

#[test]
fn zoom_multiplies_along_the_tree_and_scales_lengths() {
  let doc = Document::parse(
    r#"<style>
            #a { zoom: 200%; font-size: 10px; line-height: 12px; }
            #b { zoom: 1.5; font-size: 2em; }
            #c { zoom: 0; }
        </style><div id="a"><div id="b"><div id="c"></div></div></div>"#,
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let (a, b, c) = (
    element(&doc, "#a"),
    element(&doc, "#b"),
    element(&doc, "#c"),
  );
  let style = |id: usize, prop| computed.values[id].get(prop);
  assert_eq!(style(a, Prop::ZOOM), Some("2"));
  assert_eq!(style(c, Prop::ZOOM), Some("1"));
  assert_eq!(style(a, Prop::FONT_SIZE), Some("10px"));
  assert_eq!(style(a, Prop::LINE_HEIGHT), Some("12px"));
  assert_eq!(style(b, Prop::FONT_SIZE), Some("20px"));
  let units = |id: usize| computed.lengths[id];
  assert_eq!(units(a).font.em, 20.);
  assert_eq!(units(a).font.lh, 24.);
  assert_eq!(units(b).font.em, 60.);
  assert_eq!(units(c).font.zoom, 3.);
  assert_eq!(units(b).resolve("10px", 0.), Some(30.));
  assert_eq!(units(b).resolve("1rem", 0.), Some(48.));
  assert_eq!(units(b).resolve("50%", 100.), Some(50.));
  assert_eq!(units(b).unzoomed().resolve("1em", 0.), Some(20.));
}

#[test]
fn zoom_takes_non_negative_numbers_and_percentages() {
  for (value, valid) in [
    ("normal", true),
    ("0", true),
    ("1.5", true),
    ("50%", true),
    ("calc(2)", true),
    ("-1", false),
    ("-50%", false),
    ("reset", false),
    ("1px", false),
    ("auto", false),
  ] {
    assert_eq!(supports("zoom", value), Some(valid), "{value}");
  }
}

#[test]
fn zoom_prints_like_chrome_and_inherits_css_pixels() {
  let doc = Document::parse(
    r#"<style>
            #a { zoom: 2; font-size: 10px; width: 3em; }
            #b { width: inherit; }
            #c { zoom: 1e20; }
        </style><div id="a"><div id="b"></div></div><div id="c"><div id="d"></div></div>"#,
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let style = |selector| &computed.values[element(&doc, selector)];
  assert_eq!(style("#b").get(Prop::WIDTH), Some("30px"));
  assert_eq!(style("#c").get(Prop::ZOOM), Some("1e+20"));
  assert_eq!(computed.lengths[element(&doc, "#d")].font.zoom, 5e5);
}

#[test]
fn shorthand_keywords_match_without_case() {
  let doc = Document::parse(
    r#"<style>#b{border:1px SOLID red}#g{background:url(a.png) NO-REPEAT}#q{background:url("a).PNG") RED}#f{font:BOLD 12px Arial}#o{outline:2px DOTTED blue}</style><p id=b></p><p id=g></p><p id=q></p><p id=f></p><p id=o></p>"#,
  );
  let get = |selector, name| styles_of(&doc, selector, name);
  assert_eq!(get("#b", "border-top-style").as_deref(), Some("solid"));
  assert_eq!(get("#g", "background-repeat").as_deref(), Some("no-repeat"));
  let image = get("#q", "background-image").unwrap_or_default();
  assert!(image.contains("a).PNG"), "{image}");
  assert_eq!(get("#f", "font-weight").as_deref(), Some("700"));
  assert_eq!(get("#f", "font-family").as_deref(), Some("Arial"));
  assert_eq!(get("#o", "outline-style").as_deref(), Some("dotted"));
}

// Like Chrome 156.
#[test]
fn scroll_state_container_types_and_queries_keep_chrome_text() {
  assert_eq!(
    specified("container-type", "scroll-state inline-size"),
    "inline-size scroll-state"
  );
  let doc = Document::parse("<style>div{container:a / scroll-state size}</style><div></div>");
  assert_eq!(
    styles(&doc, 800., 600.)[element(&doc, "div")]["container-type"],
    "size scroll-state"
  );
  for text in [
    "scroll-state(stuck: top)",
    "scroll-state((stuck: top) or (stuck: bottom))",
    "scroll-state(stuck)",
  ] {
    let sheet = crate::css::sheet::Stylesheet::parse(&format!("@container {text}{{.a{{}}}}"));
    let crate::css::sheet::Rule::Container(_, _, query, _) = &*sheet.0[0] else {
      panic!("{text}");
    };
    assert_eq!(query.source(), text);
  }
}

#[test]
fn animation_math_times_stay_times() {
  assert_eq!(
    specified("animation", "calc(1s) spin"),
    "calc(1s) ease 0s 1 normal none running spin"
  );
  assert_eq!(
    specified("animation", "spin 1s calc(2s)"),
    "1s ease calc(2s) 1 normal none running spin"
  );
}

#[test]
fn width_keywords_compute_to_pixels_in_longhands() {
  let doc = Document::parse(
    "<style>div{border-style:solid;outline-style:solid;columns:2;column-rule-style:solid}#a{border-width:thin;outline-width:thick;column-rule-width:thin}#b{border-top-width:thick;outline-width:medium}#c{border:thin solid;border-right-width:thick}#d{zoom:2;border-top-width:thin}</style><div id=a></div><div id=b></div><div id=c></div><div id=d></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let get = |selector: &str, prop: Prop| computed.values[element(&doc, selector)].get(prop);
  for (selector, prop, value) in [
    ("#a", Prop::BORDER_TOP_WIDTH, "1px"),
    ("#a", Prop::BORDER_LEFT_WIDTH, "1px"),
    ("#a", Prop::OUTLINE_WIDTH, "5px"),
    ("#a", Prop::COLUMN_RULE_WIDTH, "1px"),
    ("#b", Prop::BORDER_TOP_WIDTH, "5px"),
    ("#b", Prop::OUTLINE_WIDTH, "3px"),
    ("#c", Prop::BORDER_TOP_WIDTH, "1px"),
    ("#c", Prop::BORDER_RIGHT_WIDTH, "5px"),
    ("#d", Prop::BORDER_TOP_WIDTH, "1px"),
  ] {
    assert_eq!(get(selector, prop), Some(value), "{selector} {prop:?}");
  }
}

#[test]
fn background_position_axes_merge_in_cascade_order() {
  assert_eq!(
    supports("background-position-x", "right 5px, center"),
    Some(true)
  );
  assert_eq!(supports("background-position-y", "bottom"), Some(true));
  assert_eq!(supports("background-position-x", "top"), Some(false));
  assert_eq!(supports("background-position-x", "10px 20px"), Some(false));
  assert_eq!(supports("background-position-x", "x-start"), Some(false));
  let doc = Document::parse(
    "<style>#a{background-position:10px 20px;background-position-x:right 5px} #b{background-position-y:bottom;background-position:1px 2px} #c{background-position-x:30%, 4px} #d{background-position:right 3px bottom 4px; background-position-y:7px}</style><div id=a></div><div id=b></div><div id=c></div><div id=d></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let style = |selector| &computed.values[element(&doc, selector)];
  for (selector, expected) in [
    ("#a", "right 5px top 20px"),
    ("#b", "1px 2px"),
    ("#c", "30% 0%"),
    ("#d", "right 3px top 7px"),
  ] {
    assert_eq!(
      style(selector).get(Prop::BACKGROUND_POSITION),
      Some(expected),
      "{selector}"
    );
    assert_eq!(style(selector).get(Prop::BACKGROUND_POSITION_X), None);
  }
  let read = |selector, name| {
    resolved(
      style(selector),
      &Lengths::new(16., 800., 600.),
      name,
      Some([200., 100.]),
      &|| [200., 100.],
      &Registry::default(),
    )
  };
  assert_eq!(read("#a", "background-position-x"), "calc(100% - 5px)");
  assert_eq!(read("#d", "background-position-y"), "7px");
}

#[test]
fn clip_rect_clips_absolute_boxes() {
  assert_eq!(supports("clip", "rect(0, 0, 0, 0)"), Some(true));
  assert_eq!(supports("clip", "rect(1px 2px 3px auto)"), Some(true));
  assert_eq!(supports("clip", "rect(10%, 1px, 1px, 1px)"), Some(false));
  assert_eq!(supports("clip", "rect(1px, 2px, 3px)"), Some(false));
  assert_eq!(supports("clip", "inset(1px)"), Some(false));
  let doc = Document::parse(
    "<style>div{clip:rect(1px, 20px, auto, 2em)}#a{position:absolute}#c{position:fixed;-webkit-clip-path:inset(3px)}</style><div id=a></div><div id=b></div><div id=c></div>",
  );
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let style = |selector| &computed.values[element(&doc, selector)];
  assert_eq!(
    style("#a").get(Prop::WEBKIT_CLIP_PATH),
    Some("inset(1px calc(100% - 20px) 0px 2em)")
  );
  assert_eq!(style("#b").get(Prop::WEBKIT_CLIP_PATH), None);
  assert_eq!(style("#c").get(Prop::CLIP_PATH), Some("inset(3px)"));
}

#[test]
fn grammars_take_what_chrome_takes() {
  // The answers of `CSS.supports()` in Chrome 156.
  for (name, value, valid) in [
    ("all", "inherit", true),
    ("all", "initial", true),
    ("all", "unset", true),
    ("all", "revert", true),
    ("all", "foo", false),
    ("all", "none", false),
    ("all", "var(--x)", true),
    ("aspect-ratio", "auto", true),
    ("aspect-ratio", "2", true),
    ("aspect-ratio", "16/9", true),
    ("aspect-ratio", "16 / 9", true),
    ("aspect-ratio", "auto 16/9", true),
    ("aspect-ratio", "16/9 auto", true),
    ("aspect-ratio", "0", true),
    ("aspect-ratio", "0/1", true),
    ("aspect-ratio", "-1", false),
    ("aspect-ratio", "foo", false),
    ("aspect-ratio", "1/0", true),
    ("aspect-ratio", "auto auto", false),
    ("aspect-ratio", "1 2", false),
    ("aspect-ratio", "calc(1 + 1)", true),
    ("aspect-ratio", "1.5 / 2.5", true),
    ("aspect-ratio", "16 / 9 / 2", false),
    ("aspect-ratio", "var(--r)", true),
    ("aspect-ratio", "auto var(--r)", true),
    ("rotate", "none", true),
    ("rotate", "45deg", true),
    ("rotate", "0", false),
    ("rotate", "x 45deg", true),
    ("rotate", "45deg y", true),
    ("rotate", "z 1turn", true),
    ("rotate", "1 0 0 45deg", true),
    ("rotate", "45deg 1 0 0", true),
    ("rotate", "1 0 45deg", false),
    ("rotate", "45", false),
    ("rotate", "x", false),
    ("rotate", "x y 45deg", false),
    ("rotate", "45deg 45deg", false),
    ("rotate", "calc(10deg * 2)", true),
    ("rotate", "0.5turn", true),
    ("scale", "none", true),
    ("scale", "1", true),
    ("scale", "1 2", true),
    ("scale", "1 2 3", true),
    ("scale", "50%", true),
    ("scale", "1 2 3 4", false),
    ("scale", "1px", false),
    ("scale", "none 1", false),
    ("scale", "calc(2)", true),
    ("translate", "none", true),
    ("translate", "10px", true),
    ("translate", "10px 20%", true),
    ("translate", "10px 20px 30px", true),
    ("translate", "10px 20px 30%", false),
    ("translate", "1", false),
    ("translate", "0", true),
    ("translate", "10px 20px 30px 40px", false),
    ("translate", "auto", false),
    ("translate", "calc(10% + 2px)", true),
    ("box-shadow", "none", true),
    ("box-shadow", "1px 2px", true),
    ("box-shadow", "1px 2px red", true),
    ("box-shadow", "red 1px 2px 3px 4px", true),
    ("box-shadow", "inset 1px 2px", true),
    ("box-shadow", "1px 2px inset red", true),
    ("box-shadow", "1px 2px, 3px 4px blue", true),
    ("box-shadow", "1px", false),
    ("box-shadow", "1px 2px 3px 4px 5px", false),
    ("box-shadow", "1px red 2px", false),
    ("box-shadow", "1px 2px -3px", false),
    ("box-shadow", "1px 2px 3px -4px", true),
    ("box-shadow", "inset inset 1px 2px", false),
    ("box-shadow", "red blue 1px 2px", false),
    ("box-shadow", "none, 1px 2px", false),
    ("box-shadow", "1px 2px foo", false),
    (
      "box-shadow",
      "0 0 #0000, 0 1px 3px 0 rgb(0 0 0 / 0.1)",
      true,
    ),
    ("box-shadow", "0 0 0 calc(1px + 2px) currentcolor", true),
    ("text-shadow", "none", true),
    ("text-shadow", "1px 2px", true),
    ("text-shadow", "1px 2px 3px red", true),
    ("text-shadow", "1px 2px 3px 4px", false),
    ("text-shadow", "inset 1px 2px", false),
    ("text-shadow", "red 1px 2px, 2px 2px", true),
    ("font-family", "Arial", true),
    ("font-family", r#""Helvetica Neue", sans-serif"#, true),
    ("font-family", "Helvetica Neue, Arial", true),
    ("font-family", "12px", false),
    ("font-family", "a, 12", false),
    ("font-family", "inherit", true),
    ("font-family", "Arial, inherit", false),
    (
      "font-family",
      "system-ui, -apple-system, BlinkMacSystemFont",
      true,
    ),
    ("font-family", "'a', b c", true),
    ("font-family", "default", false),
    ("font-family", "a, default", false),
    (
      "font-family",
      r#"ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji""#,
      true,
    ),
    ("font-family", "a,", false),
    ("font-family", r#""a" b"#, false),
    ("transition", "none", true),
    ("transition", "opacity 1s", true),
    ("transition", "opacity 1s ease-in 2s", true),
    ("transition", "all 0.3s cubic-bezier(0.4, 0, 0.2, 1)", true),
    ("transition", "opacity 1s, transform 2s", true),
    ("transition", "1s", true),
    ("transition", "opacity 1s 2s 3s", false),
    ("transition", "opacity transform 1s", false),
    ("transition", "none, opacity 1s", false),
    ("transition", "opacity 0", false),
    ("transition", "opacity 1s allow-discrete", true),
    (
      "transition",
      "display 1s allow-discrete, overlay 1s allow-discrete",
      true,
    ),
    ("transition", "opacity 1s foo(1)", false),
    (
      "transition",
      "color, background-color, border-color 150ms",
      true,
    ),
    ("transition", "--x 1s", true),
    ("transition", "1s linear(0, 1)", true),
    ("transition", "opacity 1s steps(4)", true),
    ("transition", "initial 1s", false),
    ("transition-property", "none", true),
    ("transition-property", "all", true),
    ("transition-property", "opacity, transform", true),
    ("transition-property", "opacity, none", false),
    (
      "transition-property",
      "color, background-color, border-color, text-decoration-color, fill, stroke, --tw-gradient-from",
      true,
    ),
    ("transition-property", "12px", false),
    ("transition-property", "inherit, opacity", false),
    ("transition-property", "a b", false),
    ("will-change", "auto", true),
    ("will-change", "transform", true),
    ("will-change", "transform, opacity", true),
    ("will-change", "scroll-position, contents", true),
    ("will-change", "auto, transform", false),
    ("will-change", "none", false),
    ("will-change", "will-change", false),
    ("will-change", "12px", false),
    ("will-change", "--x", true),
    ("grid-template-columns", "none", true),
    ("grid-template-columns", "1fr", true),
    ("grid-template-columns", "repeat(3, minmax(0, 1fr))", true),
    ("grid-template-columns", "[a] 1fr [b] 2fr [c]", true),
    (
      "grid-template-columns",
      "repeat(auto-fill, minmax(100px, 1fr))",
      true,
    ),
    (
      "grid-template-columns",
      "100px auto max-content min-content",
      true,
    ),
    ("grid-template-columns", "fit-content(100px) 1fr", true),
    ("grid-template-columns", "subgrid", true),
    ("grid-template-columns", "subgrid [a] [b]", true),
    ("grid-template-columns", "subgrid repeat(2, [a])", true),
    ("grid-template-columns", "[a] [b] 1fr", false),
    ("grid-template-columns", "1fr [a]", true),
    ("grid-template-columns", "[a]", false),
    ("grid-template-columns", "foo", false),
    ("grid-template-columns", "1px 2qq", false),
    ("grid-template-columns", "repeat(0, 1fr)", false),
    ("grid-template-columns", "repeat(2, )", false),
    ("grid-template-columns", "minmax(1fr, 2fr)", false),
    ("grid-template-columns", "minmax(10px, 1fr)", true),
    ("grid-template-columns", "repeat(2, [a] 1fr [b])", true),
    ("grid-template-columns", "-1px", false),
    ("grid-template-columns", "10%", true),
    ("grid-template-columns", "calc(100% - 10px) 1fr", true),
    (
      "grid-template-columns",
      "repeat(auto-fit, 100px) repeat(auto-fill, 100px)",
      false,
    ),
    ("grid-template-columns", "masonry", false),
    ("grid-template-columns", "1fr / 2fr", false),
    ("grid-template-columns", "[a b c] 10px", true),
    ("grid-template-columns", "repeat(2,1fr)", true),
    (
      "grid-template-columns",
      "minmax(min-content,max-content)",
      true,
    ),
    ("grid-template-columns", "repeat(auto-fill, 1fr)", false),
    ("grid-template-columns", "fit-content(1fr)", false),
    ("grid-auto-rows", "auto", true),
    ("grid-auto-rows", "1fr", true),
    ("grid-auto-rows", "minmax(0, 1fr) 100px", true),
    ("grid-auto-rows", "[a] 1fr", false),
    ("grid-auto-rows", "repeat(2, 1fr)", false),
    ("grid-auto-rows", "foo", false),
    ("grid-auto-rows", "min-content max-content", true),
    ("grid-row", "auto", true),
    ("grid-row", "1", true),
    ("grid-row", "1 / 3", true),
    ("grid-row", "span 2", true),
    ("grid-row", "span 2 / 5", true),
    ("grid-row", "a", true),
    ("grid-row", "a / b", true),
    ("grid-row", "1 a", true),
    ("grid-row", "span a", true),
    ("grid-row", "span 2 a", true),
    ("grid-row", "a span 2", false),
    ("grid-row", "2 span", true),
    ("grid-row", "0", false),
    ("grid-row", "-1", true),
    ("grid-row", "1.5", false),
    ("grid-row", "span -1", false),
    ("grid-row", "span 0", false),
    ("grid-row", "1 / 2 / 3", false),
    ("grid-row", "auto / span 2", true),
    ("grid-row", "span", false),
    ("grid-row", "span span 2", false),
    ("grid-row", "a b", false),
    ("grid-row", "1 2", false),
    ("grid-row", "calc(1 + 1)", true),
    ("grid-row", "1 / -1", true),
    ("grid-column-start", "auto", true),
    ("grid-column-start", "2 a", true),
    ("grid-column-start", "0", false),
    ("grid-column-start", "auto 1", false),
    ("grid-area", "a", true),
    ("grid-area", "1 / 2 / 3 / 4", true),
    ("grid-area", "1 / 2 / 3 / 4 / 5", false),
    ("grid-area", "a / b / span 2", true),
    ("grid-area", "span 2 / 1", true),
    ("grid-template-areas", "none", true),
    ("grid-template-areas", r#""a b" "c d""#, true),
    ("grid-template-areas", r#""a a" "b b""#, true),
    ("grid-template-areas", r#""a b" "c""#, false),
    ("grid-template-areas", r#""a b" "b a""#, false),
    ("grid-template-areas", r#"". a" "..a""#, true),
    ("grid-template-areas", r#""a . b""#, true),
    ("grid-template-areas", "foo", false),
    ("grid-template-areas", r#""a" foo"#, false),
    ("grid-template-areas", r#""a  b""#, true),
    ("grid-template-areas", r#""a...b" "a c b""#, true),
    ("border-radius", "1px", true),
    ("border-radius", "1px 2px 3px 4px", true),
    ("border-radius", "1px 2px 3px 4px 5px", false),
    ("border-radius", "10px / 20px", true),
    ("border-radius", "10px 20px / 30px 40px 50px", true),
    ("border-radius", "50%", true),
    ("border-radius", "-1px", false),
    ("border-radius", "1px / 2px / 3px", false),
    ("border-radius", "foo", false),
    ("border-radius", "10px/20px", true),
    ("border-radius", "calc(1px + 2%)", true),
    ("background-size", "cover", true),
    ("background-size", "contain", true),
    ("background-size", "auto", true),
    ("background-size", "100px", true),
    ("background-size", "50% auto", true),
    ("background-size", "auto auto", true),
    ("background-size", "cover, 10px 20px", true),
    ("background-size", "cover 10px", false),
    ("background-size", "-10px", false),
    ("background-size", "10px 20px 30px", false),
    ("background-size", "foo", false),
    ("mask-size", "contain, auto", true),
    ("background-position", "center", true),
    ("background-position", "left top", true),
    ("background-position", "right 10px bottom 20px", true),
    ("background-position", "10px 20px", true),
    ("background-position", "right 10px top", true),
    ("background-position", "left top 10px", true),
    ("background-position", "center top 10px", true),
    ("background-position", "top 10px center", true),
    ("background-position", "10px top", true),
    ("background-position", "top left", true),
    ("background-position", "left left", false),
    ("background-position", "10px 20px 30px", false),
    ("background-position", "center center", true),
    ("background-position", "0 0, 10px 20px", true),
    ("background-position", "foo", false),
    ("background-position", "right 10px center", true),
    ("background-position", "bottom 10px right", true),
    ("background-position", "center 10px top", false),
    ("background-position", "left, right", true),
    ("object-position", "center", true),
    ("object-position", "left top", true),
    ("object-position", "right 10px bottom 20px", true),
    ("object-position", "right 10px top", false),
    ("object-position", "10px 20px", true),
    ("object-position", "foo", false),
    ("perspective-origin", "10px 20px", true),
    ("perspective-origin", "right 10px top", false),
    ("transform-origin", "center", true),
    ("transform-origin", "left top", true),
    ("transform-origin", "10px 20px", true),
    ("transform-origin", "10px 20px 30px", true),
    ("transform-origin", "left top 10px", true),
    ("transform-origin", "top left", true),
    ("transform-origin", "10px top", true),
    ("transform-origin", "top 10px", false),
    ("transform-origin", "10px 20px 30%", false),
    ("transform-origin", "left", true),
    ("transform-origin", "50% 50% 0", true),
    ("transform-origin", "right bottom 2px", true),
    ("transform-origin", "center center", true),
    ("font-feature-settings", "normal", true),
    ("font-feature-settings", r#""liga""#, true),
    ("font-feature-settings", r#""liga" 0"#, true),
    ("font-feature-settings", r#""liga" on, "kern" off"#, true),
    ("font-feature-settings", r#""liga" 1.5"#, false),
    ("font-feature-settings", r#""lig""#, false),
    ("font-feature-settings", "liga", false),
    ("font-feature-settings", r#""liga" -1"#, true),
    ("font-variation-settings", "normal", true),
    ("font-variation-settings", r#""wght" 400"#, true),
    ("font-variation-settings", r#""wght" 400, "wdth" 75"#, true),
    ("font-variation-settings", r#""wght""#, false),
    ("font-variation-settings", r#""wght" on"#, false),
    ("quotes", "none", true),
    ("quotes", "auto", true),
    ("quotes", r#""a" "b""#, true),
    ("quotes", r#""a" "b" "c" "d""#, true),
    ("quotes", r#""a""#, false),
    ("quotes", "foo", false),
    ("quotes", r#""a" b"#, false),
    ("counter-increment", "none", true),
    ("counter-increment", "a", true),
    ("counter-increment", "a 2", true),
    ("counter-increment", "a b", true),
    ("counter-increment", "a 2 b -1", true),
    ("counter-increment", "2", false),
    ("counter-increment", "a 1.5", false),
    ("counter-increment", "none a", false),
    ("counter-increment", "list-item", true),
    ("counter-increment", "a 2 3", false),
    ("counter-increment", "reversed(a)", false),
    ("counter-reset", "none", true),
    ("counter-reset", "a", true),
    ("counter-reset", "reversed(a)", false),
    ("counter-reset", "reversed(a) 5", false),
    ("counter-reset", "a 0", true),
    ("counter-reset", "reversed(1)", false),
    ("cursor", "auto", true),
    ("cursor", "pointer", true),
    ("cursor", "url(a.png), pointer", true),
    ("cursor", "url(a.png) 2 3, auto", true),
    ("cursor", "url(a.png)", false),
    ("cursor", "foo", false),
    ("cursor", "pointer, auto", false),
    ("cursor", "url(a.png) 2, auto", false),
    ("cursor", "-webkit-grab", true),
    ("cursor", "zoom-in", true),
    ("cursor", r#"image-set("a.png" 1x), pointer"#, true),
    ("stroke-dasharray", "none", true),
    ("stroke-dasharray", "1", true),
    ("stroke-dasharray", "1 2", true),
    ("stroke-dasharray", "1, 2", true),
    ("stroke-dasharray", "1px 2%", true),
    ("stroke-dasharray", "-1", false),
    ("stroke-dasharray", "foo", false),
    ("stroke-dasharray", "1,2,3", true),
    ("fill", "none", true),
    ("fill", "red", true),
    ("fill", "url(#a)", true),
    ("fill", "url(#a) red", true),
    ("fill", "url(#a) none", true),
    ("fill", "context-fill", true),
    ("fill", "red blue", false),
    ("fill", "foo", false),
    ("fill", "currentcolor", true),
    ("stroke", "url(#a) blue", true),
    ("columns", "auto", true),
    ("columns", "2", true),
    ("columns", "10px", true),
    ("columns", "2 10px", true),
    ("columns", "10px 2", true),
    ("columns", "auto auto", true),
    ("columns", "auto 2", true),
    ("columns", "2 3", false),
    ("columns", "10px 20px", false),
    ("columns", "0", true),
    ("columns", "-1", false),
    ("columns", "auto auto auto", false),
    ("columns", "foo", false),
    ("list-style-type", "disc", true),
    ("list-style-type", "none", true),
    ("list-style-type", r#""-""#, true),
    ("list-style-type", "foo", true),
    ("list-style-type", "12", false),
    ("list-style-type", "a b", false),
    ("list-style-type", r#"symbols(cyclic "*")"#, true),
    ("translate", "-50% -50%", true),
    ("translate", "1px 2px 0", true),
    ("rotate", "-45deg", true),
    ("rotate", "1rad", true),
    ("rotate", "0deg", true),
    ("scale", "-1 1", true),
    ("transition", "opacity .3s ease,transform .3s ease", true),
    ("transition", "none 0s ease 0s", true),
    ("transition", "all", true),
    ("box-shadow", "rgba(0,0,0,.5) 0px 1px 2px 0px", true),
    ("box-shadow", "inset 0 1px 0 hsla(0,0%,100%,.15)", true),
    ("box-shadow", " 0 0 0 calc(2px + 0px) #3b82f6", true),
    (
      "box-shadow",
      "0 0 0 0 color-mix(in oklab, red 50%, transparent)",
      true,
    ),
    ("box-shadow", "1em 1em 2em light-dark(red, blue)", true),
    ("font-family", r#"\5FAE\8F6F\96C5\9ED1"#, true),
    ("font-family", "a,b", true),
    ("font-family", "Font Awesome 5 Free", false),
    (
      "grid-template-columns",
      "repeat(auto-fill,minmax(min(200px,100%),1fr))",
      true,
    ),
    ("grid-template-columns", "minmax(auto, 1fr)", true),
    ("grid-template-columns", "repeat(2, 1fr) 100px", true),
    ("grid-template-columns", "repeat(var(--n), 1fr)", true),
    ("grid-template-columns", "1fr min(100px, 50%)", true),
    (
      "grid-template-columns",
      "clamp(100px, 50%, 300px) 1fr",
      true,
    ),
    (
      "grid-template-columns",
      "repeat(auto-fill, 200px [a])",
      true,
    ),
    ("grid-template-rows", "auto 1fr auto", true),
    ("grid-template-rows", "masonry", false),
    ("grid-template-rows", "subgrid", true),
    ("grid-auto-rows", "minmax(100px, auto)", true),
    ("border-radius", "0 0 4px 4px", true),
    ("border-radius", "calc(infinity * 1px)", true),
    ("border-radius", "var(--r)", true),
    ("background-size", "0 0", true),
    ("background-position", "50%", true),
    ("background-position", "right -10px top 5px", true),
    ("background-position", "calc(100% - 10px) 50%", true),
    ("background-position", "top", true),
    ("transform-origin", "0 0", true),
    ("transform-origin", "right 10px", true),
    ("counter-reset", "section 0 sub-section", true),
    ("quotes", r#""«" "»" "‹" "›""#, true),
    ("quotes", "'a' 'b'", true),
    ("cursor", "default", true),
    ("cursor", r#"url("a.svg") 4 4, auto"#, true),
    ("grid-area", "auto / auto / auto / auto", true),
    ("grid-column", "1 / -1", true),
    ("grid-column", "span 2 / span 2", true),
    ("font-feature-settings", "'liga' 0, 'clig' 0", true),
    ("grid-template-areas", r#""a""#, true),
    ("grid-template-areas", r#"". .""#, true),
    ("grid-template-areas", r#""a b c"   "a b c""#, true),
    ("stroke-dasharray", "0", true),
    ("stroke-dasharray", "calc(2px + 1px) 3", true),
    ("columns", "12em auto", true),
    ("fill", "currentColor", true),
    ("fill", "rgb(0 0 0 / .5)", true),
    ("transition-property", "-webkit-transform", true),
    ("background-repeat", "repeat", true),
    ("background-repeat", "no-repeat", true),
    ("background-repeat", "repeat-x", true),
    ("background-repeat", "repeat no-repeat", true),
    ("background-repeat", "space round", true),
    ("background-repeat", "repeat-x repeat", false),
    ("background-repeat", "foo", false),
    ("background-repeat", "repeat, no-repeat", true),
    ("background-repeat", "repeat repeat repeat", false),
    ("container", "none", true),
    ("container", "a", true),
    ("container", "a b", true),
    ("container", "a / size", true),
    ("container", "a / inline-size", true),
    ("container", "a / normal", true),
    ("container", "/ size", false),
    ("container", "a / foo", false),
    ("container", "a / size inline-size", false),
    ("container", "none / size", true),
    ("container", "a / normal size", false),
    ("container", "a / scroll-state", true),
    ("container", "a / size scroll-state", true),
    ("list-style-type", "symbols(\"a\" \"b\")", true),
    ("list-style-type", "symbols(fixed \"a\")", true),
    ("list-style-type", "symbols(numeric \"0\")", false),
    ("list-style-type", "symbols(additive \"x\")", false),
    ("list-style-type", "symbols(cyclic)", false),
    ("list-style-type", "symbols(cyclic url(a.png))", false),
    ("list-style", "symbols(cyclic \"*\") inside", true),
    ("container-type", "scroll-state", true),
    ("container-type", "size scroll-state", true),
    ("container-type", "scroll-state inline-size", true),
    ("container-type", "normal scroll-state", false),
    ("container-type", "size inline-size", false),
    ("container-type", "scroll-state scroll-state", false),
    ("container", "and", false),
    ("container", "a, b", false),
    ("container", "12", false),
    ("text-decoration", "none", true),
    ("text-decoration", "underline", true),
    ("text-decoration", "underline overline", true),
    ("text-decoration", "underline dotted red", true),
    ("text-decoration", "red underline", true),
    ("text-decoration", "underline 2px", true),
    ("text-decoration", "underline from-font", true),
    ("text-decoration", "underline auto", true),
    ("text-decoration", "underline underline", false),
    ("text-decoration", "none underline", false),
    ("text-decoration", "dotted", true),
    ("text-decoration", "red", true),
    ("text-decoration", "2px", true),
    ("text-decoration", "underline red blue", false),
    ("text-decoration", "foo", false),
    ("text-decoration", "underline 10%", true),
    ("text-decoration", "spelling-error", true),
    ("text-box-edge", "auto", true),
    ("text-box-edge", "text", true),
    ("text-box-edge", "cap alphabetic", true),
    ("text-box-edge", "ex", false),
    ("text-box-edge", "ideographic ideographic-ink", false),
    ("text-box-edge", "text text", true),
    ("text-box-edge", "alphabetic", false),
    ("text-box-edge", "cap", false),
    ("text-box-edge", "auto text", false),
    ("text-box-edge", "foo", false),
    ("text-box", "normal", true),
    ("text-box", "trim-both", true),
    ("text-box", "trim-start cap alphabetic", true),
    ("text-box", "cap alphabetic trim-end", true),
    ("text-box", "none", true),
    ("text-box", "none text", true),
    ("text-box", "trim-both auto", true),
    ("text-box", "auto", true),
    ("text-box", "normal trim-both", false),
    ("text-box", "foo", false),
    ("list-style", "none", true),
    ("list-style", "disc", true),
    ("list-style", "inside", true),
    ("list-style", "square inside", true),
    ("list-style", "inside square url(a.png)", true),
    ("list-style", "url(a.png)", true),
    ("list-style", "none none", true),
    ("list-style", "none disc", true),
    ("list-style", r#""-" inside"#, true),
    ("list-style", "inside outside", true),
    ("list-style", "disc square", false),
    ("list-style", "none inside", true),
    ("list-style", "12", false),
    ("list-style", "foo", true),
    ("aspect-ratio", "inherit", true),
    ("background-position", "var(--x)", true),
    ("background-position", "inherit", true),
    ("background-repeat", "var(--x)", true),
    ("background-repeat", "inherit", true),
    ("background-size", "var(--x)", true),
    ("background-size", "inherit", true),
    ("border-radius", "inherit", true),
    ("box-shadow", "var(--x)", true),
    ("box-shadow", "inherit", true),
    ("columns", "var(--x)", true),
    ("columns", "inherit", true),
    ("container", "var(--x)", true),
    ("container", "inherit", true),
    ("counter-increment", "var(--x)", true),
    ("counter-increment", "inherit", true),
    ("counter-reset", "var(--x)", true),
    ("counter-reset", "inherit", true),
    ("cursor", "var(--x)", true),
    ("cursor", "inherit", true),
    ("fill", "var(--x)", true),
    ("fill", "inherit", true),
    ("font-family", "var(--x)", true),
    ("font-feature-settings", "var(--x)", true),
    ("font-feature-settings", "inherit", true),
    ("font-variation-settings", "var(--x)", true),
    ("font-variation-settings", "inherit", true),
    ("grid-area", "var(--x)", true),
    ("grid-area", "inherit", true),
    ("grid-auto-rows", "var(--x)", true),
    ("grid-auto-rows", "inherit", true),
    ("grid-column", "var(--x)", true),
    ("grid-column", "inherit", true),
    ("grid-column-start", "var(--x)", true),
    ("grid-column-start", "inherit", true),
    ("grid-row", "var(--x)", true),
    ("grid-row", "inherit", true),
    ("grid-template-areas", "var(--x)", true),
    ("grid-template-areas", "inherit", true),
    ("grid-template-columns", "var(--x)", true),
    ("grid-template-columns", "inherit", true),
    ("grid-template-rows", "var(--x)", true),
    ("grid-template-rows", "inherit", true),
    ("list-style", "var(--x)", true),
    ("list-style", "inherit", true),
    ("list-style-type", "var(--x)", true),
    ("list-style-type", "inherit", true),
    ("mask-size", "var(--x)", true),
    ("mask-size", "inherit", true),
    ("object-position", "var(--x)", true),
    ("object-position", "inherit", true),
    ("perspective-origin", "var(--x)", true),
    ("perspective-origin", "inherit", true),
    ("quotes", "var(--x)", true),
    ("quotes", "inherit", true),
    ("rotate", "var(--x)", true),
    ("rotate", "inherit", true),
    ("scale", "var(--x)", true),
    ("scale", "inherit", true),
    ("stroke", "var(--x)", true),
    ("stroke", "inherit", true),
    ("stroke-dasharray", "var(--x)", true),
    ("stroke-dasharray", "inherit", true),
    ("text-box", "var(--x)", true),
    ("text-box", "inherit", true),
    ("text-box-edge", "var(--x)", true),
    ("text-box-edge", "inherit", true),
    ("text-decoration", "var(--x)", true),
    ("text-decoration", "inherit", true),
    ("text-shadow", "var(--x)", true),
    ("text-shadow", "inherit", true),
    ("transform-origin", "var(--x)", true),
    ("transform-origin", "inherit", true),
    ("transition", "var(--x)", true),
    ("transition", "inherit", true),
    ("transition-property", "var(--x)", true),
    ("transition-property", "inherit", true),
    ("translate", "var(--x)", true),
    ("translate", "inherit", true),
    ("will-change", "var(--x)", true),
    ("will-change", "inherit", true),
    ("order", "sibling-index()", true),
    ("width", "calc(sibling-index() * 10px)", true),
    ("width", "sibling-index()", false),
    ("z-index", "sibling-count()", true),
    ("order", "sibling-index(1)", false),
    ("width", "attr(data-w type(<length>), 7px)", true),
    ("color", "attr(x)", true),
    ("animation", "none", true),
    ("animation", "a", true),
    ("animation", "a 1s", true),
    ("animation", "a 1s 2s", true),
    ("animation", "a 1s 2s 3s", false),
    (
      "animation",
      "1s a ease-in infinite alternate both paused",
      true,
    ),
    ("animation", "a 1s, b 2s", true),
    ("animation", "a, none", true),
    ("animation", "none, a", true),
    ("animation", "a 1s linear 2", true),
    ("animation", "a 2 3", false),
    ("animation", "a infinite infinite", false),
    ("animation", "a ease ease", false),
    ("animation", "a forwards backwards", false),
    ("animation", "a running paused", false),
    ("animation", "a normal reverse", false),
    ("animation", "a 1s steps(2)", true),
    ("animation", "a b", false),
    ("animation", "a 1s foo", false),
    ("animation", "foo bar", false),
    ("animation", "1s", true),
    ("animation", "a -1s", true),
    ("animation", "a 1s -2s", true),
    ("animation", "a 1s 1s 1s", false),
    ("animation", "a, ", false),
    ("animation", "a 1s cubic-bezier(0.1,0.2,0.3,0.4)", true),
    ("animation", "\"a\" 1s", true),
    ("animation", "a linear(0, 1)", true),
    ("animation", "a auto", true),
    ("animation", "a 1s none", true),
    ("animation", "none none", true),
    ("animation", "a 1s normal", true),
    ("animation", "a -2", false),
    ("animation", "initial", true),
    ("animation", "inherit", true),
    ("animation", "var(--x)", true),
    ("animation", "a var(--x)", true),
    ("animation", "a 1s, var(--x)", true),
    ("animation", "a 0.5", true),
    (
      "animation",
      "a 1s 2s ease-in-out 3 reverse forwards running",
      true,
    ),
    ("animation", "inherit 1s", false),
    ("animation", "a 1s,", false),
    ("animation", "default", false),
    ("animation", "a 1s replace", false),
    ("animation", "a 1s view()", false),
    ("animation", "a 0s", true),
    ("background", "none", true),
    ("background", "red", true),
    ("background", "url(a.png)", true),
    ("background", "url(a.png) no-repeat", true),
    ("background", "url(a.png) no-repeat center / cover", true),
    ("background", "red url(a.png)", true),
    ("background", "url(a.png) red", true),
    ("background", "url(a.png), red", true),
    ("background", "red, url(a.png)", false),
    ("background", "url(a.png), url(b.png)", true),
    ("background", "center", true),
    ("background", "center / 10px", true),
    ("background", "/ 10px", false),
    ("background", "10px 20px / 30px 40px", true),
    ("background", "left top", true),
    ("background", "left top / auto", true),
    ("background", "no-repeat repeat", true),
    ("background", "repeat-x", true),
    ("background", "fixed", true),
    ("background", "scroll local", false),
    ("background", "border-box", true),
    ("background", "border-box padding-box", true),
    ("background", "border-box padding-box content-box", false),
    ("background", "text", true),
    ("background", "red red", false),
    ("background", "foo", false),
    ("background", "url(a.png) foo", false),
    ("background", "linear-gradient(red, blue)", true),
    ("background", "linear-gradient(red, blue) fixed red", true),
    ("background", "none, none", true),
    ("background", "red none", true),
    ("background", "top left 10px", true),
    ("background", "center / cover contain", false),
    ("background", "url(a.png) / cover", false),
    ("background", "10px", true),
    ("background", "10px 20px 30px", false),
    ("background", "10px / 20px / 30px", false),
    ("background", "inherit", true),
    ("background", "var(--x)", true),
    ("background", "red var(--x)", true),
    ("background", "initial, red", false),
    (
      "background",
      "url(a.png) 10px 20px repeat-y scroll padding-box content-box red",
      true,
    ),
    ("background", "red, red", false),
    ("background", "none red", true),
    ("background", "1px solid red", false),
    ("background", "url(a.png) text", true),
    ("background", "url(a.png) border-box text", true),
    ("background", "url(a.png) text border-box", true),
    ("background", "url(a.png) text text", false),
    ("background", "red / 10px", false),
    ("background", "left/10px", true),
    ("background", "url(a/b.png) center/10px", true),
    ("column-rule", "none", true),
    ("column-rule", "1px", true),
    ("column-rule", "1px solid", true),
    ("column-rule", "1px solid red", true),
    ("column-rule", "red solid 1px", true),
    ("column-rule", "solid", true),
    ("column-rule", "red", true),
    ("column-rule", "thin dotted", true),
    ("column-rule", "1px 2px", false),
    ("column-rule", "solid dashed", false),
    ("column-rule", "red blue", false),
    ("column-rule", "foo", false),
    ("column-rule", "-1px", false),
    ("column-rule", "1px solid red red", false),
    ("column-rule", "0", true),
    ("column-rule", "10%", false),
    ("column-rule", "auto", false),
    ("column-rule", "hidden", true),
    ("column-rule", "inherit", true),
    ("column-rule", "var(--x)", true),
    ("column-rule", "1px var(--x)", true),
    ("column-rule", "1px solid foo", false),
    ("column-rule", "calc(1px + 2px) solid", true),
    ("column-rule", "thick none", true),
    ("font", "16px serif", true),
    ("font", "16px/1.5 serif", true),
    ("font", "bold 16px serif", true),
    ("font", "italic bold 16px/2 Arial, sans-serif", true),
    ("font", "small-caps 16px serif", true),
    ("font", "caption", true),
    ("font", "status-bar", true),
    ("font", "16px", false),
    ("font", "serif", false),
    ("font", "bold serif", false),
    ("font", "16px/1.5", false),
    ("font", "16px bold serif", true),
    ("font", "italic italic 16px serif", false),
    ("font", "normal normal normal 16px serif", true),
    ("font", "normal normal normal normal 16px serif", true),
    (
      "font",
      "normal normal normal normal normal 16px serif",
      false,
    ),
    ("font", "oblique 10deg 16px serif", true),
    ("font", "ultra-expanded bold 16px serif", true),
    ("font", "16px \"Times New Roman\"", true),
    ("font", "16px Times New Roman", true),
    ("font", "16px 'a', 'b'", true),
    ("font", "16px a,", false),
    ("font", "16px , a", false),
    ("font", "100 16px serif", true),
    ("font", "1000 16px serif", true),
    ("font", "1001 16px serif", false),
    ("font", "0 16px serif", false),
    ("font", "large serif", true),
    ("font", "50% serif", true),
    ("font", "-1px serif", false),
    ("font", "16px/-1 serif", false),
    ("font", "16px/normal serif", true),
    ("font", "16px/20px serif", true),
    ("font", "italic 16px serif, ", false),
    ("font", "inherit", true),
    ("font", "var(--x)", true),
    ("font", "16px var(--x)", true),
    ("font", "bold var(--x)", true),
    ("font", "16px inherit", false),
    ("font", "16px serif foo,bar", false),
    ("font", "calc(10px + 2px) serif", true),
    ("font", "xx-large/2 a", true),
    ("font", "16px initial", false),
    ("font", "16px default", false),
    ("font", "16px/1.5 serif bold", false),
    (
      "font",
      "small-caps italic bold condensed 16px/2 serif",
      true,
    ),
    ("font", "16px \"a\" b", false),
    ("font", "math 16px serif", false),
    ("font", "math serif", true),
    ("font", "italic oblique 16px serif", false),
    ("font", "oblique 20deg bold 16px serif", true),
    ("font", "16px/1 a b c", true),
    ("font", "16px/ a", false),
    ("font", "bold 16px/", false),
    ("font", "normal 16px normal", true),
    ("grid", "none", true),
    ("grid", "auto / auto", true),
    ("grid", "100px / 200px", true),
    ("grid", "100px 1fr / auto-flow", true),
    ("grid", "auto-flow / 100px", true),
    ("grid", "auto-flow dense / 100px", true),
    ("grid", "dense auto-flow / 100px", true),
    ("grid", "auto-flow 100px / 200px", true),
    ("grid", "100px / auto-flow 50px", true),
    ("grid", "100px / dense auto-flow 50px", true),
    ("grid", "\"a\" \"b\"", true),
    ("grid", "auto-flow / auto-flow", false),
    ("grid", "row", false),
    ("grid", "auto-flow", false),
    ("grid", "repeat(2, 1fr) / repeat(3, 100px)", true),
    ("grid", "none / none", true),
    ("grid", "inherit", true),
    ("grid", "var(--x)", true),
    ("grid", "100px / var(--x)", true),
    ("grid", "masonry", false),
    ("grid", "auto-flow 1fr 2fr / 100px", true),
    ("grid", "100px / auto-flow minmax(10px, 1fr)", true),
    ("grid", "\"a\" 10px \"b\" 20px / auto", true),
    ("grid", "[a] 10px / 20px", true),
    ("grid", "auto-flow dense dense / 10px", false),
    ("grid", "dense / 10px", false),
    ("grid", "10px / auto-flow auto-flow", false),
    ("grid", "auto-flow 10px / auto-flow 20px", false),
    ("grid", "\"a\" / auto-flow", false),
    ("grid-template", "none", true),
    ("grid-template", "100px / 200px", true),
    ("grid-template", "100px 1fr / auto", true),
    ("grid-template", "\"a b\"", true),
    ("grid-template", "\"a b\" / 1fr 1fr", true),
    ("grid-template", "\"a b\" 100px / 1fr 1fr", true),
    ("grid-template", "[x] \"a\" 100px [y] / 1fr", true),
    ("grid-template", "[x] \"a\" [y] \"b\" / 1fr", true),
    ("grid-template", "\"a\" \"b\" 20px", true),
    ("grid-template", "\"a b\" \"c\"", false),
    ("grid-template", "\"a b\" \"c d\"", true),
    ("grid-template", "100px", false),
    ("grid-template", "foo", false),
    ("grid-template", "100px / foo", false),
    ("grid-template", "none / 100px", true),
    ("grid-template", "subgrid / subgrid", true),
    ("grid-template", "subgrid [a] / 10px", true),
    (
      "grid-template",
      "repeat(2, 1fr) / repeat(auto-fill, 100px)",
      true,
    ),
    ("grid-template", "\"a\" repeat(2, 10px) / 10px", false),
    ("grid-template", "\"a\" 10px 20px", false),
    ("grid-template", "\"a\" / repeat(2, 1fr)", false),
    ("grid-template", "1fr / 1fr / 1fr", false),
    ("grid-template", "auto-flow / 10px", false),
    ("grid-template", "inherit", true),
    ("grid-template", "var(--x)", true),
    ("grid-template", "\"a\" var(--x)", true),
    ("grid-template", "[a] [b] 10px / 20px", false),
    ("grid-template", "\"a.\" / 1fr", true),
    ("grid-template", "\"a .\" \"b .\" / 1fr 1fr", true),
    ("grid-template", "\"a\" [x] [y] \"b\"", true),
    ("grid-template", "10px / [a] 20px [b]", true),
    ("grid-template", "minmax(10px, 1fr) / 1fr", true),
    ("grid-template", "fit-content(10px) / auto", true),
    ("grid-template", "masonry / 10px", false),
    ("grid-template", "[a] \"x\" [b] [c] \"y\" [d] / 1fr", true),
    ("grid-template", "\"x\" 10px [b] [c] \"y\"", true),
    ("grid-template", "\"x\" [b] 10px \"y\"", false),
    ("grid-template", "[a] [b] \"x\"", false),
    ("grid-template", "\"x\" [a] [b]", false),
    ("mask", "none", true),
    ("mask", "url(a.png)", true),
    ("mask", "url(a.png) no-repeat", true),
    ("mask", "url(a.png) center / contain no-repeat", true),
    ("mask", "linear-gradient(black, transparent)", true),
    ("mask", "url(a.png) alpha", true),
    ("mask", "url(a.png) add", true),
    ("mask", "url(a.png) subtract intersect", false),
    ("mask", "url(a.png) border-box", true),
    ("mask", "url(a.png) border-box content-box", true),
    ("mask", "url(a.png) no-clip", true),
    ("mask", "url(a.png), url(b.png)", true),
    ("mask", "url(a.png) red", false),
    ("mask", "red", false),
    ("mask", "foo", false),
    ("mask", "url(a.png) foo", false),
    ("mask", "url(a.png) 10px 20px / 30px", true),
    ("mask", "/ 10px", false),
    ("mask", "url(a.png) / cover", false),
    ("mask", "none, url(a.png)", true),
    ("mask", "url(a.png) view-box stroke-box", true),
    ("mask", "url(#m)", true),
    ("mask", "inherit", true),
    ("mask", "var(--x)", true),
    ("mask", "url(a.png) var(--x)", true),
    ("mask", "url(a.png) repeat-x repeat-y", false),
    ("mask", "url(a.png) top left 10px", true),
    ("mask", "url(a.png) no-clip border-box", true),
    ("mask", "url(a.png) border-box no-clip", true),
    ("mask", "url(a.png) no-clip no-clip", false),
    ("mask", "url(a.png) a", false),
    ("content", "none", true),
    ("content", "normal", true),
    ("content", "\"a\"", true),
    ("content", "'a' 'b'", true),
    ("content", "\"a\" attr(x)", true),
    ("content", "counter(a)", true),
    ("content", "counter(a, upper-roman)", true),
    ("content", "counters(a, \".\")", true),
    ("content", "counters(a, \".\", decimal)", true),
    ("content", "open-quote", true),
    ("content", "close-quote no-open-quote", true),
    ("content", "url(a.png)", true),
    ("content", "url(a.png) / \"alt\"", true),
    ("content", "\"a\" / \"alt\"", true),
    ("content", "\"a\" / \"b\" \"c\"", true),
    ("content", "\"a\" / attr(x)", true),
    ("content", "linear-gradient(red, blue)", true),
    ("content", "image-set(\"a.png\" 1x)", true),
    ("content", "foo", false),
    ("content", "\"a\" foo", false),
    ("content", "none \"a\"", false),
    ("content", "normal \"a\"", false),
    ("content", "\"a\" /", false),
    ("content", "/ \"a\"", false),
    ("content", "counter()", false),
    ("content", "counter(a, b, c)", false),
    ("content", "counter(1)", false),
    ("content", "counters(a)", false),
    ("content", "attr()", false),
    ("content", "attr(data-x)", true),
    ("content", "attr(data-x string)", true),
    ("content", "attr(data-x type(<length>))", true),
    ("content", "attr(data-x, \"y\")", true),
    ("content", "\"a\" none", false),
    ("content", "inherit", true),
    ("content", "var(--x)", true),
    ("content", "\"a\" var(--x)", true),
    ("content", "contents", false),
    ("content", "\"a\" counter(a) \"b\"", true),
    ("content", "counter(a, none)", true),
    ("content", "counter(a, \"x\")", false),
    ("content", "counter(a, symbols(cyclic \"*\"))", true),
    ("content", "-moz-alt-content", false),
    ("content", "\"a\" / none", false),
    ("content", "1px", false),
    ("content", "\"a\" / \"b\" / \"c\"", false),
    ("content", "url(a.png) url(b.png)", true),
    ("content", "attr(x) / counter(a)", true),
    ("content", "counter(a, decimal) counter(b)", true),
    ("content", "counters(a, \"\", none)", true),
    ("content", "\"a\" / ", false),
    ("font-family", "serif foo", false),
    ("font-family", "foo serif", true),
    ("font-family", "serif", true),
    ("font-family", "system-ui x", false),
    ("font-family", "emoji x", true),
    ("font-family", "math x", false),
    ("font-family", "ui-serif x", true),
    ("font-family", "-webkit-body x", false),
    ("font-family", "initial x", true),
    ("font-family", "x initial", true),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
  let style = declarations("aspect-ratio:2;aspect-ratio:foo;box-shadow:1px 2px;box-shadow:1px");
  assert_eq!(style.get(Prop::ASPECT_RATIO), Some("2"));
  assert_eq!(style.get(Prop::BOX_SHADOW), Some("1px 2px"));
}

#[test]
fn background_clip_border_area_is_rejected_as_not_drawn() {
  // Chrome 156 takes these, but no clip of the border area is drawn, so they are dropped like other values that
  // don't work.
  for (name, value) in [
    ("background", "border-area"),
    ("background", "url(a.png) border-box border-area"),
    ("background-clip", "border-area"),
  ] {
    assert_eq!(supports(name, value), Some(false), "{name}: {value}");
  }
}

#[test]
fn computed_times_and_easings_print_like_chrome() {
  // The values of Chrome 156.
  let cases = [
    ("animation", "a .15s", "0.15s a"),
    ("animation", "a 300ms ease 1s", "0.3s 1s a"),
    ("animation-duration", ".15s, 2000ms", "0.15s, 2s"),
    (
      "transition",
      "opacity 300ms ease-in 50ms, color 1s",
      "opacity 0.3s ease-in 0.05s, color 1s",
    ),
    ("transition-duration", "var(--tw-duration, 150ms)", "0.15s"),
    (
      "transition-timing-function",
      "cubic-bezier(.4,0,.2,1)",
      "cubic-bezier(0.4, 0, 0.2, 1)",
    ),
    (
      "transition",
      "opacity .15s cubic-bezier(.4,0,.2,1)",
      "opacity 0.15s cubic-bezier(0.4, 0, 0.2, 1)",
    ),
    ("animation-timing-function", "steps(2,end)", "steps(2)"),
    (
      "animation",
      "pulse 2s cubic-bezier(.4,0,.6,1) infinite",
      "2s cubic-bezier(0.4, 0, 0.6, 1) infinite pulse",
    ),
    (
      "transition-timing-function",
      "var(--e)",
      "cubic-bezier(0.4, 0, 0.2, 1)",
    ),
    (
      "animation",
      "a 1s linear(0, .5 25%, 1)",
      "1s linear(0 0%, 0.5 25%, 1 100%) a",
    ),
  ];
  let html: String = (cases.iter().enumerate())
    .map(|(index, (name, value, _))| {
      format!("<i id=a{index} style='--e: cubic-bezier(.4,0,.2,1); {name}: {value}'></i>")
    })
    .collect();
  let doc = Document::parse(&html);
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  for (index, (name, value, chrome)) in cases.into_iter().enumerate() {
    let id = element(&doc, &format!("#a{index}"));
    let got = resolved(
      &computed.values[id],
      &computed.lengths[id],
      name,
      None,
      &|| [800., 600.],
      &Registry::default(),
    );
    assert_eq!(got, chrome, "{name}: {value}");
  }
}

#[test]
fn a_grid_shorthand_of_only_a_slash_is_invalid() {
  for name in ["grid", "grid-template"] {
    assert_eq!(supports(name, "/"), Some(false), "{name}");
  }
  let doc = Document::parse(
    "<style>#a{grid-template:var(--rows,) / var(--columns,);grid:/;order:1}</style><div id=a></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let a = &styles[element(&doc, "#a")];
  assert_eq!(a["order"], "1");
  assert!(!a.contains_key("grid-template-rows"));
}

#[test]
fn anchor_functions_take_a_space_before_their_arguments() {
  // `anchor() = anchor( <anchor-name>? && <anchor-side>, <length-percentage>? )`
  for (value, expected) in [
    ("anchor( --a right, 5px)", "anchor(--a right, 5px)"),
    ("anchor( right , 5px )", "anchor(right, 5px)"),
  ] {
    assert_eq!(supports("left", value), Some(true), "{value}");
    assert_eq!(specified("left", value), expected, "{value}");
  }
  for value in ["anchor( --é, 1px)", "anchor(,é)", "anchor( , 5px)"] {
    assert_eq!(supports("left", value), Some(false), "{value}");
  }
  assert_eq!(supports("width", "anchor-size(, 5px)"), Some(false));
}

#[test]
fn if_supports_tests_values_with_conditions_and_blocks() {
  let doc = Document::parse(
    "<style>#a{
      color:if(supports(color: if(media(print): red)): blue; else: green);
      width:9px;
      width:if(supports((a:b){x{color:red}}): 1px; else: 2px);
      height:if(supports((a:b)): 1px; else: 2px)
    }</style><div id=a></div>",
  );
  let styles = styles(&doc, 800., 600.);
  let a = &styles[element(&doc, "#a")];
  assert_eq!(a["color"], "blue");
  assert_eq!(a["width"], "9px");
  assert_eq!(a["height"], "2px");
  assert_eq!(
    supports("width", "if(supports((a:b){x{color:red}}): 1px; else: 2px)"),
    Some(false)
  );
}

#[test]
fn nested_math_functions_serialize_in_linear_time() {
  // Bound the work if a regression makes each level read its argument twice.
  let deep = format!("{}1vw{}", "min(2vw, ".repeat(15), ")".repeat(15));
  assert_eq!(specified("width", &deep), deep);
  for (value, expected) in [
    ("min(calc(min(1vw, 2vw)), 3vw)", "min(min(1vw, 2vw), 3vw)"),
    (
      "min(min(1vw, 2vw) / 2, 3vw)",
      "min(0.5 * min(1vw, 2vw), 3vw)",
    ),
    (
      "min(min(1vw, 2vw) / -2, 3vw)",
      "min(-0.5 * min(1vw, 2vw), 3vw)",
    ),
    (
      "min(min(1vw, 2vw) - 2 * max(1vh, 2vh), 3vw)",
      "min(min(1vw, 2vw) - (2 * max(1vh, 2vh)), 3vw)",
    ),
    (
      "min(min(1vw, 2vw) - max(1vw, 3vh), 3vw)",
      "min(min(1vw, 2vw) - max(1vw, 3vh), 3vw)",
    ),
    (
      "round(up, min(1vw, 2vw), 1em)",
      "round(up, min(1vw, 2vw), 1em)",
    ),
  ] {
    assert_eq!(specified("width", value), expected, "{value}");
  }
}

#[test]
fn a_font_size_with_a_division_keeps_its_math() {
  for (value, size, line) in [
    (
      "700 calc(100vw / 40) sans-serif",
      "calc(100vw / 40)",
      "normal",
    ),
    (
      "16px/calc(1rem * 9 / 8) serif",
      "16px",
      "calc(1rem * 9 / 8)",
    ),
    ("calc(10px/2)/1.5 serif", "calc(10px/2)", "1.5"),
    ("16px/ 2 serif", "16px", "2"),
    ("16px /2 serif", "16px", "2"),
  ] {
    let style = declarations(&format!("font:{value}"));
    assert_eq!(style.get(Prop::FONT_SIZE), Some(size), "{value}");
    assert_eq!(style.get(Prop::LINE_HEIGHT), Some(line), "{value}");
  }
}

#[test]
fn background_sizes_after_a_slash_can_be_functions() {
  for (value, position, size) in [
    (
      "url(a/b.png) center/calc(50%) no-repeat",
      "center",
      "calc(50%)",
    ),
    (
      "url(\"a)/b.png\") 50%/min(100%,20px) no-repeat",
      "50%",
      "min(100%,20px)",
    ),
    ("url(a.png) calc(10px/2)/cover", "calc(10px/2)", "cover"),
    ("url(a.png) center/cover", "center", "cover"),
  ] {
    let style = declarations(&format!("background:{value};mask:{value}"));
    for (name, expected) in [
      (Prop::BACKGROUND_POSITION, position),
      (Prop::BACKGROUND_SIZE, size),
      (Prop::MASK_POSITION, position),
      (Prop::MASK_SIZE, size),
    ] {
      assert_eq!(style.get(name), Some(expected), "{value}");
    }
  }
}

#[test]
fn intrinsic_sizes_take_math_with_spaces() {
  for (name, value, valid) in [
    ("contain-intrinsic-size", "auto calc(4px * 40)", true),
    ("contain-intrinsic-width", "calc(4px * 40)", true),
    ("contain-intrinsic-width", "calc(4px * 40) 1px", false),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
  for (value, width, height) in [
    (
      "auto calc(4px * 40)",
      "auto calc(4px * 40)",
      "auto calc(4px * 40)",
    ),
    ("calc(1px + 2px) auto 5px", "calc(1px + 2px)", "auto 5px"),
    ("auto 1px auto 2px", "auto 1px", "auto 2px"),
  ] {
    let style = declarations(&format!("contain-intrinsic-size:{value}"));
    assert_eq!(style.get(Prop::CONTAIN_INTRINSIC_WIDTH), Some(width));
    assert_eq!(style.get(Prop::CONTAIN_INTRINSIC_HEIGHT), Some(height));
  }
}

#[test]
fn a_flex_basis_can_come_before_the_factors() {
  // `none | [ <'flex-grow'> <'flex-shrink'>? || <'flex-basis'> ]`, where a zero is a factor unless two come before.
  for (value, longhands) in [
    ("auto 1", ["1", "1", "auto"]),
    ("100px 1 0", ["1", "0", "100px"]),
    ("content calc(2) 3", ["2", "3", "content"]),
    ("1 auto", ["1", "1", "auto"]),
    ("2 0 10%", ["2", "0", "10%"]),
    ("0 0 0", ["0", "0", "0"]),
    ("1 0", ["1", "0", "0%"]),
  ] {
    assert_eq!(supports("flex", value), Some(true), "{value}");
    let style = declarations(&format!("flex:{value}"));
    let found = [Prop::FLEX_GROW, Prop::FLEX_SHRINK, Prop::FLEX_BASIS].map(|prop| style.get(prop));
    assert_eq!(found, longhands.map(Some), "{value}");
  }
  for value in [
    "1 1 1",
    "0 1 1",
    "10px 20px",
    "1 auto 1",
    "auto auto",
    "1 -1",
    "-10px",
    "none 1",
  ] {
    assert_eq!(supports("flex", value), Some(false), "{value}");
  }
}

#[test]
fn env_fallbacks_resolve_the_env_in_them() {
  let style = declarations(
    "padding-left: env(titlebar-area-x, env(safe-area-inset-left, 12px)); padding-top: env(a, env(b, env(c, 3px))); margin-top: env(a, max(1px, env(b, 2px)))",
  );
  assert_eq!(style.get(Prop::PADDING_LEFT), Some("0px"));
  assert_eq!(style.get(Prop::PADDING_TOP), Some("3px"));
  assert_eq!(style.get(Prop::MARGIN_TOP), Some("max(1px, 2px)"));
}

#[test]
fn custom_idents_take_names_that_are_not_ascii() {
  for (name, value, valid) in [
    ("animation-name", "淡入", true),
    ("animation-name", "-é, b_1", true),
    ("container-name", "café", true),
    ("view-transition-name", "é", true),
    ("animation-name", "1a", false),
    ("animation-name", "-1a", false),
    ("container-name", "2", false),
    ("animation-name", "-", false),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
}

#[test]
fn lists_with_an_empty_item_are_invalid() {
  for (name, value) in [
    ("transition", "a 1s,"),
    ("transition", ""),
    ("box-shadow", ","),
    ("box-shadow", ", 0 0 1px red"),
    ("background", ","),
    ("background", ""),
    ("background-size", "1px,, 2px"),
    ("animation-name", "a, ,b"),
    ("grid-row", "/"),
    ("grid-row", "1 /"),
    ("grid-area", "1 / / 2"),
  ] {
    assert_eq!(supports(name, value), Some(false), "{name}: {value}");
  }
  for (name, value) in [
    ("transition", "a 1s, b 2s"),
    ("transition", "a 1s, var(--b,)"),
    ("background-image", "url(data:a,,b), url(\"c,,\")"),
    ("font-family", "\"a,\", b"),
    ("grid-row", "calc(4 / 2) / span 2"),
  ] {
    assert_eq!(supports(name, value), Some(true), "{name}: {value}");
  }
}

#[test]
fn transform_and_filter_functions_check_their_arguments() {
  for (name, value, valid) in [
    ("transform", "rotate(foo)", false),
    ("transform", "rotate()", false),
    ("transform", "translate(1px, 2px, 3px)", false),
    ("transform", "translate3d(1px, 2px)", false),
    ("transform", "matrix(1, 0, 0, 1, 0)", false),
    ("transform", "scale(1, 2, 3)", false),
    (
      "transform",
      "translate(10%, calc(1px + 2%)) rotate(0)",
      true,
    ),
    ("transform", "perspective(none) scale(50%)", true),
    (
      "transform",
      "matrix(1, 0, 0, 1, 0, 0) skew(1deg, 2deg)",
      true,
    ),
    (
      "transform",
      "rotate3d(1, 0, 0, 1turn) translateX(1em)",
      true,
    ),
    ("filter", "blur(4)", false),
    ("filter", "blur(-1px)", false),
    ("filter", "blur(1px 2px)", false),
    ("filter", "brightness(1px)", false),
    ("filter", "hue-rotate(5)", false),
    ("filter", "drop-shadow(red)", false),
    ("filter", "drop-shadow(1px red 2px)", false),
    ("filter", "drop-shadow(1px 2px -3px)", false),
    ("backdrop-filter", "saturate(foo)", false),
    ("filter", "blur() blur(0) grayscale() opacity(50%)", true),
    (
      "filter",
      "hue-rotate(0) hue-rotate(1turn) contrast(1.5)",
      true,
    ),
    ("filter", "drop-shadow(rgb(1 2 3) 1px 2px 3px)", true),
    ("filter", "drop-shadow(1px 2px currentColor)", true),
    ("backdrop-filter", "blur(calc(1px * 4)) url(#a)", true),
    ("filter", "none", true),
  ] {
    assert_eq!(supports(name, value), Some(valid), "{name}: {value}");
  }
}
