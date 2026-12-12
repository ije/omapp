//! Hyphenation with the pattern files of libhyphen (`hyph_<language>.dic`), which LibreOffice and the
//! distributions install in `hyphen` of the data folders.

use rustc_hash::FxHashMap;

pub(super) struct Patterns {
  // The numbers between the letters of each pattern: one more than its letters. A file can have a first table
  // that splits compound words, and a second one for the parts.
  tables: Vec<FxHashMap<Box<str>, Box<[u8]>>>,
  // The most letters of a pattern, and the fewest letters before and after a break.
  longest: usize,
  sides: (usize, usize),
}

impl Patterns {
  pub fn load(language: &str) -> Option<Self> {
    let tag = language.replace('-', "_");
    let short = tag.split('_').next()?.to_lowercase();
    let folders = std::env::var("XDG_DATA_DIRS").ok();
    let folders = folders.filter(|folders| !folders.is_empty());
    let folders = folders.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for folder in folders.split(':') {
      let folder = std::path::Path::new(folder).join("hyphen");
      let exact = folder.join(format!("hyph_{tag}.dic"));
      // `de` takes `hyph_de_DE.dic`, else the first file of the language.
      let twice = folder.join(format!("hyph_{short}_{}.dic", short.to_uppercase()));
      let file = [exact, twice].into_iter().find(|file| file.is_file());
      let file = file.or_else(|| {
        let start = format!("hyph_{short}_");
        let mut files = std::fs::read_dir(&folder)
          .ok()?
          .flatten()
          .collect::<Vec<_>>();
        files.sort_by_key(std::fs::DirEntry::file_name);
        let found =
          (files.iter()).find(|file| file.file_name().to_string_lossy().starts_with(&start));
        Some(found?.path())
      });
      if let Some(patterns) = file.and_then(|file| Self::parse(&std::fs::read(file).ok()?)) {
        return Some(patterns);
      }
    }
    None
  }

  fn parse(bytes: &[u8]) -> Option<Self> {
    let end = bytes.iter().position(|byte| *byte == b'\n')?;
    let text = match bytes[..end].trim_ascii() {
      b"UTF-8" => String::from_utf8_lossy(&bytes[end..]).into_owned(),
      b"ISO8859-1" => bytes[end..].iter().map(|byte| *byte as char).collect(),
      _ => return None,
    };
    let mut patterns = Self {
      tables: vec![FxHashMap::default()],
      longest: 0,
      sides: (2, 2),
    };
    for line in text.lines().map(str::trim) {
      if line == "NEXTLEVEL" {
        patterns.tables.push(FxHashMap::default());
      } else if let Some(count) = line.strip_prefix("LEFTHYPHENMIN") {
        patterns.sides.0 = count.trim().parse().unwrap_or(2);
      } else if let Some(count) = line.strip_prefix("RIGHTHYPHENMIN") {
        patterns.sides.1 = count.trim().parse().unwrap_or(2);
      }
      // Options, comments, and patterns that change letters at the break.
      let skip = |letter: char| letter.is_ascii_uppercase() || "%#/^".contains(letter);
      if line.is_empty() || line.starts_with(skip) || line.contains('/') {
        continue;
      }
      let mut letters = String::new();
      let mut levels = vec![0];
      for letter in line.chars() {
        match letter.to_digit(10) {
          Some(level) => *levels.last_mut()? = level as u8,
          None => {
            letters.push(letter);
            levels.push(0);
          }
        }
      }
      patterns.longest = patterns.longest.max(levels.len() - 1);
      patterns
        .tables
        .last_mut()?
        .insert(letters.into(), levels.into());
    }
    patterns.tables.retain(|table| !table.is_empty());
    (!patterns.tables.is_empty()).then_some(patterns)
  }

  /// The byte offsets in `word` where it can break.
  pub fn breaks(&self, word: &str) -> Vec<usize> {
    let mut found = Vec::new();
    self.split(0, word, 0, &mut found);
    found
  }

  // Adds the breaks of `word`, which starts at `start`, from the table `depth` and the ones after it.
  fn split(&self, depth: usize, word: &str, start: usize, found: &mut Vec<usize>) {
    let lower = format!(".{}.", word.to_lowercase());
    let mut starts = lower.char_indices().map(|(at, _)| at).collect::<Vec<_>>();
    starts.push(lower.len());
    let count = starts.len() - 1;
    // A letter whose lower case has more letters is not handled.
    if count != word.chars().count() + 2 {
      return;
    }
    let mut levels = vec![0u8; count + 1];
    for first in 0..count {
      for last in first + 1..=count.min(first + self.longest) {
        if let Some(pattern) = self.tables[depth].get(&lower[starts[first]..starts[last]]) {
          for (level, pattern) in levels[first..].iter_mut().zip(&**pattern) {
            *level = (*level).max(*pattern);
          }
        }
      }
    }
    // `levels[n + 1]` is the place before letter `n` of the word.
    let letters = count - 2;
    let fits =
      |n: usize| n >= self.sides.0 && letters - n >= self.sides.1 && levels[n + 1] % 2 == 1;
    let own = word.char_indices().enumerate();
    let own = own.filter(|(n, _)| fits(*n)).map(|(_, (at, _))| at);
    if depth + 1 == self.tables.len() {
      return found.extend(own.map(|at| start + at));
    }
    let mut from = 0;
    for at in own.chain([word.len()]) {
      self.split(depth + 1, &word[from..at], start + from, found);
      found.extend((at < word.len()).then_some(start + at));
      from = at;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::Patterns;

  #[test]
  fn words_break_where_the_patterns_have_odd_levels() {
    let patterns = "UTF-8\nLEFTHYPHENMIN 2\nRIGHTHYPHENMIN 3\n% a comment\nhy1p\nhe2n\n1na\nn2at\nhen5at\nö1k\nab1c/b=bb,1,2\n";
    let patterns = Patterns::parse(patterns.as_bytes()).unwrap();
    let split = |word: &str| {
      let mut parts = Vec::new();
      let mut start = 0;
      for at in patterns.breaks(word) {
        parts.push(&word[start..at]);
        start = at;
      }
      parts.push(&word[start..]);
      parts.join("-")
    };
    assert_eq!(split("hyphenation"), "hy-phen-ation");
    assert_eq!(split("HYPHENATION"), "HY-PHEN-ATION");
    // A break that would leave fewer than three letters.
    assert_eq!(split("hyphena"), "hy-phena");
    // Offsets are bytes of the word, also after a letter of two bytes.
    assert_eq!(split("blaöken"), "blaö-ken");
    assert_eq!(split("xxabcxx"), "xxabcxx");
    assert!(Patterns::parse(b"KOI8-R\na1b\n").is_none());
    // The first table splits the compound, the second one its parts. Latin-1 letters are read.
    let patterns = Patterns::parse(b"ISO8859-1\nr1b\nNEXTLEVEL\na1t\n\xfc1c\n").unwrap();
    assert_eq!(patterns.breaks("waterb\u{fc}cher"), [2, 5, 8]);
  }
}
