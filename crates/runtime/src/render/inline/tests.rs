use super::*;
use crate::dom::Document;
use crate::style::*;
use std::collections::HashMap;

fn element(doc: &Document, selector: &str) -> usize {
  (0..doc.nodes.len())
    .find(|&id| crate::dom::matches(doc, id, selector))
    .unwrap()
}

#[test]
fn inline_runs_keep_node_ranges_and_reject_independent_boxes() {
  let mut doc = Document::parse(
    "<pre style='white-space:pre;cursor:text'><span style='color:red;cursor:text'>A😀</span><span style='background-color:#ffee00'><b>B</b>C</span>\n</pre>",
  );
  let id = element(&doc, "pre");
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let inline = inline_text(&doc, &computed, id, &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "A😀BC");
  assert_eq!(inline.boxes.len(), 1);
  assert_eq!(inline.boxes[0].fill, renderer::Color::hex(0xffee00ff));
  assert_eq!(
    inline.runs.iter().map(|run| run.len).sum::<usize>(),
    inline.text.len()
  );
  for (id, range) in &inline.ranges {
    assert_eq!(
      &inline.text[range.clone()],
      doc.text(*id).trim_end_matches('\n')
    );
  }
  let span = element(&doc, "span");
  doc.nodes[span].inline = None;
  doc.nodes[span]
    .attrs
    .insert("style".into(), "opacity:0.5;box-shadow:0 0 2px red".into());
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  assert!(inline_text(&doc, &computed, id, &[], &[], [true; 2]).is_none());
}

#[test]
fn inline_boxes_ignore_properties_that_do_not_apply_to_them() {
  let doc = Document::parse(
    "<style>a{justify-self:start;width:10px;margin-top:-10px;-webkit-text-decoration-color:red;text-underline-offset:4px}</style><p>the <a href=x>/hairline-create</a> skill</p>",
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
  let inline = inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "the /hairline-create skill");
}

