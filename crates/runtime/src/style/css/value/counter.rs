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
    "lower-greek" | "hiragana" | "katakana" | "hiragana-iroha" | "katakana-iroha"
    | "ethiopic-halehame"
      if number > 0 =>
    {
      let digits: Vec<char> = match kind {
        "lower-greek" => "αβγδεζηθικλμνξοπρστυφχψω",
        "hiragana" => "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
        "katakana" => "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
        "hiragana-iroha" => "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす",
        "katakana-iroha" => "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス",
        _ => "ሀለሐመሠረሰቀበተኀነአከወዐዘየደገጠጰጸፀፈፐ",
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
    _ if cjk(kind, number).is_some() => cjk(kind, number).unwrap_or_default(),
    "cjk-earthly-branch" if (1..=12).contains(&number) => "子丑寅卯辰巳午未申酉戌亥"
      .chars()
      .nth(number as usize - 1)
      .unwrap_or_default()
      .into(),
    "cjk-heavenly-stem" if (1..=10).contains(&number) => "甲乙丙丁戊己庚辛壬癸"
      .chars()
      .nth(number as usize - 1)
      .unwrap_or_default()
      .into(),
    "cjk-earthly-branch" | "cjk-heavenly-stem" => counter_text("cjk-decimal", number),
    "ethiopic-numeric" if number == 1 => "፩".into(),
    "ethiopic-numeric" if number > 1 => {
      let (tens, ones): (Vec<char>, Vec<char>) =
        ("፲፳፴፵፶፷፸፹፺".chars().collect(), "፩፪፫፬፭፮፯፰፱".chars().collect());
      let mut groups = Vec::new();
      let mut rest = number;
      while rest > 0 {
        groups.push(rest % 100);
        rest /= 100;
      }
      let mut text = String::new();
      for (index, &group) in groups.iter().enumerate().rev() {
        let dropped = group == 0 || group == 1 && (index == groups.len() - 1 || index % 2 == 1);
        if !dropped {
          if group >= 10 {
            text.push(tens[group as usize / 10 - 1]);
          }
          if group % 10 > 0 {
            text.push(ones[group as usize % 10 - 1]);
          }
        }
        if index % 2 == 1 && group != 0 {
          text.push('፻');
        } else if index % 2 == 0 && index > 0 {
          text.push('፼');
        }
      }
      text
    }
    "hebrew" if number == 0 => "אפס".into(),
    "hebrew" if (1000..1_000_000).contains(&number) => {
      format!(
        "{}׳{}",
        counter_text(kind, number / 1000),
        match number % 1000 {
          0 => String::new(),
          rest => counter_text(kind, rest),
        }
      )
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
    _ => match digits(kind) {
      Some(digits) => {
        let digits: Vec<char> = digits.chars().collect();
        let mut text: String = (number.unsigned_abs().to_string().bytes())
          .map(|digit| digits[usize::from(digit - b'0')])
          .collect();
        if number < 0 {
          text.insert(0, '-');
        }
        text
      }
      None => number.to_string(),
    },
  }
}

// The digits of the numeric styles that Chrome predefines.
fn digits(kind: &str) -> Option<&'static str> {
  Some(match kind {
    "arabic-indic" => "٠١٢٣٤٥٦٧٨٩",
    "persian" | "urdu" => "۰۱۲۳۴۵۶۷۸۹",
    "bengali" => "০১২৩৪৫৬৭৮৯",
    "cambodian" | "khmer" => "០១២៣៤៥៦៧៨៩",
    "devanagari" => "०१२३४५६७८९",
    "gujarati" => "૦૧૨૩૪૫૬૭૮૯",
    "gurmukhi" => "੦੧੨੩੪੫੬੭੮੯",
    "kannada" => "೦೧೨೩೪೫೬೭೮೯",
    "lao" => "໐໑໒໓໔໕໖໗໘໙",
    "malayalam" => "൦൧൨൩൪൫൬൭൮൯",
    "mongolian" => "᠐᠑᠒᠓᠔᠕᠖᠗᠘᠙",
    "myanmar" => "၀၁၂၃၄၅၆၇၈၉",
    "oriya" => "୦୧୨୩୪୫୬୭୮୯",
    "tamil" => "௦௧௨௩௪௫௬௭௮௯",
    "telugu" => "౦౧౨౩౪౫౬౭౮౯",
    "thai" => "๐๑๒๓๔๕๖๗๘๙",
    "tibetan" => "༠༡༢༣༤༥༦༧༨༩",
    _ => return None,
  })
}

