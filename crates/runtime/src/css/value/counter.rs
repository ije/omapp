use crate::css::{properties::Prop, properties::Style, value::tokens::components};

pub(crate) fn counter_text(kind: &str, number: i64) -> String {
  match kind {
    "none" => String::new(),
    "disc" => "•".into(),
    "circle" => "◦".into(),
    "square" => "▪".into(),
    "disclosure-closed" => "▸".into(),
    "disclosure-open" => "▾".into(),
    "decimal-leading-zero" => format!("{number:02}"),
    "lower-alpha" | "lower-latin" | "upper-alpha" | "upper-latin" if number > 0 => {
      let mut letters = Vec::new();
      let mut rest = number;
      while rest > 0 {
        rest -= 1;
        letters.push((b'a' + (rest % 26) as u8) as char);
        rest /= 26;
      }
      let letters: String = letters.into_iter().rev().collect();
      if kind.starts_with("upper") {
        letters.to_ascii_uppercase()
      } else {
        letters
      }
    }
    "lower-roman" | "upper-roman" if (1..4000).contains(&number) => {
      let mut rest = number;
      let mut roman = String::new();
      for (value, digits) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
      ] {
        while rest >= value {
          roman.push_str(digits);
          rest -= value;
        }
      }
      if kind == "upper-roman" {
        roman.to_ascii_uppercase()
      } else {
        roman
      }
    }
    "lower-greek" | "hiragana" | "katakana" if number > 0 => {
      let digits: Vec<char> = match kind {
                "lower-greek" => "αβγδεζηθικλμνξοπρστυφχψω",
                "hiragana" => "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
                _ => "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
            }
            .chars()
            .collect();
      let mut letters = Vec::new();
      let mut rest = number;
      while rest > 0 {
        rest -= 1;
        letters.push(digits[(rest % digits.len() as i64) as usize]);
        rest /= digits.len() as i64;
      }
      letters.into_iter().rev().collect()
    }
    "cjk-decimal" if number >= 0 => number
      .to_string()
      .chars()
      .map(|digit| {
        "〇一二三四五六七八九"
          .chars()
          .nth(digit as usize - '0' as usize)
          .unwrap_or(digit)
      })
      .collect(),
    "cjk-ideographic" | "trad-chinese-informal" | "simp-chinese-informal"
      if (0..10000).contains(&number) =>
    {
      let digits: Vec<char> = "零一二三四五六七八九".chars().collect();
      let mut text = String::new();
      let mut zero = false;
      for (unit, name) in [(1000, "千"), (100, "百"), (10, "十"), (1, "")] {
        let digit = (number / unit % 10) as usize;
        if digit == 0 {
          zero = !text.is_empty();
          continue;
        }
        if std::mem::take(&mut zero) {
          text.push('零');
        }
        if !(unit == 10 && digit == 1 && number < 20) {
          text.push(digits[digit]);
        }
        text.push_str(name);
      }
      if text.is_empty() {
        text.push('零');
      }
      text
    }
    "armenian" | "upper-armenian" | "lower-armenian" | "georgian" | "hebrew"
      if (1..10000).contains(&number) =>
    {
      let symbols: &[(i64, &str)] = match kind {
        "georgian" => &[
          (9000, "ჰ"),
          (8000, "ჯ"),
          (7000, "ჴ"),
          (6000, "ხ"),
          (5000, "ჭ"),
          (4000, "წ"),
          (3000, "ძ"),
          (2000, "ც"),
          (1000, "ჩ"),
          (900, "შ"),
          (800, "ყ"),
          (700, "ღ"),
          (600, "ქ"),
          (500, "ფ"),
          (400, "ჳ"),
          (300, "ტ"),
          (200, "ს"),
          (100, "რ"),
          (90, "ჟ"),
          (80, "პ"),
          (70, "ო"),
          (60, "ჲ"),
          (50, "ნ"),
          (40, "მ"),
          (30, "ლ"),
          (20, "კ"),
          (10, "ი"),
          (9, "თ"),
          (8, "ჱ"),
          (7, "ზ"),
          (6, "ვ"),
          (5, "ე"),
          (4, "დ"),
          (3, "გ"),
          (2, "ბ"),
          (1, "ა"),
        ],
        "hebrew" => &[
          (400, "ת"),
          (300, "ש"),
          (200, "ר"),
          (100, "ק"),
          (90, "צ"),
          (80, "פ"),
          (70, "ע"),
          (60, "ס"),
          (50, "נ"),
          (40, "מ"),
          (30, "ל"),
          (20, "כ"),
          (19, "יט"),
          (18, "יח"),
          (17, "יז"),
          (16, "טז"),
          (15, "טו"),
          (10, "י"),
          (9, "ט"),
          (8, "ח"),
          (7, "ז"),
          (6, "ו"),
          (5, "ה"),
          (4, "ד"),
          (3, "ג"),
          (2, "ב"),
          (1, "א"),
        ],
        _ => &[
          (9000, "Ք"),
          (8000, "Փ"),
          (7000, "Ւ"),
          (6000, "Ց"),
          (5000, "Ր"),
          (4000, "Տ"),
          (3000, "Վ"),
          (2000, "Ս"),
          (1000, "Ռ"),
          (900, "Ջ"),
          (800, "Պ"),
          (700, "Չ"),
          (600, "Ո"),
          (500, "Շ"),
          (400, "Ն"),
          (300, "Յ"),
          (200, "Մ"),
          (100, "Ճ"),
          (90, "Ղ"),
          (80, "Ձ"),
          (70, "Հ"),
          (60, "Կ"),
          (50, "Ծ"),
          (40, "Խ"),
          (30, "Լ"),
          (20, "Ի"),
          (10, "Ժ"),
          (9, "Թ"),
          (8, "Ը"),
          (7, "Է"),
          (6, "Զ"),
          (5, "Ե"),
          (4, "Դ"),
          (3, "Գ"),
          (2, "Բ"),
          (1, "Ա"),
        ],
      };
      let mut rest = number;
      let mut text = String::new();
      for &(value, symbol) in symbols {
        while rest >= value {
          text.push_str(symbol);
          rest -= value;
        }
      }
      if kind == "lower-armenian" {
        text.to_lowercase()
      } else {
        text
      }
    }
    _ => number.to_string(),
  }
}

