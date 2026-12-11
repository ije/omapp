use omapp_runtime::dom::Document;
use serde_json::{Value, json};

fn decoded(doc: &mut Document, state: &mut omapp_runtime::render::PageState) -> Value {
  let started = std::time::Instant::now();
  loop {
    let results =
      omapp_runtime::dom_call("dom.decoded", &json!([]), doc, state, [640., 480.]).unwrap();
    if let Some(result) = results.get(0) {
      return result[1].clone();
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(60));
    std::thread::sleep(std::time::Duration::from_millis(1));
  }
}

#[test]
fn web_images_decode_in_the_dom() {
  let mut doc = Document::parse("<body><img></body>");
  let mut state = omapp_runtime::render::PageState::default();
  for (bytes, size) in [
    (include_bytes!("../images/sample.png").as_slice(), [4, 3]),
    (include_bytes!("../images/sample.jpg"), [4, 3]),
    (include_bytes!("../images/sample.gif"), [4, 3]),
    (include_bytes!("../images/sample.webp"), [4, 3]),
    (include_bytes!("../images/sample.bmp"), [4, 3]),
    (include_bytes!("../images/sample.ico"), [16, 12]),
    (include_bytes!("../images/sample.avif"), [4, 3]),
    (include_bytes!("../images/alpha.avif"), [4, 3]),
    (include_bytes!("../images/gray.jpg"), [4, 3]),
    (include_bytes!("../images/cmyk.jpg"), [4, 3]),
    (include_bytes!("../images/rotated.jpg"), [4, 8]),
  ] {
    omapp_runtime::dom_call(
      "dom.image",
      &json!([1, bytes]),
      &mut doc,
      &mut state,
      [640., 480.],
    )
    .unwrap();
    assert_eq!(decoded(&mut doc, &mut state), json!(size));
    assert!(state.media.images.contains_key(&1));
  }
  for (bytes, color) in [
    (
      include_bytes!("../images/alpha.avif").as_slice(),
      [224, 128, 32, 85],
    ),
    (include_bytes!("../images/gray.jpg"), [110, 110, 110, 255]),
    (include_bytes!("../images/cmyk.jpg"), [224, 128, 32, 255]),
  ] {
    let image = omapp_runtime::render::raster::image::decode(bytes).unwrap();
    for pixel in image.bytes().as_chunks::<4>().0 {
      for (value, expected) in pixel.iter().zip(color) {
        assert!(value.abs_diff(expected) <= 3, "{pixel:?}");
      }
    }
  }
}

#[test]
fn jpeg_images_follow_their_exif_orientation() {
  // The file is 8×4 with the tag 6: turned a quarter clockwise, the green corner goes to the top right. Pixels are BGRA.
  let image =
    omapp_runtime::render::raster::image::decode(include_bytes!("../images/rotated.jpg")).unwrap();
  let pixels = image.bytes().as_chunks::<4>().0;
  for (index, color) in [(0, [0, 0, 255]), (3, [0, 255, 0]), (31, [255, 0, 0])] {
    for (value, expected) in pixels[index].iter().zip(color) {
      assert!(value.abs_diff(expected) <= 8, "{index} {:?}", pixels[index]);
    }
  }
}

