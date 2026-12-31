use crate::css::{
  properties::Prop, value::anchor, value::calc_size, value::color::color, value::corner_shape,
  value::easing::Easing, value::font::ordered, value::resolved::percent_sum,
  value::resolved::percent_text, value::shape, value::shape::BOXES, value::shape::Position,
  value::shape::Shape, value::shape::Shaped, value::shape_outside, value::shorthand::BORDER_IMAGE,
  value::shorthand::BORDER_IMAGE_INITIAL, value::shorthand::expand, value::tokens::components,
  value::tokens::number, value::units::Kind, value::units::Lengths, value::with_size,
};
pub(super) fn grammar(name: &str) -> Option<&'static str> {
  match name {
    "-webkit-text-decoration" => Some("*"),
    _ => Prop::find(name)?.grammar(),
  }
}

pub(crate) fn initial(name: &str) -> Option<&'static str> {
  INITIAL
    .binary_search_by(|(property, _)| (*property).cmp(name))
    .ok()
    .map(|index| INITIAL[index].1)
}

pub(crate) fn supports(name: &str, value: &str) -> Option<bool> {
  let name = Prop::unprefixed(name).unwrap_or(name);
  let value = value.trim();
  let custom = name.starts_with("--");
  let result = if custom {
    Some(true)
  } else {
    known(name, value)
  };
  // Only a value with `var()` or `attr()` is valid as it is written with these functions, so most values skip this
  // search.
  if result != Some(true)
    || value.contains('(') && (custom || value.contains("var(") || value.contains("attr("))
  {
    use std::sync::atomic::Ordering::Relaxed;
    let bits = crate::style::vars::functions(value);
    if bits & 1 != 0 {
      crate::style::vars::IFS.store(true, Relaxed);
    }
    if bits & 2 != 0 {
      crate::style::vars::RANDOMS.store(true, Relaxed);
    }
    if custom {
      if bits & 2 != 0 || value.contains("sibling-") {
        crate::style::vars::SIBLING_VARS.store(true, Relaxed);
      }
    } else if bits & 1 != 0 {
      // Like `var()`, `if()` and dashed functions make a value that is checked when it computes.
      return Some(grammar(name).is_some() && crate::style::vars::valid_ifs(value));
    } else if bits & 2 != 0 {
      // Each element computes its own `random()` values.
      return match crate::style::vars::randoms(value, &|_, _| 0.5) {
        Some(value) if !value.contains("random(") => supports(name, &value),
        _ => Some(false),
      };
    }
  }
  result
}