// The Chinese, Japanese and Korean styles that count with digit markers, like Chrome. None for other styles.
fn cjk(kind: &str, number: i64) -> Option<String> {
  // The digits, the markers of tens, hundreds and thousands, the markers of each group of four digits, the minus
  // sign, and the form: 0 Chinese informal, 1 Chinese formal, 2 Japanese informal, 3 Japanese formal, 4 Korean
  // informal, 5 Korean formal.
  let (digits, markers, groups, minus, form) = match kind {
    "cjk-ideographic" | "trad-chinese-informal" => {
      ("零一二三四五六七八九", "十百千", "萬億兆", "負", 0)
    }
    "simp-chinese-informal" => ("零一二三四五六七八九", "十百千", "万亿兆", "负", 0),
    "trad-chinese-formal" => ("零壹貳參肆伍陸柒捌玖", "拾佰仟", "萬億兆", "負", 1),
    "simp-chinese-formal" => ("零壹贰叁肆伍陆柒捌玖", "拾佰仟", "万亿兆", "负", 1),
    "japanese-informal" => ("〇一二三四五六七八九", "十百千", "", "マイナス", 2),
    "japanese-formal" => ("零壱弐参四伍六七八九", "拾百阡", "", "マイナス", 3),
    "korean-hanja-informal" => ("零一二三四五六七八九", "十百千", "萬億兆", "마이너스 ", 4),
    "korean-hanja-formal" => ("零壹貳參四五六七八九", "拾百仟", "萬億兆", "마이너스 ", 5),
    "korean-hangul-formal" => ("영일이삼사오육칠팔구", "십백천", "만억조", "마이너스 ", 5),
    _ => return None,
  };
  let (digits, markers, groups): (Vec<char>, Vec<char>, Vec<char>) = (
    digits.chars().collect(),
    markers.chars().collect(),
    groups.chars().collect(),
  );
  let value = number.unsigned_abs();
  if value >= 10u64.pow(4 * (groups.len() as u32 + 1)) {
    return Some(counter_text("cjk-decimal", number));
  }
  if value == 0 {
    return Some(digits[0].into());
  }
  let chinese = form < 2;
  let mut text = String::from(if number < 0 { minus } else { "" });
  let mut parts = Vec::new();
  let mut rest = value;
  while rest > 0 {
    parts.push(rest % 10000);
    rest /= 10000;
  }
  for (index, &part) in parts.iter().enumerate().rev() {
    if part == 0 {
      continue;
    }
    // Only the zeros of a group write a zero, not the empty groups before it.
    let mut zero = false;
    if form >= 4 && index + 1 < parts.len() {
      text.push(' ');
    }
    for place in (0..4).rev() {
      let digit = (part / 10u64.pow(place)) % 10;
      if digit == 0 {
        zero |= text.chars().count() > minus.chars().count();
        continue;
      }
      if std::mem::take(&mut zero) && chinese {
        text.push(digits[0]);
      }
      // Informal styles drop a 1 before a marker: Chinese only for the tens of a group that starts there, and
      // Korean also before the marker of a group, like Chrome, so 110000 is "十萬".
      let dropped = digit == 1
        && match form {
          0 => place == 1 && part < 20,
          2 => place > 0,
          4 => place > 0 || index > 0,
          _ => false,
        };
      if !dropped {
        text.push(digits[digit as usize]);
      }
      if place > 0 {
        text.push(markers[place as usize - 1]);
      }
    }
    if index > 0 {
      text.push(groups[index - 1]);
    }
  }
  Some(text)
}