#[test]
fn images_decode_at_the_size_of_their_box_and_elements_share_them() {
  use omapp_runtime::render::raster::image::decode_at;
  let mut bytes = Vec::new();
  image::RgbImage::from_pixel(400, 300, image::Rgb([32, 128, 224]))
    .write_to(
      &mut std::io::Cursor::new(&mut bytes),
      image::ImageFormat::Png,
    )
    .unwrap();
  // A box of a fourth or less takes a smaller image, and a larger box takes all of it.
  for (want, size) in [
    ([100, 75], [100, 75]),
    ([100, 0], [100, 75]),
    ([30, 75], [100, 75]),
    ([0, 0], [400, 300]),
    ([250, 150], [400, 300]),
  ] {
    let (image, natural, _) = decode_at(bytes.as_slice().into(), want).unwrap();
    assert_eq!(natural, [400, 300]);
    assert_eq!([image.size().width, image.size().height], size, "{want:?}");
    for pixel in image.bytes().as_chunks::<4>().0 {
      assert_eq!(*pixel, [224, 128, 32, 255]);
    }
  }
  // A JPEG decodes at about the box size too, on macOS in ImageIO with no full image in memory.
  let mut jpeg = Vec::new();
  image::RgbImage::from_pixel(400, 300, image::Rgb([32, 128, 224]))
    .write_to(
      &mut std::io::Cursor::new(&mut jpeg),
      image::ImageFormat::Jpeg,
    )
    .unwrap();
  let (image, natural, _) = decode_at(jpeg.as_slice().into(), [100, 75]).unwrap();
  assert_eq!(natural, [400, 300]);
  assert_eq!([image.size().width, image.size().height], [100, 75]);
  for pixel in image.bytes().as_chunks::<4>().0 {
    for (value, want) in pixel.iter().zip([224, 128, 32, 255]) {
      assert!(value.abs_diff(want) <= 3, "{pixel:?}");
    }
  }
  // Before a paint gives the box size, a still PNG reads only its size, and a GIF decodes. Elements share it.
  let mut gif = Vec::new();
  image::RgbImage::from_pixel(400, 300, image::Rgb([32, 128, 224]))
    .write_to(&mut std::io::Cursor::new(&mut gif), image::ImageFormat::Gif)
    .unwrap();
  let mut doc = Document::parse("<body><img><img><img></body>");
  let mut state = omapp_runtime::render::PageState::default();
  for (node, bytes, key) in [(3, &bytes, "a.png"), (4, &gif, "b.gif"), (5, &gif, "b.gif")] {
    let args = json!([node, bytes, 1, key]);
    omapp_runtime::dom_call("dom.image", &args, &mut doc, &mut state, [640., 480.]).unwrap();
    assert_eq!(decoded(&mut doc, &mut state), json!([400, 300]));
  }
  let images = &state.media.images;
  assert!(images[&3].is_dropped() && images[&3].size().width == 400);
  assert!(!images[&4].is_dropped());
  assert!(std::sync::Arc::ptr_eq(&images[&4], &images[&5]));
}

#[test]
fn still_images_read_their_size_from_the_headers() {
  use omapp_runtime::render::raster::image::probe;
  assert_eq!(probe(include_bytes!("../images/sample.jpg")), Some([4, 3]));
  assert_eq!(probe(include_bytes!("../images/rotated.jpg")), Some([4, 8]));
  assert_eq!(probe(include_bytes!("../images/rotated.png")), Some([4, 8]));
  assert_eq!(probe(include_bytes!("../images/sample.webp")), Some([4, 3]));
  for animated in [
    include_bytes!("../images/animated.png").as_slice(),
    include_bytes!("../images/animated.webp"),
    include_bytes!("../images/sample.gif"),
  ] {
    assert_eq!(probe(animated), None);
  }
}

#[test]
fn animated_images_decode_one_frame_at_a_time() {
  use std::time::Duration;
  let ms = Duration::from_millis;
  // BGRA at the left and the right edge of each frame. Frames of 10 ms or less show for 100 ms, as in Chrome.
  let [red, green, blue] = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255]];
  let play = [
    (red, red, ms(100)),
    (green, green, ms(200)),
    (blue, green, ms(300)),
  ];
  for (name, bytes) in [
    ("gif", include_bytes!("../images/animated.gif").as_slice()),
    ("png", include_bytes!("../images/animated.png")),
    ("webp", include_bytes!("../images/animated.webp")),
  ] {
    let (first, frames) =
      omapp_runtime::render::raster::image::decode_frames(bytes.into()).unwrap();
    let (mut frames, delay) = frames.unwrap_or_else(|| panic!("{name} is animated"));
    let edges = |image: &renderer::RenderImage| {
      // WebP stores 254 for 255.
      let pixels = image.bytes().as_chunks::<4>().0;
      [pixels[0], pixels[7]].map(|pixel| pixel.map(|value| if value > 127 { 255 } else { 0 }))
    };
    let mut shown = vec![(edges(&first), delay)];
    while let Some((image, delay)) = frames.next(Vec::new()) {
      shown.push((edges(&image), delay));
      assert!(shown.len() < 10, "{name} ends after its plays");
    }
    let expected: Vec<_> = (play.iter().chain(&play))
      .map(|&(left, right, delay)| ([left, right], delay))
      .collect();
    assert_eq!(shown, expected, "{name}");
  }
  let still = omapp_runtime::render::raster::image::decode_frames(
    include_bytes!("../images/sample.gif").as_slice().into(),
  );
  assert!(still.unwrap().1.is_none());
}