fn known(name: &str, value: &str) -> Option<bool> {
  // Like Chrome, `symbols()` takes strings, and two of them for `numeric` and `alphabetic`.
  if matches!(name, "list-style-type" | "list-style") && value.contains("symbols(") {
    let valid = crate::css::value::tokens::calls(value, "symbols(").all(|(_, args, _)| {
      let parts = components(args, ' ');
      let kind = parts
        .first()
        .copied()
        .filter(|part| !part.starts_with(['"', '\'']));
      let strings = &parts[usize::from(kind.is_some())..];
      let least = match kind {
        None | Some("cyclic" | "symbolic" | "fixed") => 1,
        Some("numeric" | "alphabetic") => 2,
        _ => return false,
      };
      strings.len() >= least && strings.iter().all(|part| part.starts_with(['"', '\'']))
    });
    if !valid {
      return Some(false);
    }
  }
  // The place functions are integers that each element computes.
  if value.contains("sibling-") {
    let value = value
      .replace("sibling-index()", "1")
      .replace("sibling-count()", "1");
    if !value.contains("sibling-") {
      return supports(name, &value);
    }
  }
  // Like `var()`, `attr()` makes a value that is checked when it computes.
  if name != "content" {
    let mut calls = crate::css::value::tokens::calls(value, "attr(").peekable();
    if calls.peek().is_some() {
      return Some(grammar(name).is_some() && calls.all(|(_, args, _)| !args.trim().is_empty()));
    }
  }
  // Grid lines and counters take `<integer>`: a number token with `.` or an exponent is not one.
  if (name.starts_with("grid-row") || name.starts_with("grid-column") || name == "grid-area")
    && !name.ends_with("-gap")
    || name.starts_with("counter-")
  {
    let number = |token: &str| {
      token.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
        && token.parse::<f64>().is_ok()
        && token.contains(['.', 'e', 'E'])
    };
    if value.split(['/', ' ']).any(number) {
      return Some(false);
    }
  }
  // Like Chrome, a font weight is in [1, 1000]. Math clamps to it.
  if name == "font-weight"
    && value
      .parse::<f64>()
      .is_ok_and(|weight| !(1. ..=1000.).contains(&weight))
  {
    return Some(false);
  }
  if matches!(name, "orphans" | "widows") && value.parse::<f64>().is_ok_and(|lines| lines < 1.) {
    return Some(false);
  }
  // Like Chrome, `default` is no name, and `auto` and a list with `none` are reserved.
  if name.starts_with("view-transition-")
    && value.split_ascii_whitespace().any(|word| {
      word.eq_ignore_ascii_case("default")
        || name == "view-transition-name" && word.eq_ignore_ascii_case("auto")
        || word.eq_ignore_ascii_case("none") && value.contains(' ')
    })
  {
    return Some(false);
  }
  // `<position>` has no three-value form, unlike `<bg-position>`.
  if matches!(name, "object-position" | "perspective-origin") && components(value, ' ').len() == 3 {
    return Some(false);
  }
  let lower = value.to_ascii_lowercase();
  // Whether no part between the separators is empty.
  let whole = |separator: char| {
    let mut end = None;
    components(&lower, separator).into_iter().all(|part| {
      let start = part.as_ptr() as usize - lower.as_ptr() as usize;
      let gap = &lower[end.unwrap_or(0)..start];
      let separators = usize::from(end.is_some());
      end = Some(start + part.len());
      gap.matches(separator).count() == separators
    }) && end == Some(lower.len())
  };
  if lower.is_empty() || lower.contains(',') && !lower.contains("var(") && !whole(',') {
    return grammar(name).map(|_| false);
  }
  // Like Chrome, `touch-action` takes at most one keyword of each axis, and `pinch-zoom` once.
  if name == "touch-action" {
    let count = |group: &[&str]| {
      (lower.split_ascii_whitespace())
        .filter(|word| group.contains(word))
        .count()
    };
    if count(&["pan-x", "pan-left", "pan-right"]) > 1
      || count(&["pan-y", "pan-up", "pan-down"]) > 1
      || count(&["pinch-zoom"]) > 1
    {
      return Some(false);
    }
  }
  // What these take is checked by their parsers, unless it is a keyword or comes later.
  let shaped = matches!(name, "clip-path" | "offset-path");
  let own = shaped
    || matches!(name, "mask-repeat" | "background-repeat")
    || name.starts_with("offset") && name != "offset-distance";
  let ordered = ordered(name, value);
  if (own || ordered.is_some())
    && !["var(", "env(", "attr("]
      .iter()
      .any(|function| lower.contains(function))
    && !matches!(
      lower.as_str(),
      "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
  {
    if let Some(ordered) = ordered {
      return Some(ordered.is_some() && grammar(name).is_some());
    }
    let parts = components(&lower, ' ');
    return Some(match name {
      _ if shaped && lower == "none" => true,
      _ if shaped && lower.starts_with("url(") => {
        parts.len() == 1 || name == "offset-path" && parts.len() == 2 && BOXES.contains(&parts[1])
      }
      "clip-path" => {
        Shaped::parse(value).is_some_and(|shaped| !matches!(shaped.shape, Some(Shape::Ray(_))))
      }
      // Like Chrome, a path here takes no fill rule.
      "offset-path" => Shaped::parse(value).is_some_and(|shaped| {
        shaped.reference != Some("margin-box")
          && !(matches!(shaped.shape, Some(Shape::Path(..)))
            && ["evenodd", "nonzero"]
              .iter()
              .any(|rule| lower.contains(rule)))
      }),
      "offset-anchor" | "offset-position" => {
        lower == "auto"
          || name == "offset-position" && lower == "normal"
          || Position::parse(&parts).is_some()
      }
      "offset-rotate" => shape::turn(&lower, &Lengths::new(16., 1., 1.)).is_some(),
      "mask-repeat" | "background-repeat" => components(&lower, ',').into_iter().all(|layer| {
        let parts = components(layer, ' ');
        let both = |part: &&str| matches!(*part, "repeat" | "no-repeat" | "space" | "round");
        match parts[..] {
          [one] => both(&one) || matches!(one, "repeat-x" | "repeat-y"),
          [_, _] => parts.iter().all(both),
          _ => false,
        }
      }),
      _ => {
        let mut parts = Vec::new();
        expand(name, value, &mut parts) && !parts.is_empty()
      }
    });
  }
  if let Some(index) = name
    .strip_prefix("border-image")
    .map(|longhand| {
      (
        longhand,
        BORDER_IMAGE.iter().position(|name| name[12..] == *longhand),
      )
    })
    .filter(|(longhand, index)| longhand.is_empty() || index.is_some())
    .map(|(_, index)| index)
  {
    if lower.contains("var(")
      || matches!(
        lower.as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
      )
    {
      return Some(true);
    }
    // A longhand is valid when the shorthand takes it in its place and sets nothing else.
    let text = match index {
      Some(2) => format!("100% / {value}"),
      Some(3) => format!("100% / / {value}"),
      _ => value.to_owned(),
    };
    return Some(
      crate::css::value::shorthand::border_image(&text).is_some_and(|parts| {
        index.is_none()
          || (0..5).all(|other| {
            Some(other) == index
              || (other == 1 && matches!(index, Some(2 | 3)))
              || parts[other] == BORDER_IMAGE_INITIAL[other]
          })
      }),
    );
  }
  if let Some(axis) = name.strip_prefix("contain-intrinsic-")
    && !matches!(
      lower.as_str(),
      "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
    && !lower.contains("var(")
  {
    // Each axis is `none`, a length, or `auto` before one of them.
    let mut axes = 0;
    let mut tokens = components(&lower, ' ').into_iter();
    while let Some(token) = tokens.next() {
      let token = match token {
        "auto" => tokens.next().unwrap_or_default(),
        token => token,
      };
      if !(token == "none" || syntax_matches("<non-negative-length>", token)) {
        return Some(false);
      }
      axes += 1;
    }
    return Some(axes == 1 || axes == 2 && axis == "size");
  }
  if let Some(axis) = name.strip_prefix("background-position-")
    && !lower.contains("var(")
    && !matches!(
      lower.as_str(),
      "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
  {
    let edges = match axis {
      "x" => ["left", "right"],
      _ => ["top", "bottom"],
    };
    return Some(components(&lower, ',').into_iter().all(
      |layer| match components(layer, ' ')[..] {
        [one] => {
          one == "center" || edges.contains(&one) || syntax_matches("<length-percentage>", one)
        }
        [edge, offset] => edges.contains(&edge) && syntax_matches("<length-percentage>", offset),
        _ => false,
      },
    ));
  }
  // Four lengths or `auto`, with commas or without.
  if name == "clip"
    && let Some(args) = lower
      .strip_prefix("rect(")
      .and_then(|args| args.strip_suffix(')'))
    && !args.contains("var(")
  {
    let parts = match args.contains(',') {
      true => components(args, ','),
      false => components(args, ' '),
    };
    return Some(
      parts.len() == 4
        && parts
          .iter()
          .all(|part| part.trim() == "auto" || syntax_matches("<length>", part.trim())),
    );
  }
  if name == "display" && (lower.contains(' ') || lower == "flow") && !lower.contains("var(") {
    return Some(display(&lower).is_some());
  }
  // The marks of the cascade are not for pages.
  if name.starts_with("-internal-") {
    return Some(false);
  }
  // The maximum sizes have no `auto`.
  if name.starts_with("max-") && lower.contains("calc-size(auto") {
    return Some(false);
  }
  // An axis, and then how strict it is.
  if name == "scroll-snap-type"
    && !lower.contains("var(")
    && let parts = components(&lower, ' ')
    && (matches!(parts[..], ["mandatory" | "proximity", ..])
      || parts.len() == 2 && !matches!(parts[1], "mandatory" | "proximity"))
  {
    return Some(false);
  }
  // Like Chrome, a box and a length with a unit, each once, and no math.
  if name == "overflow-clip-margin"
    && let parts = components(&lower, ' ')
    && (parts
      .iter()
      .any(|part| part.contains(['(']) && !part.starts_with("var("))
      || parts.iter().any(|part| part.parse::<f32>().is_ok())
      || parts.len() == 2 && parts[0].ends_with("-box") == parts[1].ends_with("-box"))
  {
    return Some(false);
  }
  if matches!(
    name,
    "anchor-name"
      | "anchor-scope"
      | "position-anchor"
      | "position-area"
      | "position-try"
      | "position-try-fallbacks"
      | "position-try-order"
      | "position-visibility"
  ) {
    return Some(
      lower.contains("var(")
        || matches!(
          lower.as_str(),
          "inherit" | "initial" | "unset" | "revert" | "revert-layer"
        )
        || anchor::specified(name, value).is_some(),
    );
  }
  // Like Chrome, an animation has two times at most, where `auto` is the first, and one name.
  if name == "animation" && !lower.contains("var(") {
    for item in components(&lower, ',') {
      let (mut times, mut names) = (0, 0);
      for part in components(item, ' ') {
        if crate::css::value::easing::time(part).is_some() || part == "auto" && times == 0 {
          times += 1;
        } else if !part.contains('(')
          // Rust also reads `infinity` and `nan`.
          && !part
            .parse::<f64>()
            .is_ok_and(|_| part.ends_with(|c: char| !c.is_ascii_alphabetic()))
          && !crate::css::value::easing::timing_function(part)
          && !matches!(
            part,
            "infinite"
              | "normal"
              | "reverse"
              | "alternate"
              | "alternate-reverse"
              | "forwards"
              | "backwards"
              | "both"
              | "none"
              | "running"
              | "paused"
          )
        {
          names += 1;
        }
      }
      if times > 2 || names > 1 {
        return Some(false);
      }
    }
  }
  if name.contains("timeline") || name.starts_with("animation-range") {
    return Some(
      lower.contains("var(")
        || matches!(
          lower.as_str(),
          "inherit" | "initial" | "unset" | "revert" | "revert-layer"
        )
        || super::timeline::items(name, value).is_some(),
    );
  }
  if anchor::has_function(value) && !lower.contains("var(") {
    return Some(anchor::canonical(name, value).is_some_and(|text| {
      anchor::replace(&text, &mut |_| Some("1px".into()))
        .is_some_and(|text| supports(name, &text) == Some(true))
    }));
  }
  // Grammars that the syntax strings can't write. Each takes every valid form, as Chrome does.
  if !lower.contains("var(")
    && !matches!(
      lower.as_str(),
      "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
  {
    let is = |syntax: &str, part: &str| syntax_matches(syntax, part);
    fn words(value: &str) -> Vec<&str> {
      components(value, ' ')
    }
    fn items(value: &str) -> Vec<&str> {
      components(value, ',')
    }
    // A name that isn't a CSS-wide keyword or `default`.
    let ident = |part: &str| {
      let rest = part.strip_prefix('-').unwrap_or(part);
      (rest
        .starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '-' | '\\') || !c.is_ascii())
        && part
          .chars()
          .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '\\') || !c.is_ascii()))
        && !matches!(
          part,
          "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
        )
    };
    let string = |part: &str| {
      part.len() >= 2
        && (part.starts_with('"') && part.ends_with('"')
          || part.starts_with('\'') && part.ends_with('\''))
    };
    let lp = |part: &str| is("<length-percentage>", part);
    let size = |part: &str| is("<non-negative-length-percentage>", part);
    let edges = ["left", "right", "top", "bottom", "center"];
    // `<position>`, and for `<bg-position>` also the forms with three parts.
    let position = |parts: &[&str], three: bool| match parts.len() {
      3 if three => {
        let mut groups: Vec<Vec<&str>> = Vec::new();
        for &part in parts {
          match groups.last_mut() {
            _ if edges.contains(&part) => groups.push(vec![part]),
            Some(group) if group.len() == 1 => group.push(part),
            _ => return false,
          }
        }
        let horizontal = |group: &[&str]| matches!(group[0], "left" | "right");
        groups.len() == 2 && {
          let mut four = Vec::new();
          for (at, group) in groups.iter().enumerate() {
            match group[..] {
              ["center"] => four.extend([
                if horizontal(&groups[1 - at]) {
                  "top"
                } else {
                  "left"
                },
                "50%",
              ]),
              [edge] => four.extend([edge, "0%"]),
              _ => four.extend_from_slice(group),
            }
          }
          Position::parse(&four).is_some()
        }
      }
      _ => Position::parse(parts).is_some(),
    };
    // A track size of a grid, which takes `fr` when `flexible`.
    let breadth = |part: &str, flexible: bool| {
      matches!(part, "auto" | "min-content" | "max-content")
        || size(part)
        || flexible
          && part
            .strip_suffix("fr")
            .is_some_and(|number| number.parse::<f64>().is_ok_and(|n| n >= 0.))
    };
    let track = |part: &str| {
      breadth(part, true)
        || match part.strip_suffix(')').and_then(|part| part.split_once('(')) {
          Some(("minmax", args)) => matches!(
            items(args)[..],
            [min, max] if breadth(min, false) && breadth(max, true)
          ),
          Some(("fit-content", arg)) => size(arg.trim()),
          _ => false,
        }
    };
    let names = |part: &str| {
      part
        .strip_prefix('[')
        .and_then(|part| part.strip_suffix(']'))
        .is_some_and(|names| {
          names
            .split_ascii_whitespace()
            .all(|name| ident(name) && name != "span" && name != "auto")
        })
    };
    // Tracks with names between them, and no two name lists in a row.
    let tracks = |parts: &[&str], repeat: bool| {
      let (mut named, mut count, mut automatic) = (false, 0, false);
      for &part in parts {
        if names(part) {
          if named {
            return false;
          }
          named = true;
          continue;
        }
        named = false;
        count += 1;
        let Some(args) = part
          .strip_prefix("repeat(")
          .and_then(|part| part.strip_suffix(')'))
        else {
          if !track(part) {
            return false;
          }
          continue;
        };
        let Some((times, body)) = args.split_once(',') else {
          return false;
        };
        let times = times.trim();
        let auto = matches!(times, "auto-fill" | "auto-fit");
        if repeat
          || auto && std::mem::replace(&mut automatic, true)
          || !auto && !times.parse::<u32>().is_ok_and(|times| times > 0)
        {
          return false;
        }
        let body = words(body);
        let (mut named, mut inner) = (false, 0);
        // Repeats to fill the room take only tracks with a fixed size.
        let fixed = |part: &str| {
          !auto
            || size(part)
            || part
              .strip_prefix("minmax(")
              .and_then(|args| args.strip_suffix(')'))
              .is_some_and(|args| items(args).iter().any(|part| size(part)))
        };
        for part in &body {
          if names(part) {
            if named {
              return false;
            }
            named = true;
          } else if track(part) && fixed(part) {
            (named, inner) = (false, inner + 1);
          } else {
            return false;
          }
        }
        if inner == 0 {
          return false;
        }
      }
      count > 0
    };
    // A grid line: `auto`, a name, or an integer and a name, with `span` before them in any order.
    let line = |value: &str| {
      let parts = words(value);
      let integer = |part: &str| {
        part
          .parse::<i32>()
          .map_or_else(|_| is("<integer>", part), |n| n != 0)
      };
      let span = parts.contains(&"span");
      let (mut numbers, mut idents) = (0, 0);
      if parts[..] == ["auto"] {
        return true;
      }
      for part in &parts {
        match *part {
          "span" => {}
          part if integer(part) && !(span && part.starts_with('-')) => numbers += 1,
          part if ident(part) && part != "auto" => idents += 1,
          _ => return false,
        }
      }
      let spans = parts.iter().filter(|part| **part == "span").count();
      match parts[..] {
        _ if spans > 1 || numbers > 1 || idents > 1 => false,
        // `span` comes first or last.
        _ if span && parts[0] != "span" && parts[parts.len() - 1] != "span" => false,
        _ => numbers + idents > 0,
      }
    };
    let checked = match name {
      "all" => Some(false),
      "aspect-ratio" => {
        let spaced = lower.replace('/', " / ");
        let mut parts = words(&spaced);
        if parts.first() == Some(&"auto") {
          parts.remove(0);
        } else if parts.last() == Some(&"auto") {
          parts.pop();
        }
        let number = |part: &str| is("<non-negative-number>", part);
        Some(match parts[..] {
          [] => lower == "auto",
          [one] => number(one),
          [a, "/", b] => number(a) && number(b),
          _ => false,
        })
      }
      "rotate" => {
        let parts = words(&lower);
        let angle = |part: &str| is("<angle>", part);
        let axis = |part: &str| matches!(part, "x" | "y" | "z");
        Some(match parts[..] {
          ["none"] => true,
          [one] => angle(one),
          [a, b] => axis(a) && angle(b) || angle(a) && axis(b),
          [a, b, c, d] => {
            angle(a) && [b, c, d].iter().all(|part| is("<number>", part))
              || angle(d) && [a, b, c].iter().all(|part| is("<number>", part))
          }
          _ => false,
        })
      }
      "scale" => Some(is("none|[<number>|<percentage>]{1,3}", &lower)),
      "translate" => Some(match words(&lower)[..] {
        ["none"] => true,
        [x] => lp(x),
        [x, y] => lp(x) && lp(y),
        [x, y, z] => lp(x) && lp(y) && is("<length>", z),
        _ => false,
      }),
      "box-shadow" | "text-shadow" if lower != "none" => {
        let boxed = name == "box-shadow";
        Some(items(&lower).iter().all(|shadow| {
          let (mut lengths, mut ended, mut colors, mut inset) = (Vec::new(), false, 0, 0);
          for part in words(shadow) {
            if is("<length>", part) {
              if ended {
                return false;
              }
              lengths.push(part);
            } else {
              ended |= !lengths.is_empty();
              if part == "inset" && boxed {
                inset += 1;
              } else if is("<color>", part) {
                colors += 1;
              } else {
                return false;
              }
            }
          }
          (2..=if boxed { 4 } else { 3 }).contains(&lengths.len())
            && lengths.get(2).is_none_or(|blur| !blur.starts_with('-'))
            && colors <= 1
            && inset <= 1
        }))
      }
      "font-family" => Some(
        !lower.ends_with(',')
          && !lower.starts_with(',')
          && items(&lower).iter().all(|family| {
            let parts = words(family);
            match parts[..] {
              [one] if string(one) => true,
              // Like Chrome, a name of more words doesn't start with a generic family.
              [
                "serif" | "sans-serif" | "cursive" | "fantasy" | "monospace" | "system-ui" | "math"
                | "-webkit-body",
                _,
                ..,
              ] => false,
              [one] => ident(one),
              _ => parts.iter().all(|part| {
                ident(part) || matches!(*part, "inherit" | "initial" | "unset" | "revert")
              }),
            }
          }),
      ),
      "transition" => {
        let list = items(&lower);
        Some(list.iter().all(|item| {
          let (mut times, mut easings, mut properties, mut behaviors) = (0, 0, 0, 0);
          for part in words(item) {
            if crate::css::value::easing::time(part).is_some() {
              times += 1;
            } else if crate::css::value::easing::timing_function(part) {
              easings += 1;
            } else if matches!(part, "normal" | "allow-discrete") {
              behaviors += 1;
            } else if ident(part) && (part != "none" || list.len() == 1) {
              properties += 1;
            } else {
              return false;
            }
          }
          times <= 2 && easings <= 1 && properties <= 1 && behaviors <= 1
        }))
      }
      "transition-property" => {
        let list = items(&lower);
        Some(
          lower == "none"
            || list
              .iter()
              .all(|part| ident(part) && *part != "none" && !part.contains(' ')),
        )
      }
      "will-change" => Some(
        lower == "auto"
          || items(&lower)
            .iter()
            .all(|part| ident(part) && !matches!(*part, "will-change" | "none" | "all" | "auto")),
      ),
      "grid-template-columns" | "grid-template-rows" => {
        let parts = words(&lower);
        Some(match parts[..] {
          ["none"] => true,
          ["subgrid", ref rest @ ..] => rest.iter().all(|part| {
            names(part)
              || part
                .strip_prefix("repeat(")
                .and_then(|part| part.strip_suffix(')'))
                .and_then(|args| args.split_once(','))
                .is_some_and(|(times, body)| {
                  (matches!(times.trim(), "auto-fill")
                    || times.trim().parse::<u32>().is_ok_and(|n| n > 0))
                    && words(body).iter().all(|part| names(part))
                })
          }),
          _ => tracks(&parts, false),
        })
      }
      "grid-auto-columns" | "grid-auto-rows" => Some(words(&lower).iter().all(|part| track(part))),
      "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
        Some(line(&lower))
      }
      "grid-row" | "grid-column" | "grid-area" => {
        let lines = components(&lower, '/');
        Some(
          whole('/')
            && lines.len() <= if name == "grid-area" { 4 } else { 2 }
            && lines.iter().all(|value| line(value)),
        )
      }
      "grid-template-areas" if lower != "none" => {
        let rows: Option<Vec<Vec<String>>> = words(value.trim())
          .iter()
          .map(|row| {
            string(row).then(|| {
              let mut cells = Vec::new();
              let mut last_dot = false;
              for word in row[1..row.len() - 1].split_ascii_whitespace() {
                // A run of dots, also next to each other, is one empty cell.
                let mut rest = word;
                while !rest.is_empty() {
                  let dots = rest.len() - rest.trim_start_matches('.').len();
                  if dots > 0 {
                    if !last_dot || rest.len() != word.len() {
                      cells.push(".".to_owned());
                    }
                    last_dot = true;
                    rest = &rest[dots..];
                  } else {
                    let end = rest.find('.').unwrap_or(rest.len());
                    cells.push(rest[..end].to_owned());
                    last_dot = false;
                    rest = &rest[end..];
                  }
                }
                last_dot = false;
              }
              cells
            })
          })
          .collect();
        Some(rows.is_some_and(|rows| {
          let width = rows.first().map_or(0, Vec::len);
          width > 0
            && rows.iter().all(|row| row.len() == width)
            && rows
              .iter()
              .flatten()
              .filter(|cell| *cell != ".")
              .all(|area| {
                // The cells of each area make a rectangle.
                let at: Vec<(usize, usize)> = (rows.iter().enumerate())
                  .flat_map(|(y, row)| {
                    (row.iter().enumerate())
                      .filter(|(_, cell)| *cell == area)
                      .map(move |(x, _)| (x, y))
                  })
                  .collect();
                let [x0, x1, y0, y1] = [
                  at.iter().map(|at| at.0).min().unwrap_or(0),
                  at.iter().map(|at| at.0).max().unwrap_or(0),
                  at.iter().map(|at| at.1).min().unwrap_or(0),
                  at.iter().map(|at| at.1).max().unwrap_or(0),
                ];
                (x1 - x0 + 1) * (y1 - y0 + 1) == at.len()
              })
        }))
      }
      "border-radius" => {
        let sides = components(&lower, '/');
        Some(
          (1..=2).contains(&sides.len())
            && sides.iter().all(|side| {
              let parts = words(side);
              (1..=4).contains(&parts.len()) && parts.iter().all(|part| size(part))
            }),
        )
      }
      "background-size" | "mask-size" => {
        Some(items(&lower).iter().all(|layer| match words(layer)[..] {
          ["cover" | "contain"] => true,
          [one] => one == "auto" || size(one),
          [a, b] => [a, b].iter().all(|part| *part == "auto" || size(part)),
          _ => false,
        }))
      }
      "background-position" | "mask-position" => Some(
        items(&lower)
          .iter()
          .all(|layer| position(&words(layer), true)),
      ),
      "object-position" | "perspective-origin" => Some(position(&words(&lower), false)),
      "transform-origin" => {
        let parts = words(&lower);
        let (xy, z) = match parts.len() {
          3 => (&parts[..2], Some(parts[2])),
          _ => (&parts[..], None),
        };
        Some(
          z.is_none_or(|z| is("<length>", z))
            && match xy[..] {
              [one] => edges.contains(&one) || lp(one),
              [a, b] => Position::parse(&[a, b]).is_some(),
              _ => false,
            },
        )
      }
      "font-feature-settings" | "font-variation-settings" if lower != "normal" => {
        let numbered = name == "font-variation-settings";
        Some(items(value.trim()).iter().all(|setting| {
          let parts = words(setting);
          let tag = |part: &str| string(part) && part.len() == 6 && part.is_ascii();
          match parts[..] {
            [one] => !numbered && tag(one),
            [one, value] if numbered => tag(one) && is("<number>", value),
            [one, value] => {
              tag(one)
                && (matches!(value.to_ascii_lowercase().as_str(), "on" | "off")
                  || is("<integer>", value))
            }
            _ => false,
          }
        }))
      }
      "quotes" => {
        let parts = words(value.trim());
        Some(
          matches!(lower.as_str(), "none" | "auto")
            || parts.len().is_multiple_of(2) && parts.iter().all(|part| string(part)),
        )
      }
      "counter-increment" | "counter-reset" | "counter-set" if lower != "none" => {
        let parts = words(&lower);
        let mut named = false;
        Some(parts.iter().all(|part| {
          if ident(part) && *part != "none" {
            named = true;
            true
          } else {
            std::mem::take(&mut named) && is("<integer>", part)
          }
        }))
      }
      "cursor" => {
        let list = items(&lower);
        let (keyword, images) = list.split_last().unwrap_or((&"", &[]));
        Some(
          CURSORS.split(' ').any(|cursor| cursor == *keyword)
            && images.iter().all(|image| match words(image)[..] {
              [image] | [image, _, _] if !is("<image>", image) => false,
              [_] => true,
              [_, x, y] => is("<number>", x) && is("<number>", y),
              _ => false,
            }),
        )
      }
      "stroke-dasharray" if lower != "none" => Some(items(&lower).iter().all(|item| {
        words(item)
          .iter()
          .all(|part| size(part) || is("<non-negative-number>", part))
      })),
      "fill" | "stroke" => Some(match words(&lower)[..] {
        ["none" | "context-fill" | "context-stroke"] => true,
        [one] => is("<color>", one) || one.starts_with("url("),
        [url, fallback] => {
          url.starts_with("url(") && (fallback == "none" || is("<color>", fallback))
        }
        _ => false,
      }),
      "columns" => {
        let parts = words(&lower);
        let lengths = parts
          .iter()
          .filter(|part| is("<non-negative-length>", part))
          .count();
        let counts = parts
          .iter()
          .filter(|part| is("<integer>", part) && !part.starts_with('-') && **part != "0")
          .count();
        let autos = parts.iter().filter(|part| **part == "auto").count();
        Some(
          (1..=2).contains(&parts.len())
            && lengths <= 1
            && counts <= 1
            && lengths + counts + autos == parts.len(),
        )
      }
      "container" => {
        let parts = components(&lower, '/');
        let types = |kind: &str| {
          crate::css::value::font::ordered("container-type", kind)
            .is_some_and(|kind| kind.is_some())
        };
        Some(match parts[..] {
          _ if lower.starts_with('/') => false,
          [names, ref kind @ ..] => {
            (names.trim() == "none"
              || words(names)
                .iter()
                .all(|name| ident(name) && !matches!(*name, "none" | "and" | "or" | "not")))
              && kind.iter().all(|kind| types(kind))
          }
          _ => false,
        })
      }
      "text-decoration" => {
        let (mut lines, mut none, mut styles, mut colors, mut widths) = (Vec::new(), 0, 0, 0, 0);
        for part in words(&lower) {
          match part {
            "none" => none += 1,
            "underline" | "overline" | "line-through" | "blink" | "spelling-error"
            | "grammar-error" => {
              if lines.contains(&part) {
                return Some(false);
              }
              lines.push(part);
            }
            "solid" | "double" | "dotted" | "dashed" | "wavy" => styles += 1,
            "auto" | "from-font" => widths += 1,
            _ if lp(part) => widths += 1,
            _ if is("<color>", part) => colors += 1,
            _ => return Some(false),
          }
        }
        Some(
          none + usize::from(!lines.is_empty()) <= 1 && styles <= 1 && colors <= 1 && widths <= 1,
        )
      }
      "text-box-edge" | "text-box" => {
        let mut parts = words(&lower);
        let trim = match name {
          "text-box" => parts
            .iter()
            .position(|part| matches!(*part, "none" | "trim-start" | "trim-end" | "trim-both"))
            .map(|at| parts.remove(at)),
          _ => None,
        };
        Some(match parts[..] {
          [] => trim.is_some(),
          ["normal"] => name == "text-box" && trim.is_none(),
          ["auto" | "text"] => true,
          [over, under] => {
            matches!(over, "text" | "cap" | "ex") && matches!(under, "text" | "alphabetic")
          }
          _ => false,
        })
      }
      "list-style" => {
        let (mut positions, mut images, mut types, mut nones) = (0, 0, 0, 0);
        for part in words(&lower) {
          match part {
            "none" => nones += 1,
            "inside" | "outside" if positions == 0 => positions += 1,
            _ if is("<image>", part) => images += 1,
            _ if string(part) || ident(part) || part.starts_with("symbols(") => types += 1,
            _ => return Some(false),
          }
        }
        Some(positions <= 1 && images <= 1 && types <= 1 && images + types + nones <= 2)
      }
      "list-style-type" => {
        Some(string(value.trim()) || ident(&lower) || lower.starts_with("symbols("))
      }
      "animation" => {
        use crate::css::value::easing::{time, timing_function};
        // Like Chrome, each part takes the first free longhand that accepts it.
        Some(
          !lower.ends_with(',')
            && items(&lower).iter().all(|item| {
              let mut used = [false; 8];
              !item.trim().is_empty()
                && words(item).iter().all(|&part| {
                  let fits = [
                    part == "auto" || time(part).is_some_and(|time| time >= 0.),
                    timing_function(part),
                    time(part).is_some(),
                    part == "infinite" || is("<non-negative-number>", part),
                    ["normal", "reverse", "alternate", "alternate-reverse"].contains(&part),
                    ["none", "forwards", "backwards", "both"].contains(&part),
                    matches!(part, "running" | "paused"),
                    ident(part) || string(part),
                  ];
                  let slot = (0..8).find(|&slot| !used[slot] && fits[slot]);
                  slot.inspect(|&slot| used[slot] = true).is_some()
                })
            }),
        )
      }
      "background" | "mask" => {
        let mask = name == "mask";
        let layers = items(&lower);
        let last = layers.len() - 1;
        if lower.ends_with(',') {
          return Some(false);
        }
        let edge = |part: &str| edges.contains(&part) || lp(part);
        Some(layers.iter().enumerate().all(|(index, layer)| {
          let halves = components(layer, '/');
          if layer.trim().starts_with('/') || layer.trim().ends_with('/') {
            return false;
          }
          let (before, after) = match halves[..] {
            [one] => (words(one), Vec::new()),
            [one, two] => (words(one), words(two)),
            _ => return false,
          };
          // The position is the one run of position parts, and comes right before a size.
          let runs: Vec<(usize, usize)> = (0..before.len())
            .filter(|&at| edge(before[at]) && (at == 0 || !edge(before[at - 1])))
            .map(|at| {
              (
                at,
                (at..before.len())
                  .take_while(|&end| edge(before[end]))
                  .count(),
              )
            })
            .collect();
          let sized = match after.first() {
            Some(&("cover" | "contain")) => 1,
            _ => after
              .iter()
              .take(2)
              .take_while(|part| **part == "auto" || size(part))
              .count(),
          };
          if runs.len() > 1
            || runs
              .first()
              .is_some_and(|&(at, len)| !position(&before[at..at + len], true))
            || !after.is_empty()
              && (sized == 0
                || runs
                  .first()
                  .is_none_or(|&(at, len)| at + len != before.len()))
          {
            return false;
          }
          let rest = (before.iter().enumerate())
            .filter(|(at, _)| {
              runs
                .first()
                .is_none_or(|&(start, len)| !(start..start + len).contains(at))
            })
            .map(|(_, part)| *part)
            .chain(after.into_iter().skip(sized));
          let both = |part: &str| matches!(part, "repeat" | "no-repeat" | "space" | "round");
          let boxes = ["border-box", "padding-box", "content-box"];
          // Image, repeat, attachment or composite, mode or color, and the two boxes.
          // Two boxes at most, and of the boxes only for the clip one at most.
          let (mut used, mut boxed, mut clips, mut previous) = ([false; 4], 0, 0, "");
          for part in rest {
            let slot = match part {
              "none" => 0,
              _ if both(previous) && both(part) => {
                previous = "";
                continue;
              }
              _ if both(part) || matches!(part, "repeat-x" | "repeat-y") => 1,
              "scroll" | "fixed" | "local" if !mask => 2,
              "add" | "subtract" | "intersect" | "exclude" if mask => 2,
              "alpha" | "luminance" | "match-source" if mask => 3,
              _ if boxes.contains(&part)
                || mask && matches!(part, "fill-box" | "stroke-box" | "view-box" | "no-clip")
                || !mask && part == "text" =>
              {
                boxed += 1;
                clips += usize::from(matches!(part, "no-clip" | "text"));
                if boxed > 2 || clips > 1 {
                  return false;
                }
                previous = part;
                continue;
              }
              _ if is("<image>", part) => 0,
              _ if !mask && index == last && is("<color>", part) => 3,
              _ => return false,
            };
            if std::mem::replace(&mut used[slot], true) {
              return false;
            }
            previous = part;
          }
          true
        }))
      }
      "column-rule" => {
        let styles = [
          "none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset",
          "outset",
        ];
        let mut used = [false; 3];
        Some(words(&lower).iter().all(|&part| {
          let slot =
            if matches!(part, "thin" | "medium" | "thick") || is("<non-negative-length>", part) {
              0
            } else if styles.contains(&part) {
              1
            } else if is("<color>", part) {
              2
            } else {
              return false;
            };
          !std::mem::replace(&mut used[slot], true)
        }))
      }
      "font" => {
        if matches!(
          lower.as_str(),
          "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar"
        ) {
          return Some(true);
        }
        let halves = components(&lower, '/');
        if lower.ends_with('/') {
          return Some(false);
        }
        let (head, tail) = match halves[..] {
          [one] => (one, None),
          [one, two] => (one, Some(two)),
          _ => return Some(false),
        };
        let sizes = [
          "xx-small",
          "x-small",
          "small",
          "medium",
          "large",
          "x-large",
          "xx-large",
          "xxx-large",
          "larger",
          "smaller",
          "math",
        ];
        let font_size = |part: &str| sizes.contains(&part) || size(part);
        let parts = words(head);
        let Some(at) = parts.iter().position(|part| font_size(part)) else {
          return Some(false);
        };
        // Style, variant, weight and stretch, in any order, before the size.
        let mut used = [false; 4];
        let mut skip = false;
        for (index, &part) in parts[..at].iter().enumerate() {
          if std::mem::take(&mut skip) {
            continue;
          }
          let slot = match part {
            "normal" => continue,
            "italic" => 0,
            "oblique" => {
              // Like the shorthand, the angle is in [-90deg, 90deg].
              skip = parts[..at].get(index + 1).is_some_and(|next| {
                Lengths::new(16., 100., 100.)
                  .math(next, f32::NAN, &[])
                  .is_some_and(|(angle, kind)| kind == Kind::Angle && angle.abs() <= 90.)
              });
              0
            }
            "small-caps" => 1,
            "bold" | "bolder" | "lighter" => 2,
            _ if part
              .parse::<f64>()
              .is_ok_and(|weight| (1. ..=1000.).contains(&weight)) =>
            {
              2
            }
            "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
            | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded" => 3,
            _ => return Some(false),
          };
          if std::mem::replace(&mut used[slot], true) {
            return Some(false);
          }
        }
        let (family, height) = match tail {
          None => (parts[at + 1..].join(" "), None),
          Some(tail) => {
            let rest = words(tail);
            if at + 1 != parts.len() || rest.is_empty() {
              return Some(false);
            }
            (rest[1..].join(" "), Some(rest[0]))
          }
        };
        Some(
          at < 5
            && height.is_none_or(|height| {
              height == "normal" || is("<non-negative-number>", height) || size(height)
            })
            && !matches!(
              family.as_str(),
              "" | "inherit" | "initial" | "unset" | "revert" | "revert-layer"
            )
            && supports("font-family", &family) == Some(true),
        )
      }
      // `none`, or a basis before or after one or two factors. A zero is a factor unless two come before it.
      "flex" => {
        let factor = |part: &str| is("<non-negative-number>", part);
        let basis = |part: &str| supports("flex-basis", part) == Some(true);
        Some(match words(&lower)[..] {
          [one] => one == "none" || factor(one) || basis(one),
          [a, b] if factor(a) => factor(b) || basis(b),
          [a, b] => basis(a) && factor(b),
          [a, b, c] if factor(a) => factor(b) && basis(c),
          [a, b, c] => basis(a) && factor(b) && factor(c),
          _ => false,
        })
      }
      "grid" | "grid-template" => {
        let halves = components(value, '/');
        if halves.is_empty() {
          return Some(false);
        }
        // `auto-flow` and `dense` and the implicit tracks of one axis of `grid`.
        let flow = |side: &str| {
          let side = side.to_ascii_lowercase();
          let parts = words(&side);
          let keys = parts
            .iter()
            .take_while(|part| matches!(**part, "auto-flow" | "dense"))
            .count();
          (parts.contains(&"auto-flow")).then(|| {
            (keys == 1 || keys == 2 && parts[0] != parts[1])
              && parts[keys..].iter().all(|part| track(part))
          })
        };
        if name == "grid"
          && let [rows, columns] = halves[..]
          && let Some((valid, other, axis)) = (flow(rows).map(|valid| (valid, columns, "columns")))
            .or_else(|| flow(columns).map(|valid| (valid, rows, "rows")))
        {
          let axis = format!("grid-template-{axis}");
          return Some(valid && flow(other).is_none() && supports(&axis, other) == Some(true));
        }
        let parts = words(halves[0]);
        if !parts.iter().any(|part| string(part)) {
          return Some(match halves[..] {
            [rows, columns] => {
              supports("grid-template-rows", rows) == Some(true)
                && supports("grid-template-columns", columns) == Some(true)
            }
            _ => lower == "none",
          });
        }
        // Rows of areas, each with names before and after it and one size after it.
        let (mut strings, mut lists, mut sized) = (Vec::new(), 0, false);
        for part in &parts {
          if string(part) {
            strings.push(*part);
            (lists, sized) = (0, false);
          } else if names(part) && lists < 1 + usize::from(!strings.is_empty()) {
            lists += 1;
          } else if !sized && lists == 0 && !strings.is_empty() && track(&part.to_ascii_lowercase())
          {
            sized = true;
          } else {
            return Some(false);
          }
        }
        Some(
          lists <= 1
            && halves.len() <= 2
            && supports("grid-template-areas", &strings.join(" ")) == Some(true)
            && halves.get(1).is_none_or(|columns| {
              !columns.to_ascii_lowercase().contains("repeat(")
                && supports("grid-template-columns", columns) == Some(true)
            }),
        )
      }
      "content" => {
        let halves = components(&lower, '/');
        if lower.starts_with('/') || lower.ends_with('/') {
          return Some(false);
        }
        let generated = |part: &str| {
          let function = |prefix: &str| {
            part
              .strip_prefix(prefix)
              .and_then(|part| part.strip_suffix(')'))
              .map(items)
          };
          let style = |part: Option<&&str>| {
            part.is_none_or(|style| {
              let style = style.trim();
              ident(style) || style.starts_with("symbols(")
            })
          };
          string(part)
            || match (
              function("counter("),
              function("counters("),
              function("attr("),
            ) {
              (Some(args), ..) => {
                (1..=2).contains(&args.len()) && ident(args[0].trim()) && style(args.get(1))
              }
              (_, Some(args), _) => {
                (2..=3).contains(&args.len())
                  && ident(args[0].trim())
                  && string(args[1].trim())
                  && style(args.get(2))
              }
              (.., Some(args)) => args
                .first()
                .and_then(|first| words(first).first().copied())
                .is_some_and(ident),
              _ => false,
            }
        };
        Some(match halves[..] {
          [one] if matches!(one.trim(), "none" | "normal") => true,
          [list, ref alt @ ..] if alt.len() <= 1 => {
            let parts = words(list);
            !parts.is_empty()
              && parts.iter().all(|part| {
                generated(part)
                  || matches!(
                    *part,
                    "open-quote" | "close-quote" | "no-open-quote" | "no-close-quote"
                  )
                  || is("<image>", part)
              })
              && alt.first().is_none_or(|alt| {
                let parts = words(alt);
                !parts.is_empty() && parts.iter().all(|part| generated(part))
              })
          }
          _ => false,
        })
      }
      _ => None,
    };
    if let Some(valid) = checked {
      return Some(valid);
    }
  }
  let grammar = grammar(name)?;
  // Like Chrome, a border, outline or column rule takes no negative width, and its width, style and color
  // each come once.
  if (matches!(name, "column-rule" | "outline" | "border")
    || name.starts_with("border-")
      && !name.contains("radius")
      && !name.contains("image")
      && !name.contains("spacing"))
    && (components(&lower, ' ').iter().any(|part| {
      part
        .strip_prefix('-')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
    }) || !lower.contains("var(") && {
      let mut parts = Vec::new();
      expand(name, &lower, &mut parts) && parts.is_empty()
    })
  {
    return Some(false);
  }
  if !lower.contains("var(") {
    // Like Chrome, `fr` can't be in math.
    let bytes = lower.as_bytes();
    if lower.contains("fr")
      && lower.contains('(')
      && ["calc(", "min(", "max(", "clamp("].iter().any(|function| {
        lower.match_indices(function).any(|(at, _)| {
          if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'-') {
            return false;
          }
          let mut depth = 0;
          let end = bytes[at..]
            .iter()
            .position(|&byte| {
              depth += i32::from(byte == b'(') - i32::from(byte == b')');
              byte == b')' && depth == 0
            })
            .map_or(lower.len(), |end| at + end);
          lower[at..end].match_indices("fr").any(|(fr, _)| {
            let fr = at + fr;
            bytes[fr - 1].is_ascii_digit()
              && !bytes.get(fr + 2).is_some_and(u8::is_ascii_alphanumeric)
          })
        })
      })
    {
      return Some(false);
    }
    // Like Chrome, each argument of a transform function has its own type.
    if name == "transform" {
      let units = Lengths::new(16., 100., 100.);
      for part in components(&lower, ' ') {
        let Some((function, args)) = part.strip_suffix(')').and_then(|part| part.split_once('('))
        else {
          continue;
        };
        let args = components(args, ',');
        let counts = match function {
          "matrix" => 6..=6,
          "matrix3d" => 16..=16,
          "rotate3d" => 4..=4,
          "translate3d" | "scale3d" => 3..=3,
          "translate" | "scale" | "skew" => 1..=2,
          _ => 1..=1,
        };
        if !counts.contains(&args.len()) {
          return Some(false);
        }
        for (index, arg) in args.into_iter().enumerate() {
          let Some((amount, kind)) = units.math(arg, 100., &[]) else {
            if arg.contains("env(") || function == "perspective" && arg == "none" {
              continue;
            }
            return Some(false);
          };
          let zero = kind == Kind::Number && amount == 0.;
          let valid = match function {
            "rotate3d" if index < 3 => kind == Kind::Number,
            "matrix" | "matrix3d" => kind == Kind::Number,
            _ if function.starts_with("scale") => kind == Kind::Number || arg.ends_with('%'),
            _ if function.starts_with("rotate") || function.starts_with("skew") => {
              kind == Kind::Angle || zero
            }
            _ if function.starts_with("translate") || function == "perspective" => {
              kind == Kind::Length || zero
            }
            _ => true,
          };
          if !valid {
            return Some(false);
          }
        }
      }
    }
    if name.ends_with("filter") && !lower.contains("env(") {
      for part in components(&lower, ' ') {
        let Some((function, args)) = part.strip_suffix(')').and_then(|part| part.split_once('('))
        else {
          continue;
        };
        let args = args.trim();
        let valid = match function {
          "url" => true,
          "drop-shadow" => {
            let mut parts = components(args, ' ');
            let length = |part: &&str| syntax_matches("<length>", part);
            // The color comes before or after the lengths.
            if parts.first().is_some_and(|part| !length(part)) {
              parts.rotate_left(1);
            }
            let lengths = parts.iter().take_while(|part| length(part)).count();
            (2..=3).contains(&lengths)
              && parts
                .get(2)
                .is_none_or(|blur| lengths == 2 || !blur.starts_with('-'))
              && match parts[lengths..] {
                [] => true,
                [color] => syntax_matches("<color>", color),
                _ => false,
              }
          }
          _ if args.is_empty() => true,
          "blur" => syntax_matches("<non-negative-length>", args),
          "hue-rotate" => args == "0" || syntax_matches("<angle>", args),
          _ => syntax_matches("<non-negative-number>|<non-negative-percentage>", args),
        };
        if !valid {
          return Some(false);
        }
      }
    }
  }
  Some(
    !value.is_empty()
            // Only these draw it.
            && (!lower.contains("cross-fade(") || matches!(name, "background" | "background-image"))
            // Like Chrome, only outlines take this color in author styles.
            && (name.starts_with("outline") || !lower.contains("-webkit-focus-ring-color"))
            && (lower.contains("var(")
                || matches!(
                    lower.as_str(),
                    "inherit" | "initial" | "unset" | "revert" | "revert-layer"
                )
                || syntax_matches(grammar, &lower)),
  )
}

