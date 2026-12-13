//! Writes the icon and the version info into the resources of a Windows executable.
use anyhow::{Context, Result, ensure};

const ICON: u16 = 3;
const GROUP_ICON: u16 = 14;
const VERSION: u16 = 16;
const ENGLISH: u16 = 1033;

fn u16_at(bytes: &[u8], at: usize) -> usize {
  usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
  u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn put_u32(bytes: &mut [u8], at: usize, value: usize) {
  bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

fn add_u32(bytes: &mut [u8], at: usize, value: usize) {
  put_u32(bytes, at, u32_at(bytes, at).wrapping_add(value));
}

fn directory(out: &mut Vec<u8>, entries: usize) {
  out.extend([0; 14]);
  out.extend((entries as u16).to_le_bytes());
}

fn utf16(text: &str) -> Vec<u8> {
  (text.encode_utf16().chain([0]))
    .flat_map(u16::to_le_bytes)
    .collect()
}

// A block of the version info: its sizes, its UTF-16 key, its value and its child blocks, padded to 4 bytes.
fn block(key: &str, text: bool, value: &[u8], children: &[u8]) -> Vec<u8> {
  let mut out = vec![0; 2];
  // The size of a text value is in characters.
  out.extend(((value.len() >> usize::from(text)) as u16).to_le_bytes());
  out.extend(u16::from(text).to_le_bytes());
  out.extend(utf16(key));
  out.resize(out.len().next_multiple_of(4), 0);
  out.extend(value);
  out.resize(out.len().next_multiple_of(4), 0);
  out.extend(children);
  let size = (out.len() as u16).to_le_bytes();
  out[..2].copy_from_slice(&size);
  out.resize(out.len().next_multiple_of(4), 0);
  out
}

/// Sets the icon from an `.ico` file and the version info. `strings` are the names and values of the version info.
/// The other resources stay, like the manifest. Sign the executable after this.
pub fn set_resources(
  exe: &mut Vec<u8>,
  ico: Option<&[u8]>,
  version: &str,
  strings: &[(&str, &str)],
) -> Result<()> {
  ensure!(
    exe.len() > 0x40
      && exe
        .get(u32_at(exe, 0x3c)..)
        .is_some_and(|pe| pe.starts_with(b"PE\0\0")),
    "The runtime is not a Windows executable"
  );
  let coff = u32_at(exe, 0x3c) + 4;
  let header = coff + 20;
  let table = header + u16_at(exe, coff + 16);
  let count = u16_at(exe, coff + 2);
  ensure!(
    exe.len() >= table + 40 * count && u16_at(exe, header) == 0x20b,
    "The runtime is not a 64-bit Windows executable"
  );
  let (section_alignment, file_alignment) = (u32_at(exe, header + 32), u32_at(exe, header + 36));
  let directories = header + 112;
  ensure!(
    u32_at(exe, directories + 8 * 4 + 4) == 0,
    "The runtime is signed, so its resources cannot change"
  );
  let mut address = u32_at(exe, directories + 8 * 2);
  if address == 0 {
    // A runtime with no resources gets an empty section after its last one.
    let section = table + 40 * count;
    ensure!(
      count > 0
        && section + 40 <= u32_at(exe, header + 60)
        && exe[section..section + 40].iter().all(|&byte| byte == 0),
      "The runtime has no room for a resource section"
    );
    address =
      (u32_at(exe, section - 28) + u32_at(exe, section - 32)).next_multiple_of(section_alignment);
    exe.resize(exe.len().next_multiple_of(file_alignment), 0);
    let end = exe.len();
    exe[section..section + 5].copy_from_slice(b".rsrc");
    put_u32(exe, section + 12, address);
    put_u32(exe, section + 20, end);
    // Initialized data that is read.
    put_u32(exe, section + 36, 0x4000_0040);
    put_u32(exe, directories + 8 * 2, address);
    put_u32(exe, header + 56, address);
    exe[coff + 2..coff + 4].copy_from_slice(&(count as u16 + 1).to_le_bytes());
  }
  let count = u16_at(exe, coff + 2);
  let section = (0..count)
    .map(|index| table + 40 * index)
    .find(|&section| u32_at(exe, section + 12) == address)
    .context("The runtime has no resource section")?;
  let (old_size, old_raw, pointer) = (
    u32_at(exe, section + 8),
    u32_at(exe, section + 16),
    u32_at(exe, section + 20),
  );
  ensure!(exe.len() >= pointer + old_raw, "The runtime is cut");

  // The resources that stay. The tree has three levels: type, name and language.
  let mut resources: Vec<([u16; 3], Vec<u8>)> = Vec::new();
  let entries = |at: usize| -> Result<Vec<(u16, usize)>> {
    let at = pointer + at;
    ensure!(
      exe.len() >= at + 16 && u16_at(exe, at + 12) == 0,
      "The resources of the runtime have names"
    );
    let count = u16_at(exe, at + 14);
    ensure!(exe.len() >= at + 16 + 8 * count, "The runtime is cut");
    Ok(
      (0..count)
        .map(|index| at + 16 + 8 * index)
        .map(|entry| {
          (
            u16_at(exe, entry) as u16,
            u32_at(exe, entry + 4) & 0x7fff_ffff,
          )
        })
        .collect(),
    )
  };
  let kinds = if old_raw == 0 {
    Vec::new()
  } else {
    entries(0)?
  };
  for (kind, names) in kinds {
    if matches!(kind, ICON | GROUP_ICON | VERSION) {
      continue;
    }
    for (name, languages) in entries(names)? {
      for (language, entry) in entries(languages)? {
        let entry = pointer + entry;
        ensure!(exe.len() >= entry + 8, "The runtime is cut");
        let start = (u32_at(exe, entry) + pointer)
          .checked_sub(address)
          .context("Invalid resource")?;
        let data = exe
          .get(start..start + u32_at(exe, entry + 4))
          .context("Invalid resource")?;
        resources.push(([kind, name, language], data.to_vec()));
      }
    }
  }

  if let Some(ico) = ico {
    ensure!(
      ico.len() >= 6 && u16_at(ico, 0) == 0 && u16_at(ico, 2) == 1,
      "The icon is not an .ico file"
    );
    let mut group = ico[..6].to_vec();
    for index in 0..u16_at(ico, 4) {
      let entry = ico
        .get(6 + 16 * index..22 + 16 * index)
        .context("The icon file is cut")?;
      let start = u32_at(entry, 12);
      let image = ico
        .get(start..start + u32_at(entry, 8))
        .context("The icon file is cut")?;
      let id = index as u16 + 1;
      group.extend(&entry[..12]);
      group.extend(id.to_le_bytes());
      resources.push(([ICON, id, ENGLISH], image.to_vec()));
    }
    // The window class loads the icon 1.
    resources.push(([GROUP_ICON, 1, ENGLISH], group));
  }

  // The numbers of "1.2.3-beta" are 1.2.3.0.
  let mut numbers = (version.split(['-', '+']).next().unwrap().split('.'))
    .map(|part| part.parse::<u16>().unwrap_or(0))
    .chain([0; 4]);
  let [major, minor, patch, build] = std::array::from_fn(|_| u32::from(numbers.next().unwrap()));
  let numbers = [major << 16 | minor, patch << 16 | build];
  let fixed: Vec<u8> = [
    0xfeef_04bd,
    0x1_0000,
    numbers[0],
    numbers[1],
    numbers[0],
    numbers[1],
    0x3f,
    0,
    // Windows NT, an application.
    0x4_0004,
    1,
    0,
    0,
    0,
  ]
  .into_iter()
  .flat_map(u32::to_le_bytes)
  .collect();
  let texts: Vec<u8> = strings
    .iter()
    .flat_map(|(key, value)| block(key, true, &utf16(value), &[]))
    .collect();
  // US English, Unicode.
  let children = [
    block(
      "StringFileInfo",
      true,
      &[],
      &block("040904B0", true, &[], &texts),
    ),
    block(
      "VarFileInfo",
      true,
      &[],
      &block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[]),
    ),
  ]
  .concat();
  resources.push((
    [VERSION, 1, ENGLISH],
    block("VS_VERSION_INFO", false, &fixed, &children),
  ));

  resources.sort_by_key(|(id, _)| *id);
  let mut kinds: Vec<u16> = resources.iter().map(|(id, _)| id[0]).collect();
  kinds.dedup();
  let mut names: Vec<[u16; 2]> = resources.iter().map(|(id, _)| [id[0], id[1]]).collect();
  names.dedup();
  let name_tables = 16 + 8 * kinds.len() + 16 * kinds.len() + 8 * names.len();
  let leaves = name_tables + 16 * names.len() + 8 * resources.len();
  let mut out = Vec::new();
  directory(&mut out, kinds.len());
  let mut at = 16 + 8 * kinds.len();
  for &kind in &kinds {
    out.extend(u32::from(kind).to_le_bytes());
    out.extend((0x8000_0000 | at as u32).to_le_bytes());
    at += 16 + 8 * names.iter().filter(|name| name[0] == kind).count();
  }
  let mut at = name_tables;
  for &kind in &kinds {
    let names = names.iter().filter(|name| name[0] == kind);
    directory(&mut out, names.clone().count());
    for name in names {
      out.extend(u32::from(name[1]).to_le_bytes());
      out.extend((0x8000_0000 | at as u32).to_le_bytes());
      at += 16
        + 8
          * (resources.iter())
            .filter(|(id, _)| id[..2] == name[..])
            .count();
    }
  }
  let mut at = leaves;
  for name in &names {
    let languages = (resources.iter()).filter(|(id, _)| id[..2] == name[..]);
    directory(&mut out, languages.clone().count());
    for (id, _) in languages {
      out.extend(u32::from(id[2]).to_le_bytes());
      out.extend((at as u32).to_le_bytes());
      at += 16;
    }
  }
  let mut at = leaves + 16 * resources.len();
  for (_, data) in &resources {
    out.extend(((address + at) as u32).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out.extend([0; 8]);
    at += data.len().next_multiple_of(8);
  }
  for (_, data) in &resources {
    out.extend(data);
    out.resize(out.len().next_multiple_of(8), 0);
  }

  // The sections after the resources move: in the file, and in memory when the resources take more pages.
  let size = out.len();
  out.resize(size.next_multiple_of(file_alignment), 0);
  let grown = (size.next_multiple_of(section_alignment))
    .wrapping_sub(old_size.next_multiple_of(section_alignment));
  let moved = out.len().wrapping_sub(old_raw);
  put_u32(exe, section + 8, size);
  put_u32(exe, section + 16, out.len());
  put_u32(exe, directories + 8 * 2 + 4, size);
  for later in (0..count).map(|index| table + 40 * index) {
    if u32_at(exe, later + 12) > address {
      // Code has no addresses of the relocation table, so it can move.
      ensure!(
        exe[later..later + 8] == *b".reloc\0\0",
        "The runtime has sections after its resources"
      );
      add_u32(exe, later + 12, grown);
      add_u32(exe, later + 20, moved);
    }
  }
  for entry in (0..16).map(|index| directories + 8 * index) {
    if u32_at(exe, entry) > address {
      add_u32(exe, entry, grown);
    }
  }
  add_u32(exe, header + 56, grown);
  exe.splice(pointer..pointer + old_raw, out);
  Ok(())
}