// The descriptors of each `@counter-style` rule, by name.
pub(crate) type CounterStyles = rustc_hash::FxHashMap<String, Style>;

// The texts of a list of symbols: strings and names.
fn symbols(value: &str) -> Vec<String> {
  components(value, ' ')
    .into_iter()
    .map(|part| match cssparser::Parser::new(part).expect_string() {
      Ok(text) => text.to_string(),
      Err(_) => part.to_owned(),
    })
    .collect()
}

/// The text of `number` in counter style `kind`, and for a style of `@counter-style` the prefix and suffix of its
/// marker.
pub(crate) fn counter(
  styles: &CounterStyles,
  kind: &str,
  number: i64,
) -> (String, Option<[String; 2]>) {
  let custom = styles.contains_key(kind);
  let mut kind = kind;
  let suffix = |base: &str| match base {
    "cjk-decimal"
    | "cjk-ideographic"
    | "trad-chinese-informal"
    | "simp-chinese-informal"
    | "hiragana"
    | "katakana" => "、",
    _ => ". ",
  };
  // Fallbacks can make a loop, so they stop after some steps.
  for _ in 0..8 {
    if !styles.contains_key(kind) {
      break;
    }
    // The style and the styles that it extends, which give the descriptors that it doesn't set.
    let (mut chain, mut system, mut base) = (vec![kind], "symbolic", None);
    while let Some(value) = styles[chain[chain.len() - 1]].get(Prop::new("system")) {
      match value.strip_prefix("extends ").map(str::trim) {
        Some(next) if chain.len() < 8 && !chain.contains(&next) && styles.contains_key(next) => {
          chain.push(next)
        }
        Some(next) => {
          base = Some(next);
          break;
        }
        None => {
          system = value;
          break;
        }
      }
    }
    let get = |key: &str| {
      chain
        .iter()
        .find_map(|name| styles[*name].get(Prop::new(key)))
    };
    let list = symbols(get("symbols").unwrap_or_default());
    let count = list.len() as i64;
    let (system, first) = match system.split_once(' ') {
      Some(("fixed", first)) => ("fixed", first.trim().parse().unwrap_or(1)),
      _ => (system, 1),
    };
    let signed =
      base.is_none() && matches!(system, "symbolic" | "alphabetic" | "numeric" | "additive");
    let value = if signed {
      number.saturating_abs()
    } else {
      number
    };
    let low = match system {
      _ if base.is_some() => i64::MIN,
      "alphabetic" | "symbolic" => 1,
      "additive" => 0,
      _ => i64::MIN,
    };
    let bound = |text: &str| match text.trim() {
      "infinite" => None,
      text => text.parse::<i64>().ok(),
    };
    let ranged = match get("range") {
      None | Some("auto") => number >= low,
      Some(ranges) => components(ranges, ',').into_iter().any(|range| {
        let parts = components(range, ' ');
        parts.len() == 2
          && bound(parts[0]).is_none_or(|low| number >= low)
          && bound(parts[1]).is_none_or(|high| number <= high)
      }),
    };
    let text = match system {
      _ if !ranged => None,
      _ if base.is_some() => base.map(|base| counter_text(base, number)),
      "cyclic" if count > 0 => {
        Some(list[(i128::from(value) - 1).rem_euclid(i128::from(count)) as usize].clone())
      }
      "fixed" => (value.checked_sub(first))
        .filter(|at| (0..count).contains(at))
        .map(|at| list[at as usize].clone()),
      // A long repeat stops at a limit, like in browsers.
      "symbolic" if count > 0 && value >= 1 && (value - 1) / count < 64 => {
        Some(list[((value - 1) % count) as usize].repeat(((value - 1) / count + 1) as usize))
      }
      "alphabetic" if count > 1 && value >= 1 => {
        let (mut parts, mut rest) = (Vec::new(), value);
        while rest > 0 {
          rest -= 1;
          parts.push(list[(rest % count) as usize].as_str());
          rest /= count;
        }
        Some(parts.into_iter().rev().collect())
      }
      "numeric" if count > 1 => {
        let (mut parts, mut rest) = (vec![list[(value % count) as usize].as_str()], value / count);
        while rest > 0 {
          parts.push(list[(rest % count) as usize].as_str());
          rest /= count;
        }
        Some(parts.into_iter().rev().collect())
      }
      "additive" => {
        let weights: Vec<(i64, String)> =
          components(get("additive-symbols").unwrap_or_default(), ',')
            .into_iter()
            .filter_map(|item| {
              let parts = components(item, ' ');
              let at = parts.iter().position(|part| part.parse::<i64>().is_ok())?;
              let symbol = parts.get(1 - at.min(1)).filter(|_| parts.len() == 2)?;
              Some((parts[at].parse().ok()?, symbols(symbol).concat()))
            })
            .collect();
        match weights.iter().find(|(weight, _)| *weight == 0) {
          _ if weights.is_empty() => None,
          Some((_, zero)) if value == 0 => Some(zero.clone()),
          _ => {
            let (mut text, mut rest) = (String::new(), value);
            for (weight, symbol) in weights.iter().filter(|(weight, _)| *weight > 0) {
              let times = rest / weight;
              if times > 0 && text.len() + symbol.len() * times as usize <= 4096 {
                text.push_str(&symbol.repeat(times as usize));
                rest -= weight * times;
              }
            }
            (rest == 0 && value != 0).then_some(text)
          }
        }
      }
      _ => None,
    };
    let Some(mut text) = text else {
      kind = get("fallback").unwrap_or("decimal");
      continue;
    };
    let negative = symbols(get("negative").unwrap_or("\"-\""));
    let sign = signed && number < 0;
    if let Some(pad) = get("pad") {
      let parts = components(pad, ' ');
      let at = parts.iter().position(|part| part.parse::<usize>().is_ok());
      if let (Some(at), 2) = (at, parts.len()) {
        let width = parts[at].parse::<usize>().unwrap_or(0).min(64);
        let signs = if sign {
          negative.concat().chars().count()
        } else {
          0
        };
        let length = text.chars().count() + signs;
        if length < width {
          text.insert_str(0, &symbols(parts[1 - at]).concat().repeat(width - length));
        }
      }
    }
    if sign {
      text = format!(
        "{}{text}{}",
        negative.first().map_or("", String::as_str),
        negative.get(1).map_or("", String::as_str)
      );
    }
    let default = suffix(base.unwrap_or_default());
    let affix = |key: &str, default: &str| {
      get(key).map_or_else(|| default.to_owned(), |value| symbols(value).concat())
    };
    return (text, Some([affix("prefix", ""), affix("suffix", default)]));
  }
  // A fallback to a built-in style takes its marker text too.
  let kind = if styles.contains_key(kind) {
    "decimal"
  } else {
    kind
  };
  let affixes = custom.then(|| [String::new(), suffix(kind).to_owned()]);
  (counter_text(kind, number), affixes)
}