// Readers parse `<integer>` and `<number>` values as plain numbers, so math in them folds when it is stored.
pub(crate) fn fold(name: &str, value: &str) -> Option<String> {
  if name.starts_with("position-") || name.starts_with("anchor-") {
    return anchor::specified(name, value);
  }
  if let Some(ordered) = ordered(name, value) {
    return ordered.filter(|_| !value.contains(['"', '\'']));
  }
  if name == "display" && (value.contains(' ') || value.eq_ignore_ascii_case("flow")) {
    return display(&value.to_ascii_lowercase()).map(str::to_owned);
  }
  if !value.ends_with(')') {
    return None;
  }
  let grammar = grammar(name)?;
  // Grid lines take `<integer>` among names and `span`, like Tailwind's `calc(2 * -1)`.
  let integer = grammar.contains("integer>")
    || name.starts_with("grid-") && (name.ends_with("-start") || name.ends_with("-end"));
  if !integer && !grammar.contains("number>") {
    return None;
  }
  // Like Chrome, a line height keeps the f32 range. Layout clamps it.
  let units = Lengths::new(16., 100., 100.);
  let (mut value, kind) = match name {
    "line-height" => units
      .math_unclamped(value, f32::NAN, &[])
      .map(|(value, kind)| (value.min(f64::from(f32::MAX)), kind))?,
    _ => units.math(value, f32::NAN, &[])?,
  };
  if grammar.contains("<non-negative-") {
    value = value.max(0.);
  }
  if name == "font-weight" {
    value = value.clamp(1., 1000.);
  }
  (kind == Kind::Number).then(|| {
    if integer {
      ((value + 0.5).floor() as i64).to_string()
    } else {
      (value as f32 + 0.).to_string()
    }
  })
}