#[test]
fn inline_boxes_built_alone_keep_the_spaces_between_their_siblings() {
  let doc = Document::parse(
    "<div><mark>San</mark><span id=a> Juan </span><b>PR</b><span id=b> Rico </span><div>block</div></div>",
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
  let text = |selector| {
    inline_text(
      &doc,
      &computed,
      element(&doc, selector),
      &[],
      &[],
      [true; 2],
    )
    .unwrap()
    .text
  };
  assert_eq!(&*text("#a"), " Juan ");
  assert_eq!(&*text("#b"), " Rico");
}

#[test]
fn inline_boxes_built_alone_collapse_the_spaces_between_them() {
  let doc = Document::parse(
    "<p><span id=a1>a </span><span id=a2> b</span></p>\
         <p>a <span id=f> b </span><br></p>\
         <p><span id=l1>a </span>\n<span id=l2>b</span></p>\
         <p><span style=display:inline-block>ib</span> <span id=i> x </span> <span style=display:inline-block>ib</span></p>\
         <p>Hello <em><span id=c>world </span></em>again</p>\
         <p>one<em id=d> <span>two</span></em> three</p>",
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
  let text =
    |id: usize| inline_text(&doc, &computed, id, &[], &[], [true; 2]).map(|inline| inline.text);
  let of = |selector| text(element(&doc, selector)).unwrap();
  let pairs = [
    ("#a1", "a "),
    ("#a2", "b"),
    ("#f", "b"),
    ("#l1", "a "),
    ("#l2", "b"),
    ("#i", "x "),
    ("#c", "world "),
  ];
  for (selector, expected) in pairs {
    assert_eq!(&*of(selector), expected, "{selector}");
  }
  let space = doc.nodes[element(&doc, "#d")].children[0];
  assert_eq!(text(space).as_deref(), Some(" "));
}

#[test]
fn rounded_inline_highlights_keep_one_text_layout_when_tokens_split() {
  let mut expected = None;
  for content in [
    "<span>  state: </span><span style='background-color:#abcdef;border-radius:3px;box-decoration-break:clone'>ReviewState | 'all'</span>",
    "<span>  </span><span>state</span><span>:</span><span> </span><span style='background-color:#abcdef;border-radius:3px;box-decoration-break:clone'><span>ReviewState</span><span> </span><span>|</span><span> </span><span>'all'</span></span>",
  ] {
    let doc = Document::parse(&format!("<pre style='white-space:pre'>{content}</pre>"));
    let id = element(&doc, "pre");
    let computed = compute_styles(
      &doc,
      800.,
      600.,
      None,
      &mut HashMap::new(),
      &mut StyleCache::default(),
      None,
    );
    let inline = inline_text(&doc, &computed, id, &[], &[], [true; 2]).unwrap();
    let actual = (
      inline.text.clone(),
      inline
        .boxes
        .iter()
        .map(|inline_box| (inline.ranges[inline_box.index].1.clone(), inline_box.fill))
        .collect::<Vec<_>>(),
    );
    if let Some(expected) = &expected {
      assert_eq!(&actual, expected);
    } else {
      assert_eq!(&*actual.0, "  state: ReviewState | 'all'");
      assert_eq!(actual.1, vec![(9..28, renderer::Color::hex(0xabcdefff))]);
      expected = Some(actual);
    }
  }
}

#[test]
fn text_pseudo_elements_restyle_runs_and_parse_shadows() {
  let doc = Document::parse(
    "<style>p{color:#111111;text-shadow:1px 2px red,0 0 3px}p::first-letter{color:#ff0000;text-transform:uppercase}p::first-line{font-weight:700;color:#0000ff}li::marker{content:'-';color:blue}b{color:#00ff00}</style><p>\"hi <b>there</b> <span style='text-shadow:inherit'>x</span></p><ul><li>item</li></ul>",
  );
  let (p, li) = (element(&doc, "p"), element(&doc, "li"));
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let marker = computed.extras(li).text.as_ref().unwrap()[0]
    .as_ref()
    .unwrap();
  assert_eq!(&marker["color"], "blue");
  assert!(marker.contains(Prop::CONTENT) && marker.contains(Prop::FONT_SIZE));
  assert!(computed.extras(p).text.as_ref().unwrap()[0].is_none());
  let inline = inline_text(&doc, &computed, p, &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "\"Hi there x");
  assert_eq!(
    inline.runs.iter().map(|run| run.len).sum::<usize>(),
    inline.text.len()
  );
  let ink = |color: u32| renderer::Color::hex(color);
  assert_eq!(
    (inline.runs[0].len, inline.runs[0].color),
    (2, ink(0xff0000ff))
  );
  assert_eq!(inline.runs[1].color, ink(0x111111ff));
  assert_eq!(
    *inline.shadows,
    [
      (0., 0., 3., renderer::Color::hex(0x111111ff)),
      (1., 2., 0., renderer::Color::hex(0xff0000ff))
    ]
  );
  let (base, pseudo, mode) = inline.first_line.as_deref().unwrap();
  assert_eq!(mode, &None);
  let runs = restyle(&inline.runs, 0..inline.text.len(), base, pseudo);
  let colors: Vec<_> = runs.iter().map(|run| run.color).collect();
  assert_eq!(
    colors[..3],
    [ink(0xff0000ff), ink(0x0000ffff), ink(0x00ff00ff)]
  );
  assert!(runs.iter().all(|run| run.font.weight == 700.));
  let doc = Document::parse(
    "<p style='text-shadow:1px 1px red'>a <span style='text-shadow:none'>b</span></p><table><tr><td>a</td><td style='vertical-align:top'>b</td></tr></table>",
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
  assert!(inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).is_none());
  assert_eq!(
    &computed.values[element(&doc, "td")]["vertical-align"],
    "middle"
  );
  assert_eq!(
    &computed.values[element(&doc, "td+td")]["vertical-align"],
    "top"
  );
  let mut text = "hello wörld ß".to_owned();
  text_transform(&mut text, 0..15, "capitalize");
  assert_eq!(text, "Hello Wörld ß");
  text_transform(&mut text, 8..9, "uppercase");
  assert_eq!(text, "Hello Wörld ß");
}

#[test]
fn percent_edges_of_inline_boxes_stay_in_the_text_as_shares_of_the_width() {
  let doc = Document::parse(
    "<p>a <span style='padding:0 10%;margin-left:calc(5% + 2px);border-left:1px solid'>b</span> c</p>",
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
  let inline = inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).unwrap();
  assert!(inline.percent);
  assert_eq!(&*inline.text, "a b c");
  let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
  let edges = inline.boxes[0].edges;
  assert!(close(edges[1].share, 0.1) && edges[1].px == 0.);
  assert!(close(edges[3].share, 0.1) && edges[3].px == 1.);
  assert!(close(inline.boxes[0].margins[0].share, 0.05) && inline.boxes[0].margins[0].px == 2.);
  let b = &inline.runs[1];
  assert!(close(b.inset_share[0], 0.15) && b.inset[0] == renderer::px(3.));
  assert!(close(b.inset_share[1], 0.1) && b.inset[1] == renderer::px(0.));
}

#[test]
fn inline_boxes_and_atoms_stay_in_one_text_layout() {
  let doc = Document::parse(
    r#"<style>code { padding: 1px 4px; border: 1px solid red; background: #111 }
            .b { display: inline-block; width: 10px } .n { white-space: nowrap } img { display: inline }
            .flex { display: flex } #letter::first-letter { color: red }</style>
        <p id="p">a <code id="c">b</code> <span class="b"></span> <span class="n"><img>d</span> e</p>
        <p id="alone"><span class="b"></span></p><p id="letter">First<span class="b"></span></p><div id="flex" class="flex"><img>text</div>"#,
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
  let inline = inline_text(&doc, &computed, element(&doc, "#p"), &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "a b \u{fffc} \u{fffc}d e");
  assert_eq!(inline.atoms.len(), 2);
  assert_eq!(inline.boxes.len(), 1);
  assert_eq!(inline.boxes[0].edges, [2., 5., 2., 5.].map(Len::from));
  assert_eq!(inline.boxes[0].lead, Len::from(5.));
  assert_eq!(inline.boxes[0].trail, Len::from(0.));
  let run_of = |text: &str| {
    let at = inline.text.find(text).unwrap();
    let mut end = 0;
    inline
      .runs
      .iter()
      .find(|run| {
        end += run.len;
        end > at
      })
      .unwrap()
  };
  assert_eq!(run_of("b").inset[0], renderer::px(5.));
  assert_eq!(run_of("b").inset[1], renderer::px(5.));
  assert!(run_of("d").nowrap);
  assert!(!run_of("e").nowrap);
  let alone = inline_text(
    &doc,
    &computed,
    element(&doc, "#alone"),
    &[],
    &[],
    [true; 2],
  )
  .unwrap();
  assert_eq!(&*alone.text, "\u{fffc}");
  assert_eq!(alone.atoms.len(), 1);
  let letter = inline_text(
    &doc,
    &computed,
    element(&doc, "#letter"),
    &[],
    &[],
    [true; 2],
  )
  .unwrap();
  let atom = letter.atoms[0];
  assert_eq!(
    letter.runs[..atom.run]
      .iter()
      .map(|run| run.len)
      .sum::<usize>(),
    atom.at
  );
  assert!(inline_text(&doc, &computed, element(&doc, "#flex"), &[], &[], [true; 2]).is_none());
}

#[test]
fn block_in_inline_splits_and_empty_inlines_make_no_line() {
  let doc = Document::parse(
    "<div id=h style='all:unset'><aside style='display:none'>x</aside><nav style='position:absolute'></nav><div id=p></div></div>\
         <span id=s> <i></i> <b style='position:absolute'>x</b> </span><span id=t style='padding-left:1px'></span><em id=u>x</em>\
         <p id=q>a <br class=x>b <br>c</p><style>br.x{display:none}</style>",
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
  let id = |name: &str| {
    (0..doc.nodes.len())
      .find(|&id| {
        doc.nodes[id]
          .attrs
          .get("id")
          .is_some_and(|value| value == name)
      })
      .unwrap()
  };
  assert!(holds_block_box(&doc, &computed, id("h")));
  assert!(!holds_block_box(&doc, &computed, id("s")));
  assert!(makes_no_line(&doc, &computed, id("s")));
  assert!(!makes_no_line(&doc, &computed, id("t")));
  assert!(!makes_no_line(&doc, &computed, id("u")));
  let inline = inline_text(&doc, &computed, id("q"), &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "a b\nc");
  assert_eq!(
    inline.runs.iter().map(|run| run.len).sum::<usize>(),
    inline.text.len()
  );
}

#[test]
fn capitalize_follows_words_across_inline_text() {
  let doc = Document::parse(
    "<p style='text-transform:capitalize'>foo<b>bar</b> don't 3d x.y a-b _c<i> e</i>f</p>",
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
  let inline = inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "Foobar Don't 3d X.y A-B _c Ef");
  let mut text = "ab cd".to_owned();
  text_transform(&mut text, 1..5, "capitalize");
  assert_eq!(text, "ab Cd");
}

#[test]
fn fallback_glyphs_measure_rows_with_a_normal_line_height() {
  let doc = Document::parse(
    "<p id=a style='font:16px Helvetica'>Hello 日本</p><p id=b style='font:16px Helvetica'>Héllo</p>\
         <p id=c style='font:16px/20px Helvetica'>Hello 日本</p>",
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
  let system = renderer::TextSystem::new();
  let mixed = |id| {
    let node = doc
      .nodes
      .iter()
      .position(|node| node.attrs.get("id").map(String::as_str) == Some(id));
    inline_text(&doc, &computed, node.unwrap(), &[], &[], [true; 2])
      .unwrap()
      .mixed(&system)
  };
  // Like Chrome, the font of `日本` grows the row, but not a fixed line height.
  assert_eq!([mixed("a"), mixed("b"), mixed("c")], [true, false, false]);
}

#[test]
fn uppercase_and_lowercase_take_full_case_mappings_like_chrome() {
  let doc = Document::parse(
    "<p style='text-transform:uppercase'>straße <b>ŉ ﬁx</b></p><div style='text-transform:lowercase'>İX ΟΔΟΣ ΣΑ ΟΔΟΣ'S ΟΔΟ<b>Σ</b></div>",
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
  let inline = inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "STRASSE ʼN FIX");
  assert_eq!(inline.ranges.last().map(|(_, range)| range.len()), Some(7));
  let inline = inline_text(&doc, &computed, element(&doc, "div"), &[], &[], [true; 2]).unwrap();
  // A sigma at the end of a word takes its final form.
  assert_eq!(&*inline.text, "i\u{307}x οδος σα οδοσ's οδοσ");
}

#[test]
fn pseudo_elements_of_inline_boxes_are_runs_boxes_and_atoms_of_the_text() {
  let doc = Document::parse(
    "<style>.t::after{content:' >>'}.b::before{content:'new';padding:0 4px;background:#cfc}.i::after{content:'';display:inline-block;width:9px}</style>\
     <p>a <a class=t>b</a> <b class=b>c</b> <a class=i>d</a> e</p>",
  );
  let id = element(&doc, "p");
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let inline = inline_text(&doc, &computed, id, &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "a b >> newc d\u{fffc} e");
  let b = element(&doc, "b");
  let boxes: Vec<_> = (inline.boxes.iter())
    .map(|inline_box| (inline.ranges[inline_box.index].clone(), inline_box.pseudo))
    .collect();
  assert_eq!(boxes, [((b, 7..10), 1)]);
  let (a, atom) = (element(&doc, ".i"), inline.atoms[0]);
  assert_eq!((atom.node, atom.pseudo, atom.at), (a, 2, 13));
}

#[test]
fn cached_line_heights_follow_the_style_and_the_zoom() {
  let mut style = crate::css::properties::Style::default();
  style.insert(crate::css::properties::Prop::LINE_HEIGHT, "10px");
  let style = Rc::new(style);
  for zoom in [1., 2., 1.] {
    assert_eq!(lines(&style, zoom), line_height(&style, zoom));
  }
  // A new style at a freed address must not take the old value.
  drop(style);
  for value in ["12px", "14px"] {
    let mut style = crate::css::properties::Style::default();
    style.insert(crate::css::properties::Prop::LINE_HEIGHT, value);
    let style = Rc::new(style);
    assert_eq!(lines(&style, 1.), line_height(&style, 1.));
  }
}

#[test]
fn boxes_with_one_equal_child_share_their_text_with_their_own_nodes() {
  let doc = Document::parse(
    "<div><span class=a>12</span><span class=a>12</span><span class=a>13</span><b><i style='display:inline-block'>x</i></b><b><i style='display:inline-block'>y</i></b></div>",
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
  let all = |selector: &str| {
    (0..doc.nodes.len())
      .filter(|&id| crate::dom::matches(&doc, id, selector))
      .collect::<Vec<_>>()
  };
  for id in all("span").into_iter().chain(all("b")) {
    let child = doc.nodes[id].children[0];
    for _ in 0..2 {
      let inline = inline_text(&doc, &computed, id, &[], &[], [true; 2]).unwrap();
      assert_eq!(inline.key, id);
      match inline.atoms.first() {
        Some(atom) => assert_eq!(atom.node, child),
        None => {
          assert_eq!(inline.ranges[0].0, child);
          assert_eq!(&*inline.text, doc.text(child));
        }
      }
    }
  }
}

#[test]
fn slotted_text_takes_no_opacity_of_the_light_tree() {
  let mut doc = Document::parse(
    "<b id=root><p id=p>a<slot id=slot style=display:inline></slot></p></b><div id=host style=opacity:0.5><span id=light>b</span></div>",
  );
  let (root, p, slot, host, light) = (
    element(&doc, "#root"),
    element(&doc, "#p"),
    element(&doc, "#slot"),
    element(&doc, "#host"),
    element(&doc, "#light"),
  );
  let mut computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  (doc.nodes[root].tag, doc.nodes[root].parent) = ("#fragment".into(), None);
  computed.children = Rc::new([(slot, vec![light]), (host, vec![p])].into_iter().collect());
  computed.shadows = Rc::new(crate::style::Shadows {
    roots: [(host, root)].into_iter().collect(),
    hosts: Rc::new([(root, host)].into_iter().collect()),
    ..Default::default()
  });
  doc.nodes.compose_children(slot, vec![light]);
  let inline = inline_text(&doc, &computed, p, &[], &[], [true; 2]).unwrap();
  assert_eq!(&*inline.text, "ab");
  assert!(inline.runs.iter().all(|run| run.color.a == 1.));
}

#[test]
fn pre_line_drops_spaces_before_a_line_break() {
  let doc = Document::parse("<p style=white-space:pre-line>a  \t\n  b \n</p>");
  let computed = compute_styles(
    &doc,
    800.,
    600.,
    None,
    &mut HashMap::new(),
    &mut StyleCache::default(),
    None,
  );
  let inline = inline_text(&doc, &computed, element(&doc, "p"), &[], &[], [true; 2]).unwrap();
  assert!(inline.text.starts_with("a\nb"));
  assert!(!inline.text.contains(" \n"));
}

#[test]
fn pre_line_drops_spaces_around_a_line_break_across_nodes_like_chrome() {
  // Chrome lays out each paragraph as "a" and "b" on two lines, and the span holds only "a" and its padding.
  let doc = Document::parse(
    "<p id=t1 style=white-space:pre-line><span>a </span>\nb</p>\
     <p id=t2 style=white-space:pre-line>a\n<span> \tb</span></p>\
     <p id=t4 style=white-space:pre-line><span style=padding-right:5px>a </span>\nb</p>",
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
  for p in ["#t1", "#t2", "#t4"] {
    let id = element(&doc, p);
    let inline = inline_text(&doc, &computed, id, &[], &[], [true; 2]).expect(p);
    assert_eq!(&*inline.text, "a\nb", "{p}");
    assert_eq!(
      inline.runs.iter().map(|run| run.len).sum::<usize>(),
      3,
      "{p}"
    );
    let span = doc.nodes[id]
      .children
      .iter()
      .find(|&&child| doc.nodes[child].tag == "span");
    let range = &inline
      .ranges
      .iter()
      .find(|(node, _)| Some(node) == span)
      .unwrap()
      .1;
    assert_eq!(
      &inline.text[range.clone()],
      if p == "#t2" { "b" } else { "a" },
      "{p}"
    );
  }
}

#[test]
fn nested_inline_boxes_around_a_block_are_split_up_to_their_line_block() {
  // Keep the test bounded even if a recursive walk visits each ancestor exponentially often.
  const DEPTH: usize = 15;
  let split = |outer: &str| {
    let doc = Document::parse(&format!(
      "<div style='display:{outer}'>{}<div>a</div>{}</div>",
      "<x-a>".repeat(DEPTH),
      "</x-a>".repeat(DEPTH)
    ));
    let computed = compute_styles(
      &doc,
      800.,
      600.,
      None,
      &mut HashMap::new(),
      &mut StyleCache::default(),
      None,
    );
    let outer = element(&doc, "div");
    let boxes: Vec<_> = std::iter::successors(Some(element(&doc, "div div")), |&id| {
      doc.nodes[id].parent.filter(|&up| up != outer)
    })
    .skip(1)
    .collect();
    assert_eq!(boxes.len(), DEPTH);
    let up = |id| line_block(&doc, &computed, id);
    (
      boxes
        .iter()
        .filter(|&&id| spliced(&doc, &computed, id))
        .count(),
      up(boxes[0]) == Some(outer),
      up(boxes[0]) == boxes.last().copied(),
    )
  };
  assert_eq!(split("block"), (DEPTH, true, false));
  // The item of a flex box is a block, which holds the lines of the boxes in it.
  assert_eq!(split("flex"), (DEPTH - 1, false, true));
}
