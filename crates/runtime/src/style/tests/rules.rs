use super::*;

#[test]
fn logical_borders_and_theme_colors_resolve_variables() {
  let doc = Document::parse(
    r#"<style>
            .wrap { --edge:2px solid #fff; --bg:#fff; --ink:light-dark(#f00,#0f0); color-scheme:dark; }
            .item { border-right:var(--edge); border-left:1px solid var(--bg); padding-inline:1ch 2ch; margin-block:8px; color:var(--ink); background-color:color-mix(in lab, white 50%, black); }
            .item span { background-color:light-dark(inherit,inherit); }
        </style><div class="wrap"><div class="item"><span>text</span></div></div>"#,
  );
  let computed = styles(&doc, 800., 600.);
  let item = element(&doc, ".item");
  assert_eq!(computed[item]["border-right-width"], "2px");
  assert_eq!(computed[item]["border-left-width"], "1px");
  assert_eq!(computed[item]["border-right-color"], "#fff");
  assert_eq!(computed[item]["border-left-color"], "#fff");
  assert_eq!(computed[item]["border-left-style"], "solid");
  assert_eq!(computed[item]["padding-left"], "1ch");
  assert_eq!(computed[item]["padding-right"], "2ch");
  assert_eq!(computed[item]["margin-bottom"], "8px");
  assert_eq!(computed[item]["color"], "#0f0");
  assert_eq!(
    color(&computed[item]["background-color"]),
    Some((0x777777, 255))
  );
  assert_eq!(
    computed[element(&doc, "span")]["background-color"],
    computed[item]["background-color"]
  );
}

#[test]
fn math_values_work_in_variables_shorthands_and_shadows() {
  let doc = Document::parse(
    r#"<html style="font-size:20px"><style>
            html { line-height:1.5; }
            .box { height:calc(100dvh - 2rem); width:min(50vw, 40ch); --space:calc(1rem + 2px); padding:var(--space) min(4vw, 30px);
                box-shadow:0 1lh clamp(2px, 1vw, 10px) #000; }
        </style><div class="box"></div></html>"#,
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
  let id = element(&doc, ".box");
  let style = &computed.values[id];
  let units = computed.lengths[id];
  assert_eq!(units.edges(style, PADDING, 800.), [22., 30., 22., 30.]);
  assert_eq!(units.resolve(&style["height"], 600.), Some(560.));
  assert_eq!(units.resolve(&style["width"], 800.), Some(400.));
  let shadows = crate::css::value::box_shadows(&units, &style["box-shadow"], false);
  assert_eq!(shadows[0].offset.y, renderer::px(30.));
  assert_eq!(shadows[0].blur_radius, renderer::px(4.));
}

#[test]
fn variable_colors_and_registered_shadows_reach_native_paint() {
  let doc = Document::parse(
    r#"<html><style>
            @property --tw-shadow { syntax:"*"; inherits:false; initial-value:0 0 #0000 }
            @property --tw-shadow-color { syntax:"*"; inherits:false; }
            @property --tw-inset-shadow { syntax:"*"; inherits:false; initial-value:0 0 #0000 }
            @property --tw-ring-shadow { syntax:"*"; inherits:false; initial-value:0 0 #0000 }
            @property --tw-inset-ring-shadow { syntax:"*"; inherits:false; initial-value:0 0 #0000 }
            @property --tw-ring-offset-shadow { syntax:"*"; inherits:false; initial-value:0 0 #0000 }
            :root,:host { --color-mint-500:oklch(0.72 0.11 178); --radius-lg:0.5rem; }
            .mint { border-color:var(--color-mint-500); background-color:var(--color-mint-500); color:var(--color-mint-500); }
            .dropdown {
                border-bottom-right-radius:var(--radius-lg);
                border-bottom-left-radius:var(--radius-lg);
                --tw-shadow:0 4px 6px -1px var(--tw-shadow-color, rgb(0 0 0 / 0.1)), 0 2px 4px -2px var(--tw-shadow-color, rgb(0 0 0 / 0.1));
                box-shadow:var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow);
            }
        </style><div class="dropdown mint"></div></html>"#,
  );
  let style = styles(&doc, 800., 600.).pop().unwrap();
  for property in ["background-color", "color", "border-top-color"] {
    assert_eq!(style[property], "oklch(0.72 0.11 178)");
    assert!(color(&style[property]).is_some());
  }
  assert_eq!(
    length(&style["border-bottom-left-radius"], 0., 16., 800., 600.),
    8.
  );
  assert_eq!(
    length(&style["border-bottom-right-radius"], 0., 16., 800., 600.),
    8.
  );
  assert!(!style.contains_key("border-top-left-radius"));
  let paint =
    crate::css::value::box_shadows(&Lengths::new(16., 800., 600.), &style["box-shadow"], false);
  let paint: Vec<_> = paint.iter().filter(|shadow| shadow.color.a > 0.).collect();
  assert_eq!(paint.len(), 2);
  assert_eq!(
    paint[1].offset,
    renderer::point(renderer::px(0.), renderer::px(4.))
  );
  assert_eq!(paint[1].blur_radius, renderer::px(3.));
  assert_eq!(paint[1].spread_radius, renderer::px(-1.));
  assert!((paint[1].color.a - 0.1).abs() < 0.003);
}

#[test]
fn imports_without_a_sheet_preserve_following_rules() {
  for import in [
    "",
    "/* @import \"tailwindcss\"; */",
    "p { content: '@import \"tailwindcss\";' }",
    "@import \"tailwindcss\";",
    "@import url('tailwindcss');",
  ] {
    let doc = Document::parse(&format!(
      "<style>{import} .box {{ color: blue }}</style><div class='box h-4 w-4 flex'></div>"
    ));
    let style = styles(&doc, 800., 600.).pop().unwrap();
    assert!(!style.contains_key("height"));
    assert_eq!(style["display"], "block");
    assert_eq!(style["color"], "blue");
  }
}

#[test]
fn width_media_rules_and_logical_shorthands_follow_the_cascade() {
  let doc = Document::parse(
    "<style>:root,:host{--spacing:0.25rem;}
      .box{width:calc(var(--spacing) * 8);height:calc(var(--spacing) * 8);}
      .box{width:calc(var(--spacing) * 4);}
      .box{gap:calc(var(--spacing) * 4);}
      .box{column-gap:calc(var(--spacing) * 2);}
      .box{padding:calc(var(--spacing) * 8);}
      .box{padding-inline:calc(var(--spacing) * 4);}
      .box{padding-left:calc(var(--spacing) * 2);}
      @media (width >= 40rem){.box{width:calc(var(--spacing) * 8);}}
      @media (width >= 48rem){.box{width:calc(var(--spacing) * 12);}}
      @media (width >= 64rem){.box{width:calc(var(--spacing) * 16);}}</style><div class=box></div>",
  );
  for (width, expected) in [(639., 16.), (640., 32.), (768., 48.), (1024., 64.)] {
    let style = styles(&doc, width, 600.).pop().unwrap();
    let px = |key: &str| length(&style[key], 0., 16., width, 600.);
    assert_eq!(px("width"), expected);
    assert_eq!(px("height"), 32.);
    assert_eq!(
      Lengths::new(16., width, 600.).edges(&typed(&style), PADDING, width),
      [32., 16., 32., 8.]
    );
    assert_eq!(px("row-gap"), 16.);
    assert_eq!(px("column-gap"), 8.);
  }
}

#[test]
fn css_and_inline_shorthands_override_layered_rules() {
  let doc = Document::parse(
    "<style>@layer utilities { .w-4 { width: 1rem } .gap-8 { gap: 2rem } .bg-white { background-color: #fff } .p-8 { padding: 2rem } } div { padding: 2px 3px; gap: 4px; background: blue; width: 20px !important; } .box { padding-left: 5px; }</style><div class='box p-8 bg-white gap-8 w-4' style='padding: 6px; gap: 7px 8px; background: black; width: 30px'></div>",
  );
  let style = styles(&doc, 800., 600.).pop().unwrap();
  assert_eq!(
    Lengths::new(16., 800., 600.).edges(&typed(&style), PADDING, 800.),
    [6.; 4]
  );
  assert_eq!(style["background-color"], "black");
  assert_eq!(style["row-gap"], "7px");
  assert_eq!(style["column-gap"], "8px");
  assert_eq!(style["width"], "20px");
  let style = declarations(
    "padding: 1px !important; padding: 2px; padding-left: 3px; padding-right: 4px !important",
  );
  assert_eq!(&style["padding-left"], "1px !important");
  assert_eq!(&style["padding-right"], "4px !important");
  let doc = Document::parse(
    "<html><style>@layer utilities { .m-8 { margin: 2rem } .gap-8 { gap: 2rem } .p-8 { padding: 2rem } } :root { --space: 2px 4px; } div { padding: var(--space); gap: var(--missing, 5px 6px); margin: var(--space); margin-left: 9px; }</style><div class='p-8 gap-8 m-8'></div></html>",
  );
  let style = styles(&doc, 800., 600.).pop().unwrap();
  assert_eq!(
    Lengths::new(16., 800., 600.).edges(&typed(&style), PADDING, 800.),
    [2., 4., 2., 4.]
  );
  assert_eq!(
    Lengths::new(16., 800., 600.).edges(&typed(&style), MARGIN, 800.),
    [2., 4., 2., 9.]
  );
  assert_eq!(style["row-gap"], "5px");
  assert_eq!(style["column-gap"], "6px");
}

#[test]
fn state_rules_follow_interaction_states() {
  let mut doc = Document::parse(
    r#"<style>
            @property --tw-font-weight{syntax:"*";inherits:false;}
            :root,:host{--font-weight-bold:700;--font-weight-thin:100;}
            *,::after,::before{padding:0;}
            .card{background-color:#111111;}
            @media (hover: hover){.bold:is(:where(.group):hover *){--tw-font-weight:var(--font-weight-bold);font-weight:var(--font-weight-bold);}}
            .first:first-child{padding:3px;}
            @media (hover: hover){.card:hover{background-color:#222222;}}
            @media (width >= 48rem){@media (hover: hover){.card:hover{color:#333333;}}}
            @media (hover: hover){@media (prefers-color-scheme: dark){.thin:hover{--tw-font-weight:var(--font-weight-thin);font-weight:var(--font-weight-thin);}}}
        </style><div class='group card'><span class='first bold thin'>x</span><b class=first>y</b></div>"#,
  );
  let card = element(&doc, "div");
  let span = element(&doc, "span");
  let bold = element(&doc, "b");
  let mut sheets = HashMap::new();
  let mut cache = StyleCache::default();
  for hovered in [false, true, false] {
    doc.nodes[card].state = if hovered {
      crate::css::selector::HOVER
    } else {
      0
    };
    let cached = compute_styles(&doc, 800., 600., None, &mut sheets, &mut cache, None);
    let fresh = compute_styles(
      &doc,
      800.,
      600.,
      None,
      &mut sheets,
      &mut StyleCache::default(),
      None,
    );
    assert_eq!(cached.values, fresh.values, "hovered {hovered}");
    let style = &cached.values[card];
    assert_eq!(
      &style["background-color"],
      if hovered { "#222222" } else { "#111111" }
    );
    assert_eq!(
      style.get(Prop::COLOR),
      Some(if hovered { "#333333" } else { "#000000" })
    );
    assert_eq!(
      cached.values[span].get(Prop::FONT_WEIGHT),
      hovered.then_some("700")
    );
    assert_eq!(&cached.values[span]["padding-top"], "3px");
    assert_eq!(&cached.values[bold]["padding-top"], "0");
  }
}