// The shortest form of a `display` value with more keywords, like Chrome's computed value. `block ruby` is not
// supported.
fn display(value: &str) -> Option<&'static str> {
  let mut words = [""; 3];
  for word in value.split_ascii_whitespace() {
    let slot = match word {
      "block" | "inline" => 0,
      "flow" | "flow-root" | "flex" | "grid" | "table" | "ruby" => 1,
      "list-item" => 2,
      _ => return None,
    };
    if !words[slot].is_empty() {
      return None;
    }
    words[slot] = word;
  }
  Some(match words {
    ["block" | "", "flow" | "", "list-item"] => "list-item",
    ["inline", "flow" | "", "list-item"] => "inline list-item",
    ["block" | "", "flow-root", "list-item"] => "flow-root list-item",
    ["inline", "flow-root", "list-item"] => "inline flow-root list-item",
    ["inline", "flow" | "", ""] => "inline",
    ["block" | "", "flow" | "", ""] => "block",
    ["inline" | "", "ruby", ""] => "ruby",
    ["inline", "flow-root", ""] => "inline-block",
    ["inline", "flex", ""] => "inline-flex",
    ["inline", "grid", ""] => "inline-grid",
    ["inline", "table", ""] => "inline-table",
    ["block" | "", "flow-root", ""] => "flow-root",
    ["block" | "", "flex", ""] => "flex",
    ["block" | "", "grid", ""] => "grid",
    ["block" | "", "table", ""] => "table",
    _ => return None,
  })
}