#[test]
fn images_with_a_color_profile_convert_to_display_p3() {
  use omapp_runtime::render::raster::image::decode;
  // Display P3 green keeps its pixels and draws as Display P3, where sRGB images keep theirs.
  for (name, bytes, p3) in [
    (
      "p3.jpg",
      include_bytes!("../images/p3.jpg").as_slice(),
      true,
    ),
    ("p3.png", include_bytes!("../images/p3.png"), true),
    ("srgb.jpg", include_bytes!("../images/srgb.jpg"), false),
    ("sample.jpg", include_bytes!("../images/sample.jpg"), false),
  ] {
    let image = decode(bytes).unwrap();
    assert_eq!(image.is_display_p3(), p3, "{name}");
    if p3 || name == "srgb.jpg" {
      for pixel in image.bytes().as_chunks::<4>().0 {
        for (value, expected) in pixel.iter().zip([0, 255, 0, 255]) {
          assert!(value.abs_diff(expected) <= 3, "{name} {pixel:?}");
        }
      }
    }
  }
}

#[test]
fn png_and_avif_images_follow_their_orientation_like_chrome() {
  use omapp_runtime::render::raster::image::decode;
  let image = decode(include_bytes!("../images/rotated.png")).unwrap();
  assert_eq!([image.size().width, image.size().height], [4, 8]);
  // The file is 8×4 with an irot of 270°: a quarter clockwise, the green left part goes to the top. Pixels are BGRA.
  let image = decode(include_bytes!("../images/rotated.avif")).unwrap();
  assert_eq!([image.size().width, image.size().height], [4, 8]);
  let pixels = image.bytes().as_chunks::<4>().0;
  for (index, color) in [(0, [0, 255, 0]), (31, [255, 0, 0])] {
    for (value, expected) in pixels[index].iter().zip(color) {
      assert!(
        value.abs_diff(expected) <= 40,
        "{index} {:?}",
        pixels[index]
      );
    }
  }
}