#[test]
fn counters_name_zero_and_disclosure_like_chrome() {
  for (kind, number, text) in [
    ("cjk-ideographic", 0, "零"),
    ("trad-chinese-informal", 0, "零"),
    ("simp-chinese-informal", 0, "零"),
    ("disclosure-closed", 3, "▸"),
    ("disclosure-open", 3, "▾"),
  ] {
    assert_eq!(counter_text(kind, number), text, "{kind} {number}");
  }
}

#[test]
fn counter_styles_follow_their_system_and_descriptors() {
  let sheet = crate::css::sheet::Stylesheet::parse(
    "@counter-style thumbs { system: cyclic; symbols: '👍' x; suffix: ' ' }
     @counter-style fix { system: fixed 2; symbols: a b c }
     @counter-style marks { system: symbolic; symbols: '*' '†' }
     @counter-style ab { system: alphabetic; symbols: a b }
     @counter-style bits { system: numeric; symbols: '0' '1'; negative: '(' ')' }
     @counter-style roman { system: additive; additive-symbols: 10 X, 5 V, 4 IV, 1 I; fallback: upper-alpha }
     @counter-style low { system: extends decimal; range: 1 3; prefix: '#'; suffix: ') ' }
     @counter-style padded { system: extends bits; pad: 4 '0' }
     @counter-style loop { system: fixed; symbols: a; fallback: loop2 } @counter-style loop2 { system: fixed; symbols: b; fallback: loop }
     @counter-style decimal { system: cyclic; symbols: x }",
  );
  let styles: CounterStyles = sheet
    .0
    .iter()
    .filter_map(|rule| match &**rule {
      crate::css::sheet::Rule::CounterStyle(name, values) => Some((name.clone(), values.resolve())),
      _ => None,
    })
    .collect();
  let text = |kind: &str, number: i64| counter(&styles, kind, number).0;
  assert_eq!(text("thumbs", 1), "👍");
  assert_eq!(text("thumbs", 4), "x");
  assert_eq!(
    counter(&styles, "thumbs", 1).1,
    Some(["".into(), " ".into()])
  );
  assert_eq!([2, 4, 5].map(|number| text("fix", number)), ["a", "c", "5"]);
  assert_eq!(
    [1, 2, 3, 4].map(|number| text("marks", number)),
    ["*", "†", "**", "††"]
  );
  assert_eq!(
    [1, 2, 3, 4, 0].map(|number| text("ab", number)),
    ["a", "b", "aa", "ab", "0"]
  );
  assert_eq!(
    [5, 0, -5].map(|number| text("bits", number)),
    ["101", "0", "(101)"]
  );
  assert_eq!([14, 0].map(|number| text("roman", number)), ["XIV", "0"]);
  assert_eq!(text("roman", -1), "-1");
  assert_eq!(
    counter(&styles, "low", 3),
    ("3".into(), Some(["#".into(), ") ".into()]))
  );
  assert_eq!(
    counter(&styles, "low", 4),
    ("4".into(), Some(["".into(), ". ".into()]))
  );
  assert_eq!(
    [5, -1].map(|number| text("padded", number)),
    ["0101", "(01)"]
  );
  assert_eq!(text("loop", 3), "3");
  // `decimal` can't be defined again.
  assert_eq!(text("decimal", 3), "3");
  assert_eq!(counter(&styles, "lower-roman", 3), ("iii".into(), None));
}