const CURSORS: &str = "auto default none context-menu help pointer progress wait cell crosshair text vertical-text alias copy move no-drop not-allowed grab grabbing e-resize n-resize ne-resize nw-resize s-resize se-resize sw-resize w-resize ew-resize ns-resize nesw-resize nwse-resize col-resize row-resize all-scroll zoom-in zoom-out -webkit-grab -webkit-grabbing -webkit-zoom-in -webkit-zoom-out";

// Keep sorted.
const INITIAL: &[(&str, &str)] = &[
  ("-macos-glass", "none"),
  ("-macos-glass-interactive", "false"),
  ("-macos-glass-tint-color", "transparent"),
  ("-terminal-black", "auto"),
  ("-terminal-blue", "auto"),
  ("-terminal-bold-bright", "auto"),
  ("-terminal-bold-weight", "auto"),
  ("-terminal-bright-black", "auto"),
  ("-terminal-bright-blue", "auto"),
  ("-terminal-bright-cyan", "auto"),
  ("-terminal-bright-green", "auto"),
  ("-terminal-bright-magenta", "auto"),
  ("-terminal-bright-red", "auto"),
  ("-terminal-bright-white", "auto"),
  ("-terminal-bright-yellow", "auto"),
  ("-terminal-cursor-blink", "auto"),
  ("-terminal-cursor-inactive-style", "auto"),
  ("-terminal-cursor-style", "auto"),
  ("-terminal-cyan", "auto"),
  ("-terminal-green", "auto"),
  ("-terminal-magenta", "auto"),
  ("-terminal-minimum-contrast", "auto"),
  ("-terminal-red", "auto"),
  ("-terminal-white", "auto"),
  ("-terminal-yellow", "auto"),
  ("-webkit-box-align", "stretch"),
  ("-webkit-box-direction", "normal"),
  ("-webkit-box-flex", "0"),
  ("-webkit-box-ordinal-group", "1"),
  ("-webkit-box-orient", "horizontal"),
  ("-webkit-box-pack", "start"),
  ("-webkit-text-fill-color", "currentcolor"),
  ("-webkit-text-stroke-color", "currentcolor"),
  ("-webkit-text-stroke-width", "0px"),
  ("accent-color", "auto"),
  ("align-content", "normal"),
  ("align-items", "normal"),
  ("align-self", "auto"),
  ("anchor-name", "none"),
  ("anchor-scope", "none"),
  ("animation-delay", "0s"),
  ("animation-direction", "normal"),
  ("animation-duration", "0s"),
  ("animation-fill-mode", "none"),
  ("animation-iteration-count", "1"),
  ("animation-name", "none"),
  ("animation-play-state", "running"),
  ("animation-range-end", "normal"),
  ("animation-range-start", "normal"),
  ("animation-timeline", "auto"),
  ("animation-timing-function", "ease"),
  ("app-region", "none"),
  ("appearance", "none"),
  ("aspect-ratio", "auto"),
  ("backdrop-filter", "none"),
  ("backface-visibility", "visible"),
  ("background-attachment", "scroll"),
  ("background-blend-mode", "normal"),
  ("background-clip", "border-box"),
  ("background-color", "transparent"),
  ("background-image", "none"),
  ("background-origin", "padding-box"),
  ("background-position", "0% 0%"),
  ("background-position-x", "0%"),
  ("background-position-y", "0%"),
  ("background-repeat", "repeat"),
  ("background-size", "auto"),
  ("border-bottom-color", "currentcolor"),
  ("border-bottom-left-radius", "0px"),
  ("border-bottom-right-radius", "0px"),
  ("border-bottom-style", "none"),
  ("border-bottom-width", "3px"),
  ("border-collapse", "separate"),
  ("border-image-outset", "0"),
  ("border-image-repeat", "stretch"),
  ("border-image-slice", "100%"),
  ("border-image-source", "none"),
  ("border-image-width", "1"),
  ("border-left-color", "currentcolor"),
  ("border-left-style", "none"),
  ("border-left-width", "3px"),
  ("border-right-color", "currentcolor"),
  ("border-right-style", "none"),
  ("border-right-width", "3px"),
  ("border-spacing", "0px 0px"),
  ("border-top-color", "currentcolor"),
  ("border-top-left-radius", "0px"),
  ("border-top-right-radius", "0px"),
  ("border-top-style", "none"),
  ("border-top-width", "3px"),
  ("bottom", "auto"),
  ("box-shadow", "none"),
  ("box-sizing", "content-box"),
  ("break-after", "auto"),
  ("break-before", "auto"),
  ("break-inside", "auto"),
  ("caption-side", "top"),
  ("caret-animation", "auto"),
  ("caret-color", "auto"),
  ("caret-shape", "auto"),
  ("clear", "none"),
  ("clip-path", "none"),
  ("color", "canvastext"),
  ("color-interpolation-filters", "linearrgb"),
  ("color-scheme", "normal"),
  ("column-count", "auto"),
  ("column-gap", "normal"),
  ("column-rule-color", "currentcolor"),
  ("column-rule-style", "none"),
  ("column-rule-width", "3px"),
  ("column-width", "auto"),
  ("contain", "none"),
  ("contain-intrinsic-height", "none"),
  ("contain-intrinsic-width", "none"),
  ("container-name", "none"),
  ("container-type", "normal"),
  ("content", "normal"),
  ("content-visibility", "visible"),
  ("corner-bottom-left-shape", "round"),
  ("corner-bottom-right-shape", "round"),
  ("corner-top-left-shape", "round"),
  ("corner-top-right-shape", "round"),
  ("counter-increment", "none"),
  ("counter-reset", "none"),
  ("cursor", "auto"),
  ("cx", "0px"),
  ("cy", "0px"),
  ("direction", "ltr"),
  ("display", "inline"),
  ("empty-cells", "show"),
  ("field-sizing", "fixed"),
  ("fill", "black"),
  ("fill-opacity", "1"),
  ("filter", "none"),
  ("flex-basis", "auto"),
  ("flex-direction", "row"),
  ("flex-grow", "0"),
  ("flex-shrink", "1"),
  ("flex-wrap", "nowrap"),
  ("float", "none"),
  ("font-family", "system-ui"),
  ("font-palette", "normal"),
  ("font-size", "16px"),
  ("font-size-adjust", "none"),
  ("font-stretch", "100%"),
  ("font-style", "normal"),
  ("font-synthesis-small-caps", "auto"),
  ("font-synthesis-style", "auto"),
  ("font-synthesis-weight", "auto"),
  ("font-variant-alternates", "normal"),
  ("font-variant-caps", "normal"),
  ("font-variant-east-asian", "normal"),
  ("font-variant-ligatures", "normal"),
  ("font-variant-numeric", "normal"),
  ("font-variant-position", "normal"),
  ("font-weight", "400"),
  ("grid-auto-columns", "auto"),
  ("grid-auto-flow", "row"),
  ("grid-auto-rows", "auto"),
  ("grid-column-end", "auto"),
  ("grid-column-start", "auto"),
  ("grid-row-end", "auto"),
  ("grid-row-start", "auto"),
  ("grid-template-areas", "none"),
  ("grid-template-columns", "none"),
  ("grid-template-rows", "none"),
  ("height", "auto"),
  ("hyphenate-character", "auto"),
  ("hyphens", "manual"),
  ("image-rendering", "auto"),
  ("interpolate-size", "numeric-only"),
  ("isolation", "auto"),
  ("justify-content", "normal"),
  ("justify-items", "normal"),
  ("justify-self", "auto"),
  ("left", "auto"),
  ("letter-spacing", "normal"),
  ("line-height", "normal"),
  ("list-style-image", "none"),
  ("list-style-position", "outside"),
  ("list-style-type", "disc"),
  ("margin-bottom", "0px"),
  ("margin-left", "0px"),
  ("margin-right", "0px"),
  ("margin-top", "0px"),
  ("margin-trim", "none"),
  ("mask-clip", "border-box"),
  ("mask-composite", "add"),
  ("mask-image", "none"),
  ("mask-mode", "match-source"),
  ("mask-origin", "border-box"),
  ("mask-position", "0% 0%"),
  ("mask-repeat", "repeat"),
  ("mask-size", "auto"),
  ("mask-type", "luminance"),
  ("max-height", "none"),
  ("max-width", "none"),
  ("min-height", "auto"),
  ("min-width", "auto"),
  ("mix-blend-mode", "normal"),
  ("object-fit", "fill"),
  ("object-position", "50% 50%"),
  ("offset-anchor", "auto"),
  ("offset-distance", "0px"),
  ("offset-path", "none"),
  ("offset-position", "normal"),
  ("offset-rotate", "auto"),
  ("opacity", "1"),
  ("order", "0"),
  ("orphans", "2"),
  ("outline-color", "currentcolor"),
  ("outline-offset", "0px"),
  ("outline-style", "none"),
  ("outline-width", "3px"),
  ("overflow-clip-margin", "0px"),
  ("overflow-wrap", "normal"),
  ("overflow-x", "visible"),
  ("overflow-y", "visible"),
  ("overlay", "none"),
  ("overscroll-behavior-x", "auto"),
  ("overscroll-behavior-y", "auto"),
  ("padding-bottom", "0px"),
  ("padding-left", "0px"),
  ("padding-right", "0px"),
  ("padding-top", "0px"),
  ("page-break-after", "auto"),
  ("page-break-before", "auto"),
  ("page-break-inside", "auto"),
  ("perspective", "none"),
  ("perspective-origin", "50% 50%"),
  ("pointer-events", "auto"),
  ("position", "static"),
  ("position-anchor", "normal"),
  ("position-area", "none"),
  ("position-try-fallbacks", "none"),
  ("position-try-order", "normal"),
  ("position-visibility", "anchor-visible"),
  ("quotes", "auto"),
  ("r", "0px"),
  ("resize", "none"),
  ("right", "auto"),
  ("rotate", "none"),
  ("row-gap", "normal"),
  ("rx", "auto"),
  ("ry", "auto"),
  ("scale", "none"),
  ("scroll-behavior", "auto"),
  ("scroll-margin-bottom", "0px"),
  ("scroll-margin-left", "0px"),
  ("scroll-margin-right", "0px"),
  ("scroll-margin-top", "0px"),
  ("scroll-padding-bottom", "auto"),
  ("scroll-padding-left", "auto"),
  ("scroll-padding-right", "auto"),
  ("scroll-padding-top", "auto"),
  ("scroll-snap-align", "none"),
  ("scroll-snap-stop", "normal"),
  ("scroll-snap-type", "none"),
  ("scroll-timeline-axis", "block"),
  ("scroll-timeline-name", "none"),
  ("scrollbar-color", "auto"),
  ("scrollbar-gutter", "auto"),
  ("scrollbar-width", "auto"),
  ("shape-margin", "0px"),
  ("shape-outside", "none"),
  ("stroke", "none"),
  ("stroke-dasharray", "none"),
  ("stroke-dashoffset", "0px"),
  ("stroke-width", "1px"),
  ("tab-size", "8"),
  ("table-layout", "auto"),
  ("text-align", "start"),
  ("text-box", "normal"),
  ("text-box-edge", "auto"),
  ("text-box-trim", "none"),
  ("text-decoration-color", "currentcolor"),
  ("text-decoration-line", "none"),
  ("text-decoration-skip-ink", "auto"),
  ("text-decoration-style", "solid"),
  ("text-decoration-thickness", "auto"),
  ("text-emphasis-color", "currentcolor"),
  ("text-emphasis-position", "over"),
  ("text-emphasis-style", "none"),
  ("text-indent", "0px"),
  ("text-overflow", "clip"),
  ("text-rendering", "auto"),
  ("text-shadow", "none"),
  ("text-size-adjust", "auto"),
  ("text-transform", "none"),
  ("text-underline-offset", "auto"),
  ("text-underline-position", "auto"),
  ("text-wrap", "wrap"),
  ("text-wrap-mode", "wrap"),
  ("text-wrap-style", "auto"),
  ("timeline-scope", "none"),
  ("top", "auto"),
  ("touch-action", "auto"),
  ("transform", "none"),
  ("transform-origin", "50% 50%"),
  ("transform-style", "flat"),
  ("transition-behavior", "normal"),
  ("transition-delay", "0s"),
  ("transition-duration", "0s"),
  ("transition-property", "all"),
  ("transition-timing-function", "ease"),
  ("translate", "none"),
  ("unicode-bidi", "normal"),
  ("user-select", "auto"),
  ("vertical-align", "baseline"),
  ("view-timeline-axis", "block"),
  ("view-timeline-inset", "auto"),
  ("view-timeline-name", "none"),
  ("view-transition-class", "none"),
  ("view-transition-name", "none"),
  ("visibility", "visible"),
  ("white-space", "normal"),
  ("white-space-collapse", "collapse"),
  ("widows", "2"),
  ("width", "auto"),
  ("will-change", "auto"),
  ("word-break", "normal"),
  ("word-spacing", "0px"),
  ("writing-mode", "horizontal-tb"),
  ("x", "0px"),
  ("y", "0px"),
  ("z-index", "auto"),
  ("zoom", "1"),
];