#[test]
fn svg_raster_images_decode_through_the_runtime() {
  use base64::Engine;
  use omapp_runtime::render::raster::svg::{svg_pixels, svg_tree};
  for (kind, bytes) in [
    ("png", include_bytes!("../images/sample.png").as_slice()),
    ("jpeg", include_bytes!("../images/sample.jpg")),
    ("gif", include_bytes!("../images/sample.gif")),
    ("webp", include_bytes!("../images/sample.webp")),
  ] {
    let source = format!(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"><image href="data:image/{kind};base64,{}" width="4" height="3"/></svg>"#,
      base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    let pixels = svg_pixels(&svg_tree(&source, &Default::default()).unwrap(), 4, 3, None).unwrap();
    for pixel in pixels.data().as_chunks::<4>().0 {
      for (value, expected) in pixel.iter().zip([32, 128, 224, 255]) {
        assert!(value.abs_diff(expected) <= 3, "{kind} {pixel:?}");
      }
    }
  }
  // An image that names a file is never read.
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("sample.png");
  std::fs::write(&path, include_bytes!("../images/sample.png")).unwrap();
  let source = format!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"><image href="{}" width="4" height="3"/></svg>"#,
    path.display()
  );
  let pixels = svg_pixels(&svg_tree(&source, &Default::default()).unwrap(), 4, 3, None).unwrap();
  assert!(pixels.data().iter().all(|byte| *byte == 0));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn web_image_formats_are_enabled() {
  use image::ImageFormat;
  for format in [
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::Gif,
    ImageFormat::WebP,
    ImageFormat::Bmp,
    ImageFormat::Ico,
  ] {
    assert!(format.reading_enabled(), "{format:?}");
    assert!(format.writing_enabled(), "{format:?}");
  }
}

#[test]
fn avif_rejects_corrupt_data_and_respects_limits() {
  use omapp_runtime::render::raster::image::decode;
  let mut bytes = include_bytes!("../images/corrupt-base.avif").to_vec();
  assert!(decode(&bytes).is_ok());
  bytes[280] ^= 1;
  assert!(decode(&bytes).is_err() || cfg!(target_os = "macos"));
  for length in [0, 8, 64, 128] {
    assert!(decode(&bytes[..length]).is_err());
  }
  #[cfg(not(target_os = "macos"))]
  for allocation in [false, true] {
    let mut limits = image::Limits::default();
    if allocation {
      limits.max_alloc = Some(32);
    } else {
      limits.max_image_width = Some(2);
    }
    assert!(matches!(
      omapp_runtime::render::raster::image::avif::decode_avif(
        include_bytes!("../images/sample.avif"),
        limits
      ),
      Err(image::ImageError::Limits(_))
    ));
  }
}

#[test]
fn svg_and_bundled_images_load_through_the_host() {
  use omapp_runtime::{host::Host, jsc::Role, render::Page};
  use std::io::Write;
  let mut doc = Document::parse("<body><img></body>");
  let mut state = omapp_runtime::render::PageState::default();
  let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="12"><rect width="30" height="12"/></svg>"#;
  let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
  gzip.write_all(svg).unwrap();
  let svgz = gzip.finish().unwrap();
  for bytes in [svg.as_slice(), svgz.as_slice()] {
    omapp_runtime::dom_call(
      "dom.image",
      &json!([1, bytes]),
      &mut doc,
      &mut state,
      [640., 480.],
    )
    .unwrap();
    assert_eq!(decoded(&mut doc, &mut state), json!([30., 12.]));
    assert!(!state.media.images.contains_key(&1));
  }
  omapp_runtime::dom_call(
    "dom.image",
    &json!([1, b"not an image".as_slice()]),
    &mut doc,
    &mut state,
    [640., 480.],
  )
  .unwrap();
  assert!(decoded(&mut doc, &mut state).is_string());

  let directory = tempfile::tempdir().unwrap();
  let png = directory.path().join("sample.png");
  std::fs::write(&png, include_bytes!("../images/sample.png")).unwrap();
  let mut host = Host::default();
  host.update_app(|app| {
    std::sync::Arc::make_mut(&mut app.assets).insert("assets/sample.png".into(), png.clone())
  });
  host.store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body><img></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  host.store.borrow_mut().state(1).base = Some(url::Url::parse("omapp:///page-0.html").unwrap());
  let load = |host: &mut Host, source: &str| {
    host.call(Role::Renderer(1), "dom.imageURL", json!([1, source]))
  };
  let decoded = |host: &mut Host| {
    let started = std::time::Instant::now();
    loop {
      let results = host
        .call(Role::Renderer(1), "dom.decoded", json!([]))
        .unwrap();
      if let Some(result) = results.get(0) {
        return result[1].clone();
      }
      assert!(started.elapsed() < std::time::Duration::from_secs(60));
      std::thread::sleep(std::time::Duration::from_millis(1));
    }
  };
  assert!(load(&mut host, "assets/sample.png").unwrap().is_u64());
  assert!(
    !host.store.borrow().pages[&1].dirty
      && !host.store.borrow().pages[&1]
        .state
        .media
        .images
        .contains_key(&1)
  );
  assert_eq!(decoded(&mut host), json!([4, 3]));
  assert!(
    host.store.borrow().pages[&1].dirty
      && host.store.borrow().pages[&1]
        .state
        .media
        .images
        .contains_key(&1)
  );
  assert!(load(&mut host, "omapp:///assets/missing.png").is_err());
  assert!(load(&mut host, png.to_str().unwrap()).is_err());
  assert!(load(&mut host, url::Url::from_file_path(&png).unwrap().as_str()).is_err());
  host.store.borrow_mut().page_state_mut(1).unwrap().base =
    Some(url::Url::from_directory_path(directory.path()).unwrap());
  load(&mut host, "sample.png").unwrap();
  assert_eq!(decoded(&mut host), json!([4, 3]));
  load(&mut host, "missing.png").unwrap();
  assert!(decoded(&mut host).is_string());
}

#[test]
fn native_images_decode_and_encode() {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::jsc::JavaScriptCore::load().unwrap(),
    std::rc::Rc::default(),
    omapp_runtime::jsc::Role::Main,
  )
  .unwrap();
  let result = engine.eval(
        r#"(() => {
            const { nativeImage } = __omapp;
            const pixels = Buffer.from([0, 0, 255, 255, 0, 64, 0, 128, 255, 0, 0, 255, 0, 0, 0, 0]);
            const image = nativeImage.createFromBitmap(pixels, { width: 2, height: 2 });
            const copy = nativeImage.createFromBuffer(image.toPNG());
            const part = copy.crop({ x: 0, y: 1, width: 1, height: 1 });
            return JSON.stringify([
                image.toPNG().length > 0, copy.getSize(), [...copy.toBitmap()], [...part.toBitmap()],
                copy.resize({ width: 4 }).getSize(), [...copy.toJPEG(80).subarray(0, 2)],
                nativeImage.createFromBuffer(Buffer.from('no image')).isEmpty(),
                copy.resize({}) === copy, (() => { copy.toBitmap()[0] = 9; return copy.toBitmap()[0]; })(),
            ]);
        })()"#,
        "images",
    );
  assert_eq!(
    result.unwrap(),
    json!([
        true, {"width": 2, "height": 2},
        [0, 0, 255, 255, 0, 64, 0, 128, 255, 0, 0, 255, 0, 0, 0, 0], [255, 0, 0, 255],
        {"width": 4, "height": 4}, [255, 216], true, true, 0,
    ])
    .to_string()
  );
}