// The text after the number of a marker of a built-in style.
pub(crate) fn suffix(kind: &str) -> &'static str {
  match kind {
    "cjk-decimal"
    | "cjk-ideographic"
    | "trad-chinese-informal"
    | "simp-chinese-informal"
    | "trad-chinese-formal"
    | "simp-chinese-formal"
    | "japanese-informal"
    | "japanese-formal"
    | "hiragana"
    | "katakana"
    | "hiragana-iroha"
    | "katakana-iroha"
    | "cjk-earthly-branch"
    | "cjk-heavenly-stem" => "、",
    "korean-hangul-formal" | "korean-hanja-informal" | "korean-hanja-formal" => ", ",
    "ethiopic-numeric" => "/ ",
    "ethiopic-halehame" => "፦",
    _ => ". ",
  }
}

// The descriptors of each `@counter-style` rule, by name.
pub(crate) type CounterStyles = rustc_hash::FxHashMap<String, Style>;

/// The counter styles of the document, and of each shadow tree that has its own or is in one that has, by the
/// node at its root. Like Chrome, a shadow tree also sees the styles of the trees around it.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct TreeStyles {
  pub(crate) document: std::rc::Rc<CounterStyles>,
  pub(crate) shadows: rustc_hash::FxHashMap<usize, std::rc::Rc<CounterStyles>>,
}