pub(crate) const SHORTHANDS: &[(&str, &[&str])] = &[
  (
    "text-emphasis",
    &["text-emphasis-style", "text-emphasis-color"],
  ),
  (
    "-webkit-text-stroke",
    &["-webkit-text-stroke-width", "-webkit-text-stroke-color"],
  ),
  (
    "scroll-margin",
    &[
      "scroll-margin-top",
      "scroll-margin-right",
      "scroll-margin-bottom",
      "scroll-margin-left",
    ],
  ),
  (
    "scroll-padding",
    &[
      "scroll-padding-top",
      "scroll-padding-right",
      "scroll-padding-bottom",
      "scroll-padding-left",
    ],
  ),
  (
    "column-rule",
    &[
      "column-rule-width",
      "column-rule-style",
      "column-rule-color",
    ],
  ),
  (
    "corner-shape",
    &[
      "corner-top-left-shape",
      "corner-top-right-shape",
      "corner-bottom-right-shape",
      "corner-bottom-left-shape",
    ],
  ),
  (
    "corner-top-shape",
    &["corner-top-left-shape", "corner-top-right-shape"],
  ),
  (
    "corner-right-shape",
    &["corner-top-right-shape", "corner-bottom-right-shape"],
  ),
  (
    "corner-bottom-shape",
    &["corner-bottom-left-shape", "corner-bottom-right-shape"],
  ),
  (
    "corner-left-shape",
    &["corner-top-left-shape", "corner-bottom-left-shape"],
  ),
  (
    "border-color",
    &[
      "border-top-color",
      "border-right-color",
      "border-bottom-color",
      "border-left-color",
    ],
  ),
  (
    "border-style",
    &[
      "border-top-style",
      "border-right-style",
      "border-bottom-style",
      "border-left-style",
    ],
  ),
  (
    "border-width",
    &[
      "border-top-width",
      "border-right-width",
      "border-bottom-width",
      "border-left-width",
    ],
  ),
  ("inset", &["top", "right", "bottom", "left"]),
  (
    "margin",
    &["margin-top", "margin-right", "margin-bottom", "margin-left"],
  ),
  (
    "padding",
    &[
      "padding-top",
      "padding-right",
      "padding-bottom",
      "padding-left",
    ],
  ),
  ("flex", &["flex-grow", "flex-shrink", "flex-basis"]),
  ("gap", &["row-gap", "column-gap"]),
  (
    "contain-intrinsic-size",
    &["contain-intrinsic-width", "contain-intrinsic-height"],
  ),
  ("overflow", &["overflow-x", "overflow-y"]),
  (
    "overscroll-behavior",
    &["overscroll-behavior-x", "overscroll-behavior-y"],
  ),
  ("place-content", &["align-content", "justify-content"]),
  ("place-items", &["align-items", "justify-items"]),
  ("place-self", &["align-self", "justify-self"]),
  (
    "position-try",
    &["position-try-order", "position-try-fallbacks"],
  ),
  (
    "border-top",
    &["border-top-width", "border-top-style", "border-top-color"],
  ),
  (
    "border-right",
    &[
      "border-right-width",
      "border-right-style",
      "border-right-color",
    ],
  ),
  (
    "border-bottom",
    &[
      "border-bottom-width",
      "border-bottom-style",
      "border-bottom-color",
    ],
  ),
  (
    "border-left",
    &[
      "border-left-width",
      "border-left-style",
      "border-left-color",
    ],
  ),
  (
    "list-style",
    &["list-style-position", "list-style-image", "list-style-type"],
  ),
];

pub(crate) fn computed_names() -> impl Iterator<Item = &'static str> {
  INITIAL.iter().map(|(name, _)| *name)
}

pub(crate) fn syntax_matches(syntax: &str, value: &str) -> bool {
  matches(syntax, value, false)
}

// The idents of a registered syntax are case-sensitive, as in Chrome.
pub(crate) fn registered_matches(syntax: &str, value: &str) -> bool {
  matches(syntax, value, true)
}

fn matches(syntax: &str, value: &str, exact: bool) -> bool {
  let units = Lengths::new(16., 100., 100.);
  let syntax = syntax.trim();
  let mut rest = syntax;
  let mut alternatives = Vec::new();
  while !rest.is_empty() {
    let end = if rest.starts_with('[') {
      rest.find(']').map_or(rest.len(), |end| end + 1)
    } else {
      rest.find('|').unwrap_or(rest.len())
    };
    let end = end
      + match rest.as_bytes()[end..].first() {
        Some(b'+' | b'#') => 1,
        Some(b'{') => rest[end..].find('}').map_or(0, |close| close + 1),
        _ => 0,
      };
    alternatives.push(rest[..end].trim());
    rest = rest[end..]
      .trim_start()
      .trim_start_matches('|')
      .trim_start();
  }
  alternatives.into_iter().any(|alternative| {
        if !alternative.starts_with(['<', '[', '*']) && !alternative.ends_with(['(', '+', '#', '}'])
        {
            return (value.split_ascii_whitespace())
                .map(|word| match exact {
                    true => word.to_owned(),
                    false => word.to_ascii_lowercase(),
                })
                .eq(alternative.split(' ').map(str::to_owned));
        }
        let mut range = 1..=usize::MAX;
        let (kinds, separator) = match alternative.strip_suffix(['+', '#']) {
            Some(kind) => (
                kind,
                Some(if alternative.ends_with('#') { ',' } else { ' ' }),
            ),
            None => match alternative
                .strip_suffix('}')
                .and_then(|rest| rest.rsplit_once('{'))
                .and_then(|(kind, count)| {
                    let (min, max) = count.split_once(',')?;
                    Some((kind, min.trim().parse().ok()?..=max.trim().parse().ok()?))
                }) {
                Some((kind, counts)) => {
                    range = counts;
                    (kind, Some(' '))
                }
                None => (alternative, None),
            },
        };
        let kinds = kinds.trim_start_matches('[').trim_end_matches(']');
        let one = |value: &str| {
            kinds.split('|').any(|kind| {
                let (kind, value) = (kind.trim(), value.trim());
                if !kind.starts_with('<') && !kind.ends_with('(') && kind != "*" {
                    return value == kind || !exact && value.eq_ignore_ascii_case(kind);
                }
                let (kind, sign) = match kind {
                    "<non-negative-length>" => ("<length>", true),
                    "<non-negative-length-percentage>" => ("<length-percentage>", true),
                    "<non-negative-number>" => ("<number>", true),
                    "<non-negative-percentage>" => ("<percentage>", true),
                    kind => (kind, false),
                };
                if sign && value.starts_with('-') {
                    return false;
                }
                let function = || {
                    ["calc(", "min(", "max(", "clamp("]
                        .iter()
                        .any(|function| value.starts_with(function))
                };
                let math = || units.math(value, f32::NAN, &[]);
                // Math in an `<integer>` rounds. A number token with `.` or an exponent is not an integer.
                let number = |integer: bool| {
                    math().is_some_and(|(n, kind)| {
                        kind == Kind::Number
                            && (!integer
                                || function()
                                || n.fract() == 0. && !value.contains(['.', 'e', 'E']))
                    })
                };
                // Math with only a number, like `calc(0)`, is no length.
                let typed = || {
                    !function()
                        || units
                            .math(value, 100., &[])
                            .is_some_and(|(_, kind)| kind == Kind::Length)
                };
                match kind {
                    "<length>" => units.resolve(value, f32::NAN).is_some() && typed(),
                    "<percentage>" => {
                        value.contains('%')
                            && units
                                .math(value, 100., &[])
                                .is_some_and(|(_, kind)| kind == Kind::Length)
                            && units.math(value, 0., &[]) == Some((0., Kind::Length))
                    }
                    "<length-percentage>" => units.resolve(value, 100.).is_some() && typed(),
                    "<number>" => number(false),
                    "<integer>" => number(true),
                    "<angle>" => math().is_some_and(|(_, kind)| kind == Kind::Angle),
                    "<time>" => math().is_some_and(|(_, kind)| kind == Kind::Time),
                    "<color>" => {
                        value.eq_ignore_ascii_case("currentcolor")
                            || color(value).is_some()
                            || (value.contains("(from ")
                                || value.contains("contrast-color(")
                                || value.starts_with("color-mix("))
                                && color(
                                    &value.to_ascii_lowercase().replace("currentcolor", "black"),
                                )
                                .is_some()
                            || value.starts_with("light-dark(") && value.ends_with(')')
                            || (value.starts_with("contrast-color(") || value.starts_with("color-mix("))
                                && value.contains("light-dark(")
                    }
                    "<custom-ident>" => {
                        let name = value.strip_prefix('-').unwrap_or(value);
                        name.starts_with(|c: char| !c.is_ascii_digit())
                            && name.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') || b >= 0x80
                            })
                    }
                    "<image>" | "<url>" => {
                        if let Some(valid) = super::image::valid(value) {
                            return valid;
                        }
                        value.starts_with("url(")
                            || !value.starts_with("cross-fade(")
                                && value.contains("gradient(")
                                && value.split_once('(').is_some_and(|(_, inner)| {
                                    inner.trim_end_matches(')').trim() != ""
                                })
                    }
                    "<transform-function>" | "<transform-list>" => {
                        let parts = components(value, ' ');
                        if kind == "<transform-list>" && value == "none" {
                            return true;
                        }
                        (parts.len() == 1 || kind == "<transform-list>" && !parts.is_empty())
                            && value.contains('(')
                            && supports("transform", value) == Some(true)
                    }
                    "<resolution>" => super::image::resolution(value).is_some(),
                    "<string>" => value.starts_with(['"', '\'']),
                    "<size>" => syntax_matches("min-content|max-content|fit-content|stretch|<calc-size>|-webkit-fill-available|-webkit-min-content|-webkit-max-content|-webkit-fit-content", value),
                    "<calc-size>" => calc_size(value).is_some_and(|(basis, size)| {
                        let sized = |part: &str| part.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(|word| word.eq_ignore_ascii_case("size"));
                        ((basis.eq_ignore_ascii_case("any") && !sized(size))
                            || syntax_matches("auto|<length-percentage>|min-content|max-content|fit-content|stretch|<calc-size>", basis))
                            && syntax_matches("<length-percentage>", &format!("calc({})", with_size(size, "(1px)")))
                    }),
                    // A place, which can have an overflow position before it.
                    "<place>" | "<place-self>" | "<place-side>" | "<place-anchor>" => {
                        let lower = value.to_ascii_lowercase();
                        let mut words = lower.split_ascii_whitespace().peekable();
                        words.next_if(|word| matches!(*word, "safe" | "unsafe"));
                        let places: &[&str] = match kind {
                            "<place>" => &["center", "start", "end", "flex-start", "flex-end"],
                            "<place-self>" => &["self-start", "self-end"],
                            "<place-side>" => &["left", "right"],
                            _ => &["anchor-center"],
                        };
                        words.next().is_some_and(|word| places.contains(&word))
                            && words.next().is_none()
                    }
                    "<shape-outside>" => shape_outside(value).is_some(),
                    "<easing-function>" => Easing::parse(value).is_some(),
                    "<corner-shape>" => corner_shape(value).is_some(),
                    "*" => !value.is_empty(),
                    _ if kind.ends_with('(') => {
                        value.len() > kind.len()
                            && value.as_bytes()[..kind.len()].eq_ignore_ascii_case(kind.as_bytes())
                            && value.ends_with(')')
                    }
                    _ => value.eq_ignore_ascii_case(kind),
                }
            })
        };
        match separator {
            Some(separator) => {
                let parts = components(value, separator);
                range.contains(&parts.len()) && parts.into_iter().all(one)
            }
            None => one(value),
        }
    })
}