impl TreeStyles {
  pub(crate) fn of(&self, doc: &crate::dom::Document, id: usize) -> &CounterStyles {
    if self.shadows.is_empty() {
      return &self.document;
    }
    let root = std::iter::successors(Some(id), |&at| doc.nodes[at].parent).last();
    root
      .and_then(|root| self.shadows.get(&root))
      .unwrap_or(&self.document)
  }
}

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
  // A `symbols()` style has no name: it is a rule with its system and symbols, and a space after the number.
  let made = (kind.starts_with("symbols(") && kind.ends_with(')')).then(|| {
    let args = kind[8..kind.len() - 1].trim();
    let (system, list) = match args.split_once(|c: char| c.is_whitespace() || c == '"' || c == '\'')
    {
      Some((system, _)) if !system.is_empty() => (system, args[system.len()..].trim()),
      _ => ("symbolic", args),
    };
    let mut style = Style::new();
    style.insert(Prop::new("system"), system);
    style.insert(Prop::new("symbols"), list);
    style.insert(Prop::new("suffix"), "\" \"");
    style
  });
  let find = |name: &str| match &made {
    Some(made) if name == kind => Some(made),
    _ => styles.get(name),
  };
  let custom = find(kind).is_some();
  let mut kind = kind;
  // Fallbacks can make a loop, so they stop after some steps.
  for _ in 0..8 {
    if find(kind).is_none() {
      break;
    }
    // The style and the styles that it extends, which give the descriptors that it doesn't set.
    let (mut chain, mut system, mut base) = (vec![kind], "symbolic", None);
    while let Some(value) =
      find(chain[chain.len() - 1]).and_then(|style| style.get(Prop::new("system")))
    {
      match value.strip_prefix("extends ").map(str::trim) {
        Some(next) if chain.len() < 8 && !chain.contains(&next) && find(next).is_some() => {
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
        .find_map(|name| find(name)?.get(Prop::new(key)))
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
  let kind = if find(kind).is_some() {
    "decimal"
  } else {
    kind
  };
  let affixes = custom.then(|| {
    let suffix = if made.is_some() { " " } else { suffix(kind) };
    [String::new(), suffix.to_owned()]
  });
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

// The texts of the markers of Chrome 156, from its accessibility tree.
#[test]
fn predefined_counter_styles_count_like_chrome() {
  const FIRST: [i64; 27] = [
    1, 2, 9, 10, 11, 12, 19, 20, 21, 99, 100, 101, 110, 111, 1000, 1001, 1010, 1011, 1111, 2000,
    9999, 10000, 12345, -5, 0, 13, 40,
  ];
  const LARGE: [i64; 15] = [
    10001, 10010, 100000, 110000, 1000000, 10100000, 99999999, 100000000, 100000001, 1100, 1001001,
    100010000, 1000100, -10001, 1010,
  ];
  for (kind, texts) in [
    (
      "arabic-indic",
      "١|٢|٩|١٠|١١|١٢|١٩|٢٠|٢١|٩٩|١٠٠|١٠١|١١٠|١١١|١٠٠٠|١٠٠١|١٠١٠|١٠١١|١١١١|٢٠٠٠|٩٩٩٩|١٠٠٠٠|١٢٣٤٥|-٥|٠|١٣|٤٠",
    ),
    (
      "bengali",
      "১|২|৯|১০|১১|১২|১৯|২০|২১|৯৯|১০০|১০১|১১০|১১১|১০০০|১০০১|১০১০|১০১১|১১১১|২০০০|৯৯৯৯|১০০০০|১২৩৪৫|-৫|০|১৩|৪০",
    ),
    (
      "cambodian",
      "១|២|៩|១០|១១|១២|១៩|២០|២១|៩៩|១០០|១០១|១១០|១១១|១០០០|១០០១|១០១០|១០១១|១១១១|២០០០|៩៩៩៩|១០០០០|១២៣៤៥|-៥|០|១៣|៤០",
    ),
    (
      "khmer",
      "១|២|៩|១០|១១|១២|១៩|២០|២១|៩៩|១០០|១០១|១១០|១១១|១០០០|១០០១|១០១០|១០១១|១១១១|២០០០|៩៩៩៩|១០០០០|១២៣៤៥|-៥|០|១៣|៤០",
    ),
    (
      "cjk-decimal",
      "一|二|九|一〇|一一|一二|一九|二〇|二一|九九|一〇〇|一〇一|一一〇|一一一|一〇〇〇|一〇〇一|一〇一〇|一〇一一|一一一一|二〇〇〇|九九九九|一〇〇〇〇|一二三四五|-5|〇|一三|四〇",
    ),
    (
      "devanagari",
      "१|२|९|१०|११|१२|१९|२०|२१|९९|१००|१०१|११०|१११|१०००|१००१|१०१०|१०११|११११|२०००|९९९९|१००००|१२३४५|-५|०|१३|४०",
    ),
    (
      "gujarati",
      "૧|૨|૯|૧૦|૧૧|૧૨|૧૯|૨૦|૨૧|૯૯|૧૦૦|૧૦૧|૧૧૦|૧૧૧|૧૦૦૦|૧૦૦૧|૧૦૧૦|૧૦૧૧|૧૧૧૧|૨૦૦૦|૯૯૯૯|૧૦૦૦૦|૧૨૩૪૫|-૫|૦|૧૩|૪૦",
    ),
    (
      "gurmukhi",
      "੧|੨|੯|੧੦|੧੧|੧੨|੧੯|੨੦|੨੧|੯੯|੧੦੦|੧੦੧|੧੧੦|੧੧੧|੧੦੦੦|੧੦੦੧|੧੦੧੦|੧੦੧੧|੧੧੧੧|੨੦੦੦|੯੯੯੯|੧੦੦੦੦|੧੨੩੪੫|-੫|੦|੧੩|੪੦",
    ),
    (
      "hebrew",
      "א|ב|ט|י|יא|יב|יט|כ|כא|צט|ק|קא|קי|קיא|א׳|א׳א|א׳י|א׳יא|א׳קיא|ב׳|ט׳תתקצט|י׳|יב׳שמה|-5|אפס|יג|מ",
    ),
    (
      "kannada",
      "೧|೨|೯|೧೦|೧೧|೧೨|೧೯|೨೦|೨೧|೯೯|೧೦೦|೧೦೧|೧೧೦|೧೧೧|೧೦೦೦|೧೦೦೧|೧೦೧೦|೧೦೧೧|೧೧೧೧|೨೦೦೦|೯೯೯೯|೧೦೦೦೦|೧೨೩೪೫|-೫|೦|೧೩|೪೦",
    ),
    (
      "lao",
      "໑|໒|໙|໑໐|໑໑|໑໒|໑໙|໒໐|໒໑|໙໙|໑໐໐|໑໐໑|໑໑໐|໑໑໑|໑໐໐໐|໑໐໐໑|໑໐໑໐|໑໐໑໑|໑໑໑໑|໒໐໐໐|໙໙໙໙|໑໐໐໐໐|໑໒໓໔໕|-໕|໐|໑໓|໔໐",
    ),
    (
      "malayalam",
      "൧|൨|൯|൧൦|൧൧|൧൨|൧൯|൨൦|൨൧|൯൯|൧൦൦|൧൦൧|൧൧൦|൧൧൧|൧൦൦൦|൧൦൦൧|൧൦൧൦|൧൦൧൧|൧൧൧൧|൨൦൦൦|൯൯൯൯|൧൦൦൦൦|൧൨൩൪൫|-൫|൦|൧൩|൪൦",
    ),
    (
      "mongolian",
      "᠑|᠒|᠙|᠑᠐|᠑᠑|᠑᠒|᠑᠙|᠒᠐|᠒᠑|᠙᠙|᠑᠐᠐|᠑᠐᠑|᠑᠑᠐|᠑᠑᠑|᠑᠐᠐᠐|᠑᠐᠐᠑|᠑᠐᠑᠐|᠑᠐᠑᠑|᠑᠑᠑᠑|᠒᠐᠐᠐|᠙᠙᠙᠙|᠑᠐᠐᠐᠐|᠑᠒᠓᠔᠕|-᠕|᠐|᠑᠓|᠔᠐",
    ),
    (
      "myanmar",
      "၁|၂|၉|၁၀|၁၁|၁၂|၁၉|၂၀|၂၁|၉၉|၁၀၀|၁၀၁|၁၁၀|၁၁၁|၁၀၀၀|၁၀၀၁|၁၀၁၀|၁၀၁၁|၁၁၁၁|၂၀၀၀|၉၉၉၉|၁၀၀၀၀|၁၂၃၄၅|-၅|၀|၁၃|၄၀",
    ),
    (
      "oriya",
      "୧|୨|୯|୧୦|୧୧|୧୨|୧୯|୨୦|୨୧|୯୯|୧୦୦|୧୦୧|୧୧୦|୧୧୧|୧୦୦୦|୧୦୦୧|୧୦୧୦|୧୦୧୧|୧୧୧୧|୨୦୦୦|୯୯୯୯|୧୦୦୦୦|୧୨୩୪୫|-୫|୦|୧୩|୪୦",
    ),
    (
      "persian",
      "۱|۲|۹|۱۰|۱۱|۱۲|۱۹|۲۰|۲۱|۹۹|۱۰۰|۱۰۱|۱۱۰|۱۱۱|۱۰۰۰|۱۰۰۱|۱۰۱۰|۱۰۱۱|۱۱۱۱|۲۰۰۰|۹۹۹۹|۱۰۰۰۰|۱۲۳۴۵|-۵|۰|۱۳|۴۰",
    ),
    (
      "tamil",
      "௧|௨|௯|௧௦|௧௧|௧௨|௧௯|௨௦|௨௧|௯௯|௧௦௦|௧௦௧|௧௧௦|௧௧௧|௧௦௦௦|௧௦௦௧|௧௦௧௦|௧௦௧௧|௧௧௧௧|௨௦௦௦|௯௯௯௯|௧௦௦௦௦|௧௨௩௪௫|-௫|௦|௧௩|௪௦",
    ),
    (
      "telugu",
      "౧|౨|౯|౧౦|౧౧|౧౨|౧౯|౨౦|౨౧|౯౯|౧౦౦|౧౦౧|౧౧౦|౧౧౧|౧౦౦౦|౧౦౦౧|౧౦౧౦|౧౦౧౧|౧౧౧౧|౨౦౦౦|౯౯౯౯|౧౦౦౦౦|౧౨౩౪౫|-౫|౦|౧౩|౪౦",
    ),
    (
      "thai",
      "๑|๒|๙|๑๐|๑๑|๑๒|๑๙|๒๐|๒๑|๙๙|๑๐๐|๑๐๑|๑๑๐|๑๑๑|๑๐๐๐|๑๐๐๑|๑๐๑๐|๑๐๑๑|๑๑๑๑|๒๐๐๐|๙๙๙๙|๑๐๐๐๐|๑๒๓๔๕|-๕|๐|๑๓|๔๐",
    ),
    (
      "tibetan",
      "༡|༢|༩|༡༠|༡༡|༡༢|༡༩|༢༠|༢༡|༩༩|༡༠༠|༡༠༡|༡༡༠|༡༡༡|༡༠༠༠|༡༠༠༡|༡༠༡༠|༡༠༡༡|༡༡༡༡|༢༠༠༠|༩༩༩༩|༡༠༠༠༠|༡༢༣༤༥|-༥|༠|༡༣|༤༠",
    ),
    (
      "hiragana-iroha",
      "い|ろ|り|ぬ|る|を|つ|ね|な|ろほ|ろへ|ろと|ろた|ろれ|なわ|なか|なむ|なう|むま|しの|にうて|にうあ|ほおけ|-5|0|わ|め",
    ),
    (
      "katakana-iroha",
      "イ|ロ|リ|ヌ|ル|ヲ|ツ|ネ|ナ|ロホ|ロヘ|ロト|ロタ|ロレ|ナワ|ナカ|ナム|ナウ|ムマ|シノ|ニウテ|ニウア|ホオケ|-5|0|ワ|メ",
    ),
    (
      "cjk-earthly-branch",
      "子|丑|申|酉|戌|亥|一九|二〇|二一|九九|一〇〇|一〇一|一一〇|一一一|一〇〇〇|一〇〇一|一〇一〇|一〇一一|一一一一|二〇〇〇|九九九九|一〇〇〇〇|一二三四五|-5|〇|一三|四〇",
    ),
    (
      "cjk-heavenly-stem",
      "甲|乙|壬|癸|一一|一二|一九|二〇|二一|九九|一〇〇|一〇一|一一〇|一一一|一〇〇〇|一〇〇一|一〇一〇|一〇一一|一一一一|二〇〇〇|九九九九|一〇〇〇〇|一二三四五|-5|〇|一三|四〇",
    ),
    (
      "japanese-informal",
      "一|二|九|十|十一|十二|十九|二十|二十一|九十九|百|百一|百十|百十一|千|千一|千十|千十一|千百十一|二千|九千九百九十九|一〇〇〇〇|一二三四五|マイナス五|〇|十三|四十",
    ),
    (
      "japanese-formal",
      "壱|弐|九|壱拾|壱拾壱|壱拾弐|壱拾九|弐拾|弐拾壱|九拾九|壱百|壱百壱|壱百壱拾|壱百壱拾壱|壱阡|壱阡壱|壱阡壱拾|壱阡壱拾壱|壱阡壱百壱拾壱|弐阡|九阡九百九拾九|一〇〇〇〇|一二三四五|マイナス伍|零|壱拾参|四拾",
    ),
    (
      "korean-hangul-formal",
      "일|이|구|일십|일십일|일십이|일십구|이십|이십일|구십구|일백|일백일|일백일십|일백일십일|일천|일천일|일천일십|일천일십일|일천일백일십일|이천|구천구백구십구|일만|일만 이천삼백사십오|마이너스 오|영|일십삼|사십",
    ),
    (
      "korean-hanja-informal",
      "一|二|九|十|十一|十二|十九|二十|二十一|九十九|百|百一|百十|百十一|千|千一|千十|千十一|千百十一|二千|九千九百九十九|萬|萬 二千三百四十五|마이너스 五|零|十三|四十",
    ),
    (
      "korean-hanja-formal",
      "壹|貳|九|壹拾|壹拾壹|壹拾貳|壹拾九|貳拾|貳拾壹|九拾九|壹百|壹百壹|壹百壹拾|壹百壹拾壹|壹仟|壹仟壹|壹仟壹拾|壹仟壹拾壹|壹仟壹百壹拾壹|貳仟|九仟九百九拾九|壹萬|壹萬 貳仟參百四拾五|마이너스 五|零|壹拾參|四拾",
    ),
    (
      "simp-chinese-informal",
      "一|二|九|十|十一|十二|十九|二十|二十一|九十九|一百|一百零一|一百一十|一百一十一|一千|一千零一|一千零一十|一千零一十一|一千一百一十一|二千|九千九百九十九|一万|一万二千三百四十五|负五|零|十三|四十",
    ),
    (
      "simp-chinese-formal",
      "壹|贰|玖|壹拾|壹拾壹|壹拾贰|壹拾玖|贰拾|贰拾壹|玖拾玖|壹佰|壹佰零壹|壹佰壹拾|壹佰壹拾壹|壹仟|壹仟零壹|壹仟零壹拾|壹仟零壹拾壹|壹仟壹佰壹拾壹|贰仟|玖仟玖佰玖拾玖|壹万|壹万贰仟叁佰肆拾伍|负伍|零|壹拾叁|肆拾",
    ),
    (
      "trad-chinese-informal",
      "一|二|九|十|十一|十二|十九|二十|二十一|九十九|一百|一百零一|一百一十|一百一十一|一千|一千零一|一千零一十|一千零一十一|一千一百一十一|二千|九千九百九十九|一萬|一萬二千三百四十五|負五|零|十三|四十",
    ),
    (
      "trad-chinese-formal",
      "壹|貳|玖|壹拾|壹拾壹|壹拾貳|壹拾玖|貳拾|貳拾壹|玖拾玖|壹佰|壹佰零壹|壹佰壹拾|壹佰壹拾壹|壹仟|壹仟零壹|壹仟零壹拾|壹仟零壹拾壹|壹仟壹佰壹拾壹|貳仟|玖仟玖佰玖拾玖|壹萬|壹萬貳仟參佰肆拾伍|負伍|零|壹拾參|肆拾",
    ),
    (
      "cjk-ideographic",
      "一|二|九|十|十一|十二|十九|二十|二十一|九十九|一百|一百零一|一百一十|一百一十一|一千|一千零一|一千零一十|一千零一十一|一千一百一十一|二千|九千九百九十九|一萬|一萬二千三百四十五|負五|零|十三|四十",
    ),
    (
      "ethiopic-halehame",
      "ሀ|ለ|በ|ተ|ኀ|ነ|ደ|ገ|ጠ|ሐጠ|ሐጰ|ሐጸ|መረ|መሰ|ሀነነ|ሀነአ|ሀነጰ|ሀነጸ|ሀዐደ|ለፀፀ|ከገወ|ከገዐ|የረጠ|-5|0|አ|ሀከ",
    ),
    (
      "ethiopic-numeric",
      "፩|፪|፱|፲|፲፩|፲፪|፲፱|፳|፳፩|፺፱|፻|፻፩|፻፲|፻፲፩|፲፻|፲፻፩|፲፻፲|፲፻፲፩|፲፩፻፲፩|፳፻|፺፱፻፺፱|፼|፼፳፫፻፵፭|-5|0|፲፫|፵",
    ),
    (
      "urdu",
      "۱|۲|۹|۱۰|۱۱|۱۲|۱۹|۲۰|۲۱|۹۹|۱۰۰|۱۰۱|۱۱۰|۱۱۱|۱۰۰۰|۱۰۰۱|۱۰۱۰|۱۰۱۱|۱۱۱۱|۲۰۰۰|۹۹۹۹|۱۰۰۰۰|۱۲۳۴۵|-۵|۰|۱۳|۴۰",
    ),
  ] {
    for (number, text) in FIRST.iter().zip(texts.split('|')) {
      assert_eq!(counter_text(kind, *number), text, "{kind} {number}");
    }
  }
  for (kind, texts) in [
    (
      "japanese-formal",
      "一〇〇〇一|一〇〇一〇|一〇〇〇〇〇|一一〇〇〇〇|一〇〇〇〇〇〇|一〇一〇〇〇〇〇|九九九九九九九九|一〇〇〇〇〇〇〇〇|一〇〇〇〇〇〇〇一|壱阡壱百|一〇〇一〇〇一|一〇〇〇一〇〇〇〇|一〇〇〇一〇〇|-10001|壱阡壱拾",
    ),
    (
      "korean-hangul-formal",
      "일만 일|일만 일십|일십만|일십일만|일백만|일천일십만|구천구백구십구만 구천구백구십구|일억|일억 일|일천일백|일백만 일천일|일억 일만|일백만 일백|마이너스 일만 일|일천일십",
    ),
    (
      "korean-hanja-formal",
      "壹萬 壹|壹萬 壹拾|壹拾萬|壹拾壹萬|壹百萬|壹仟壹拾萬|九仟九百九拾九萬 九仟九百九拾九|壹億|壹億 壹|壹仟壹百|壹百萬 壹仟壹|壹億 壹萬|壹百萬 壹百|마이너스 壹萬 壹|壹仟壹拾",
    ),
    (
      "korean-hanja-informal",
      "萬 一|萬 十|十萬|十萬|百萬|千十萬|九千九百九十九萬 九千九百九十九|億|億 一|千百|百萬 千一|億 萬|百萬 百|마이너스 萬 一|千十",
    ),
    (
      "simp-chinese-informal",
      "一万零一|一万零十|十万|十一万|一百万|一千零一十万|九千九百九十九万九千九百九十九|一亿|一亿零一|一千一百|一百万一千零一|一亿零一万|一百万零一百|负一万零一|一千零一十",
    ),
    (
      "simp-chinese-formal",
      "壹万零壹|壹万零壹拾|壹拾万|壹拾壹万|壹佰万|壹仟零壹拾万|玖仟玖佰玖拾玖万玖仟玖佰玖拾玖|壹亿|壹亿零壹|壹仟壹佰|壹佰万壹仟零壹|壹亿零壹万|壹佰万零壹佰|负壹万零壹|壹仟零壹拾",
    ),
    (
      "trad-chinese-formal",
      "壹萬零壹|壹萬零壹拾|壹拾萬|壹拾壹萬|壹佰萬|壹仟零壹拾萬|玖仟玖佰玖拾玖萬玖仟玖佰玖拾玖|壹億|壹億零壹|壹仟壹佰|壹佰萬壹仟零壹|壹億零壹萬|壹佰萬零壹佰|負壹萬零壹|壹仟零壹拾",
    ),
    (
      "trad-chinese-informal",
      "一萬零一|一萬零十|十萬|十一萬|一百萬|一千零一十萬|九千九百九十九萬九千九百九十九|一億|一億零一|一千一百|一百萬一千零一|一億零一萬|一百萬零一百|負一萬零一|一千零一十",
    ),
    (
      "japanese-informal",
      "一〇〇〇一|一〇〇一〇|一〇〇〇〇〇|一一〇〇〇〇|一〇〇〇〇〇〇|一〇一〇〇〇〇〇|九九九九九九九九|一〇〇〇〇〇〇〇〇|一〇〇〇〇〇〇〇一|千百|一〇〇一〇〇一|一〇〇〇一〇〇〇〇|一〇〇〇一〇〇|-10001|千十",
    ),
    (
      "ethiopic-numeric",
      "፼፩|፼፲|፲፼|፲፩፼|፻፼|፲፻፲፼|፺፱፻፺፱፼፺፱፻፺፱|፼፼|፼፼፩|፲፩፻|፻፼፲፻፩|፼፩፼|፻፼፻|-10001|፲፻፲",
    ),
    (
      "hebrew",
      "י׳א|י׳י|ק׳|קי׳|1000000|10100000|99999999|100000000|100000001|א׳ק|1001001|100010000|1000100|-10001|א׳י",
    ),
  ] {
    for (number, text) in LARGE.iter().zip(texts.split('|')) {
      assert_eq!(counter_text(kind, *number), text, "{kind} {number}");
    }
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
     @counter-style decimal { system: cyclic; symbols: x }
     @counter-style bare { system: cyclic; symbols: 'i'; suffix: '' }",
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
  assert_eq!(
    counter(&styles, "bare", 1),
    ("i".into(), Some(["".into(), "".into()]))
  );
  // Marker texts of Chrome 156.
  for (kind, texts) in [
    (
      "symbols(cyclic '*' '†')",
      ["* ", "† ", "* ", "* ", "† ", "† "],
    ),
    ("symbols('a' 'b')", ["a ", "b ", "aa ", "aaa ", "0 ", "-2 "]),
    (
      "symbols(numeric '0' '1')",
      ["1 ", "10 ", "11 ", "101 ", "0 ", "-10 "],
    ),
    (
      "symbols(alphabetic 'x' 'y')",
      ["x ", "y ", "xx ", "yx ", "0 ", "-2 "],
    ),
    (
      "symbols(fixed 'x' 'y')",
      ["x ", "y ", "3 ", "5 ", "0 ", "-2 "],
    ),
  ] {
    for (number, marker) in [1, 2, 3, 5, 0, -2].into_iter().zip(texts) {
      let (text, affixes) = counter(&styles, kind, number);
      let [prefix, suffix] = affixes.unwrap_or_default();
      assert_eq!(prefix + &text + &suffix, marker, "{kind} {number}");
    }
  }
}