// Whether `@property` and `CSS.registerProperty()` take a syntax. The other names of `syntax_matches` are internal.
pub(crate) fn registrable(syntax: &str) -> bool {
  syntax.trim() == "*"
    || syntax.split('|').all(|part| {
      let part = part.trim();
      let name = part.strip_suffix(['+', '#']).unwrap_or(part);
      let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
      match name
        .strip_prefix('<')
        .and_then(|name| name.strip_suffix('>'))
      {
        Some("transform-list") => name == part,
        Some(name) => "length number percentage length-percentage color image url integer \
                     angle time resolution transform-function custom-ident string"
          .split(' ')
          .any(|kind| kind == name),
        None => {
          let rest = name.strip_prefix('-').unwrap_or(name);
          rest.starts_with(|c: char| word(c) && !c.is_ascii_digit())
            && name.chars().all(word)
            && !"initial inherit unset revert revert-layer default"
              .split(' ')
              .any(|keyword| name.eq_ignore_ascii_case(keyword))
        }
      }
    })
}

// The type of a registered syntax that takes the value: the first that matches.
pub(crate) fn matched<'a>(syntax: &'a str, value: &str) -> &'a str {
  match syntax.contains('|') {
    true => (syntax.split('|'))
      .find(|kind| registered_matches(kind, value))
      .unwrap_or(syntax),
    false => syntax,
  }
}

// The computed value of a registered custom property, with the lengths of an element when they are known. Without
// them, relative lengths like `2em` stay as written, and false means that the value depends on the element.
pub(crate) fn computed(syntax: &str, value: &str, element: Option<&Lengths>) -> (String, bool) {
  let syntax = matched(syntax, value);
  let mut unknown = Lengths::new(f32::NAN, f32::NAN, f32::NAN);
  unknown.root = unknown.font;
  let units = element.unwrap_or(&unknown);
  let has = |kind: &str| syntax.contains(kind);
  let mut independent = true;
  let (separator, joint) = if has("#") { (',', ", ") } else { (' ', " ") };
  let mut one = |part: &str| match units.math(part, f32::NAN, &[]) {
    Some((n, Kind::Length)) if has("<length") || has("<transform") => {
      format!("{}px", number(n))
    }
    Some((n, Kind::Number)) if has("<number>") || has("<transform") => number(n),
    Some((n, Kind::Number)) if has("<integer>") => number(n.round()),
    Some((n, Kind::Number)) if n == 0. && has("<length") => "0px".into(),
    Some((n, Kind::Angle)) if has("<angle>") || has("<transform") => {
      format!("{}deg", number(n))
    }
    Some((n, Kind::Time)) if has("<time>") => format!("{}s", number(n)),
    Some(_) => part.to_owned(),
    None => match part.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
      Some(percent) => format!("{}%", number(percent)),
      None => match percent_sum(part, units) {
        Some(sum) => percent_text(sum),
        None => {
          independent &= units.math(part, 100., &[]).is_some()
            || Lengths::new(16., 100., 100.)
              .math(part, 100., &[])
              .is_none();
          part.to_owned()
        }
      },
    },
  };
  let parts: Vec<String> = components(value, separator)
    .into_iter()
    .map(|part| {
      let part = part.trim();
      // System colors depend on the color scheme of the element.
      if has("<color>")
        && super::color::system(part, false).is_none()
        && let Some(color) = super::color::serialize(part)
      {
        return color;
      }
      if has("<resolution>")
        && let Some(resolution) = super::image::resolution(part)
      {
        return format!("{}dppx", number(resolution));
      }
      if has("<transform")
        && let Some((name, args)) = part.strip_suffix(')').and_then(|part| part.split_once('('))
      {
        let args: Vec<String> = components(args, ',').into_iter().map(&mut one).collect();
        return format!("{name}({})", args.join(", "));
      }
      one(part)
    })
    .collect();
  (parts.join(joint), independent)
}
