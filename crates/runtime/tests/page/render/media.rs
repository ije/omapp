use super::*;

#[test]
#[ignore = "requires the macOS window server"]
fn canvases_draw_their_drawable_elements() {
  run_hidden(
    r#"
        await load('page.html');
        const frames = async (done, what) => {
            for (let n = 0; n < 60; n++) { await draw(); if (await run(done)) return; }
            fail(what + ': ' + JSON.stringify(await run('state()')));
        };
        const shot = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        await frames('paints > 0 && pixel(110, 50) === "255,0,0,255"', 'the element did not draw');
        const first = await run('state()');
        if (first.changed !== 'box,field' || first.empty !== '0,0,0,0') fail('first paint: ' + JSON.stringify(first));
        // The window shows the drawing of the canvas, not the boxes of its children.
        await frames('true', '');
        if (await shot(110, 50) !== '255,0,0' || await shot(10, 10) !== '255,255,255' || await shot(10, 40) !== '255,255,255') fail('window pixels: ' + [await shot(110, 50), await shot(10, 10), await shot(10, 40)].join(' '));
        await frames('at(110, 50) === "box" && at(10, 10) === "c"', 'the pointer misses the drawn element');
        const drawn = await run('state()');
        if (drawn.rect !== '100,40,50,30' || drawn.matrix !== '100,40' || drawn.plain !== 'InvalidStateError' || drawn.size !== '50,30') fail('geometry: ' + JSON.stringify(drawn));
        // A paint follows a change of the element, and no paint follows a frame without one.
        const paints = drawn.paints;
        await run('box.style.background = "rgb(0,128,0)"');
        await frames('pixel(110, 50) === "0,128,0,255"', 'the change did not draw');
        await draw(5);
        const settled = await run('state()');
        if (settled.paints !== paints + 1 || settled.changed !== 'box') fail('paints after a change: ' + (settled.paints - paints) + ' ' + settled.changed);
        await run('c.requestPaint()');
        await frames('paints === ' + (paints + 2), 'requestPaint did not paint');
        if ((await run('state()')).changed !== '') fail('requestPaint listed a changed element');
        // The drawn field takes the pointer and the keyboard, and what the user types paints.
        const input = body => MCP('input', { window: win.id, ...body });
        await input({ action: 'click', x: 110, y: 50 });
        await input({ action: 'click', x: 60, y: 85 });
        await frames('clicks === 1 && document.activeElement.id === "field"', 'the click missed the drawn field');
        await input({ action: 'type', text: 'ab' });
        await frames('field.value === "ab" && changed === "field"', 'typed text did not paint');
        // A clip leaves only a part of the element to the pointer.
        await run('c.updateElementGeometry(box, { canvasClip: { x: 100, y: 40, width: 20, height: 30 } })');
        await frames('at(110, 50) === "box" && at(130, 50) === "c"', 'the clip of the geometry');
        await run('c.clearElementGeometry(box)');
        await frames('at(110, 50) === "c"', 'cleared geometry still takes the pointer');
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'>\
             <canvas id=c width=200 height=100 content=drawable style='display:block;width:200px;height:100px'>\
             <div id=box drawable style='width:50px;height:30px;background:rgb(255,0,0)'></div>\
             <div id=plain style='width:50px;height:30px;background:rgb(0,0,255)'></div>\
             <input id=field drawable style='display:block;box-sizing:border-box;width:80px;height:20px;margin:0'></canvas>\
             <script>\
             var c = document.getElementById('c'), box = document.getElementById('box'), field = document.getElementById('field'), ctx = c.getContext('2d'), paints = 0, changed = null, clicks = 0;\
             box.onclick = () => clicks++;\
             var pixel = (x, y) => ctx.getImageData(x, y, 1, 1).data.join();\
             var at = (x, y) => document.elementFromPoint(x, y).id;\
             var state = () => { const r = box.getBoundingClientRect(), m = c.getElementTransform(box), size = c.getElementImageDefaultSize(box); let plain = ''; try { ctx.drawElementImage(document.getElementById('plain'), 0, 0); } catch (error) { plain = error.name; }\
               return { paints, changed, empty: pixel(10, 10), rect: [r.x, r.y, r.width, r.height].join(), matrix: m.e + ',' + m.f, plain, size: size.width + ',' + size.height }; };\
             c.onpaint = event => { paints++; changed = event.changedElements.map(element => element.id).join(); ctx.reset(); ctx.drawElementImage(box, 100, 40); ctx.drawElementImage(field, 20, 75); };\
             </script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_text_takes_its_decoration_from_css() {
  run_hidden(
    r#"
        await load('page.html');
        await draw();
        // Counts the dark device pixels of each 60 px row: plain text, an attribute, CSS, and text in a link,
        // whose underline stops at the edge of the image as in browsers.
        const ink = async top => (await win.webContents.capturePage({ x: 0, y: top, width: 300, height: 60 })).toBitmap().filter((value, index) => index % 4 === 0 && value < 128).length;
        const [plain, attribute, css, linked] = [await ink(0), await ink(60), await ink(120), await ink(180)];
        if (!(attribute > plain) || css !== attribute || linked !== plain) fail('underline ink: ' + [plain, attribute, css, linked].join());
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff'><style>svg{display:block}.u{text-decoration:underline}</style>\
             <svg width=300 height=60><text x=10 y=40 font-size=30>mmmm</text></svg>\
             <svg width=300 height=60><text x=10 y=40 font-size=30 text-decoration=underline>mmmm</text></svg>\
             <svg width=300 height=60><text x=10 y=40 font-size=30 class=u>mmmm</text></svg>\
             <a href='#x' style='text-decoration:underline;color:#000'><svg width=300 height=60><text x=10 y=40 font-size=30>mmmm</text></svg></a></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn video_frames_keep_the_boxes_around_them() {
  let clip = url::Url::from_file_path(
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/clip.mp4"),
  )
  .unwrap();
  let page = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("video.html");
  std::fs::write(
        &page,
        format!(
            "<body id=body style='margin:0'><div id=outer>\
             <video id=v src='{clip}' muted loop style='display:block;width:64px;height:48px'></video></div>\
             <p id=other>x</p></body>"
        ),
    )
    .unwrap();
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await win.loadFile({page:?});
            await run("globalThis.v = document.getElementById('v'); v.requestVideoFrameCallback(() => globalThis.playedFrame = true); v.play().catch(error => console.error(String(error))); 1");
            // Keep the sample that passed the check. The clip can loop before another read.
            const start = await appears(() => run('globalThis.playedFrame ? v.currentTime : 0'), t => t > 0.2, 'video playback');
            await step('video', async () => {{
                for (let frame = 0; frame < 10; frame++) {{
                    await draw();
                    await wait(30);
                }}
            }});
            console.log('PLAYED ' + start + ' ' + await run('v.currentTime'));
            console.log('VIDEO ' + await pixel(30, 20));
            "#
    ),
    &[("package.json", r#"{"features":["media"]}"#)],
  );
  let line = |name: &str| {
    text
      .lines()
      .find_map(|line| line.strip_prefix(name))
      .unwrap_or_else(|| panic!("{text}"))
      .trim()
      .to_owned()
  };
  let played: Vec<f64> = line("PLAYED")
    .split(' ')
    .map(|time| time.parse().unwrap())
    .collect();
  assert!(played[0] > 0.2 && played[1] != played[0], "{text}");
  assert_eq!(built(&text, "video"), [""; 0], "{text}");
  let video: Vec<u8> = line("VIDEO")
    .split(',')
    .map(|value| value.parse().unwrap())
    .collect();
  assert!(
    video[2] > 180 && (90..170).contains(&video[1]) && video[0] < 80,
    "the clip's orange frame shows: {video:?}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn video_cues_take_their_settings_and_tags_like_chrome() {
  let clip = url::Url::from_file_path(
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/clip.mp4"),
  )
  .unwrap();
  let page = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cues.html");
  std::fs::write(&page, format!("<body style='margin:0'><video id=v muted src='{clip}' style='display:block;width:320px;height:180px;background:#444'></video><script>
    const t = document.getElementById('v').addTextTrack('subtitles');
    t.mode = 'showing';
    for (const [text, settings] of [
      ['<b>Bold</b> top', {{ line: 0, position: 5, size: 40, align: 'start' }}],
      ['<i>Italic</i> mid', {{ line: 50, snapToLines: false, align: 'end' }}],
      ['Plain <u>under</u>', {{}}],
      ['Wrapped words in a narrow box', {{ line: 1, position: 75, size: 30 }}],
      ['Up two', {{ line: -3, position: 30, align: 'center' }}]
    ]) t.addCue(Object.assign(new VTTCue(0, 10, text), settings));
  </script></body>")).unwrap();
  // The box of the dark backgrounds and white text of each cue, in CSS pixels.
  let text = run_hidden(
    &format!(
      r#"await win.loadFile({page:?});
        const boxes = async () => {{
          const shot = await win.webContents.capturePage(), {{ width }} = shot.getSize(), scale = width / 400, bitmap = shot.toBitmap();
          return JSON.stringify(Object.entries({{ bold: [0, 0, 150, 30], wrapped: [150, 0, 320, 40], italic: [250, 80, 320, 110], up: [0, 130, 160, 165], plain: [100, 165, 250, 180] }}).map(([name, [left, top, right, bottom]]) => {{
            const found = [Infinity, Infinity, -Infinity, -Infinity];
            for (let y = top * scale; y < bottom * scale; y++)
              for (let x = left * scale; x < right * scale; x++) {{
                const at = (y * width + x) * 4, [b, g, r] = bitmap.subarray(at, at + 3);
                if (Math.max(r, g, b) < 50 || Math.min(r, g, b) > 220)
                  found.splice(0, 4, Math.min(found[0], x), Math.min(found[1], y), Math.max(found[2], x + 1), Math.max(found[3], y + 1));
              }}
            return [name, ...found.map(value => value / scale)].join(' ');
          }}));
        }};
        console.log('BOXES ' + await appears(boxes, value => !value.includes('Infinity'), 'the cues'));
        "#
    ),
    &[("package.json", r#"{"features":["media"]}"#)],
  );
  let boxes: Vec<String> = serde_json::from_str(
    text
      .lines()
      .find_map(|line| line.strip_prefix("BOXES "))
      .unwrap_or_else(|| panic!("{text}")),
  )
  .unwrap();
  // From Chrome 156 at a scale of 2. The left of the italic cue and the right of others follow the text width.
  for (found, chrome) in boxes.iter().zip([
    "bold 16 0 51 10.5",
    "wrapped 200 10.5 282.5 31.5",
    "italic 284.5 90 320 100.5",
    "up 82 148.5 110 159",
    "plain 137 169.5 183 180",
  ]) {
    let [found, chrome] = [found, chrome].map(|line| line.split(' ').collect::<Vec<_>>());
    assert_eq!(found[0], chrome[0]);
    for (value, expected) in found[1..].iter().zip(&chrome[1..]) {
      let [value, expected] = [value, expected].map(|value| value.parse::<f64>().unwrap());
      assert!(
        (value - expected).abs() <= 1.5,
        "{found:?} against {chrome:?}"
      );
    }
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn animated_images_play_their_frames_and_plays_in_img_and_css() {
  use base64::Engine;
  let gif =
    base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../images/animated.gif"));
  // The file shows red for 100 ms, green for 200 ms and half blue for 300 ms, in two plays.
  let text = run_hidden(
    r#"await load('animated.html');
        await run("document.querySelector('img').decode()");
        const seen = [[], []];
        for (const start = Date.now(); Date.now() - start < 2000;) {
          const bitmap = (await win.webContents.capturePage({ x: 5, y: 5, width: 1, height: 41 })).toBitmap();
          for (const [index, at] of [0, 160].entries()) {
            const color = [...bitmap.slice(at, at + 3)].join();
            if (seen[index].at(-1) !== color) seen[index].push(color);
          }
        }
        console.log('SEEN ' + JSON.stringify(seen));"#,
    &[(
      "animated.html",
      &format!(
        "<body style='margin:0'><img src='data:image/gif;base64,{gif}' style='display:block;width:40px;height:40px;image-rendering:pixelated'>\
         <div style='width:40px;height:40px;background:url(data:image/gif;base64,{gif});background-size:cover;image-rendering:pixelated'></div></body>"
      ),
    )],
  );
  let seen: Vec<Vec<String>> = serde_json::from_str(
    text
      .lines()
      .find_map(|line| line.strip_prefix("SEEN "))
      .unwrap_or_else(|| panic!("{text}")),
  )
  .unwrap();
  // BGR pixels.
  let play = ["0,0,255", "0,255,0", "255,0,0"];
  for colors in seen {
    let at: Vec<_> = (colors.iter())
      .map(|color| play.iter().position(|known| known == color).unwrap())
      .collect();
    // A slow capture can miss a frame, so count the frames between the ones it saw.
    let steps = at[0]
      + at
        .windows(2)
        .map(|pair| (pair[1] + 3 - pair[0]) % 3)
        .sum::<usize>();
    assert!(at.windows(2).all(|pair| pair[0] != pair[1]), "{text}");
    assert_eq!(steps, 5, "two plays, which end on the last frame: {text}");
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn video_cues_with_a_far_line_stop_at_the_edge_of_the_video() {
  let clip = url::Url::from_file_path(
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/clip.mp4"),
  )
  .unwrap();
  let page = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("far-cues.html");
  std::fs::write(&page, format!("<body style='margin:0'><video id=v muted src='{clip}' style='display:block;width:320px;height:180px;background:#444'></video><script>
    const tracks = [100, -100, 1e9, -1e9, 1e100, -1e100].map(line => {{
      const track = document.getElementById('v').addTextTrack('subtitles');
      track.addCue(Object.assign(new VTTCue(0, 10, 'Far words'), {{ line }}));
      return track;
    }});
    const show = index => tracks.forEach((track, at) => track.mode = at === index ? 'showing' : 'disabled');
  </script></body>")).unwrap();
  // Compare the bounds of the dark rows with Chrome 156 in CSS pixels.
  run_hidden(
    &format!(
      r#"await win.loadFile({page:?});
        const rows = async () => {{
          const shot = await win.webContents.capturePage({{ x: 0, y: 0, width: 320, height: 180 }}), {{ width, height }} = shot.getSize(), bitmap = shot.toBitmap(), found = [];
          for (let y = 0; y < height; y++)
            for (let x = 0; x < width; x++) {{
              const at = (y * width + x) * 4;
              if (Math.max(bitmap[at], bitmap[at + 1], bitmap[at + 2]) < 50) {{ found.push(y); break; }}
            }}
          return found.length ? [found[0] * 320 / width, (found.at(-1) + 1) * 320 / width] : null;
        }};
        const chrome = await run('devicePixelRatio') === 1
          ? [[170, 180], [0, 10], [162, 172], [8, 18], [0, 10], [0, 10]]
          : [[168, 178.5], [1.5, 12], [169, 179.5], [0.5, 11], [0, 10.5], [0, 10.5]];
        for (const [index, expected] of chrome.entries()) {{
          await run('show(-1)');
          await appears(rows, value => !value, 'the video without cues');
          await run(`show(${{index}})`);
          const actual = await appears(rows, value => value, 'the cue ' + index);
          if (actual.some((y, i) => Math.abs(y - expected[i]) > 1.5))
            fail('cue ' + index + ' at ' + actual + ' against Chrome ' + expected);
        }}
        "#
    ),
    &[("package.json", r#"{"features":["media"]}"#)],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn filtered_svg_gradients_keep_their_tile_seams_when_their_layer_moves() {
  // The dither of an offset gradient starts again at each tile seam, which is 311 device pixels below the top
  // of the SVG. The seam belongs to the layer, so the same pixels show after a move: a scroll of the page, a
  // scroll around a fixed box, and a transform of a box with `will-change`.
  let svg = "<svg width=390 height=300 style='display:block'>\
             <linearGradient id=g x2=1 y2=1><stop stop-color='#123456'/><stop offset=1 stop-color='#f0a060'/></linearGradient>\
             <filter id=f x=0 y=0 width=1 height=1><feOffset dx=2 dy=2 /></filter>\
             <rect width=390 height=300 fill='url(#g)' filter='url(#f)'/></svg>";
  let page = |style: &str| {
    format!(
      "<body style='margin:0;background:#fff;height:2000px'><div id=b style='{style}'>{svg}</div></body>"
    )
  };
  run_hidden(
    r#"const shot = async y => (await win.webContents.capturePage({ x: 0, y, width: 390, height: 160 })).toBitmap();
        for (const [name, move, y] of [
            ['page.html', 'scrollTo(0, 30)', 70],
            ['fixed.html', 'scrollTo(0, 30)', 100],
            ['moved.html', "b.style.transform = 'translateY(-30px)'", 70],
        ]) {
            await load(name);
            await draw(2);
            const before = await shot(100);
            await run(move);
            await draw(2);
            if (Buffer.compare(before, await shot(y))) fail(name + ' drew other pixels after the move');
        }"#,
    &[
      ("page.html", &page("margin-top:100px")),
      ("fixed.html", &page("position:fixed;top:100px")),
      (
        "moved.html",
        &page("margin-top:100px;will-change:transform"),
      ),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn images_far_from_the_view_draw_again_after_a_scroll_back() {
  use base64::Engine;
  let png =
    base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../images/sample.png"));
  // The first image loses its tile far down the page, and decodes again on the way back.
  run_hidden(
    r#"await load('page.html');
        const look = async () => [...(await win.webContents.capturePage({ x: 20, y: 20, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        await appears(look, value => value === '32,128,224', 'the image');
        for (const y of [1000, 3000, 6000]) { await run(`scrollTo(0, ${y})`); await draw(); }
        for (const y of [2000, 600, 0]) { await run(`scrollTo(0, ${y})`); await draw(); }
        await appears(look, value => value === '32,128,224', 'the image after the scroll back');"#,
    &[(
      "page.html",
      &format!(
        "<body style='margin:0;background:#fff;height:8000px'><img src='data:image/png;base64,{png}' style='display:block;width:40px;height:30px'></body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn animated_images_play_in_masks_border_images_markers_and_content() {
  use base64::Engine;
  let gif =
    base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../images/animated.gif"));
  // The file shows red, green and half blue frames. Each row is 50px high: a luminance mask, a border image, a list
  // marker and a `content` image. Each must show more than one frame.
  let text = run_hidden(
    r#"await load('animated.html');
        // The colors of each row, from one capture: the file plays only 1.2 s, so a slow machine must not miss frames.
        const look = async () => {
          const image = await win.webContents.capturePage({ x: 0, y: 0, width: 50, height: 200 });
          const bitmap = image.toBitmap(), row = image.getSize().width * image.getSize().height;
          const colors = [new Set(), new Set(), new Set(), new Set()];
          for (let at = 0; at < bitmap.length; at += 4) colors[Math.floor(at / row)].add(bitmap[at + 2] + ',' + bitmap[at + 1] + ',' + bitmap[at]);
          return colors.map(set => (set.delete('255,255,255'), [...set].sort().join(' ')));
        };
        await appears(async () => (await look())[3], value => value !== '', 'the content image');
        const seen = [new Set(), new Set(), new Set(), new Set()];
        for (const start = Date.now(); Date.now() - start < 1200;) {
          for (const [row, colors] of (await look()).entries()) seen[row].add(colors);
        }
        console.log('SEEN ' + JSON.stringify(seen.map(set => set.size)));"#,
    &[(
      "animated.html",
      &format!(
        "<body style='margin:0;background:#fff'><style>div,ul{{height:50px;margin:0}}\
         .m,.b{{margin-bottom:10px}}.m{{width:40px;height:40px;background:#000;mask:url(data:image/gif;base64,{gif}) 0 0 / 100% 100% luminance}}\
         .b{{width:20px;height:20px;border:10px solid;border-image:url(data:image/gif;base64,{gif}) 2 fill / 10px}}\
         ul{{padding:0 0 0 20px;font:20px/20px sans-serif;color:#fff;list-style-image:url(data:image/gif;base64,{gif})}}\
         .c::before{{content:url(data:image/gif;base64,{gif})}}</style>\
         <div class=m></div><div class=b></div><ul><li>x</li></ul><div class=c></div></body>"
      ),
    )],
  );
  let seen: Vec<usize> = serde_json::from_str(
    text
      .lines()
      .find_map(|line| line.strip_prefix("SEEN "))
      .unwrap_or_else(|| panic!("{text}")),
  )
  .unwrap();
  assert!(seen.iter().all(|&count| count > 1), "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvas_frames_that_change_a_small_area_show_all_changes() {
  // Each frame moves a square, and the atlas writes only the changed area into the tile of an old frame.
  let text = run_hidden(
    r#"await load('canvas.html');
        await run(`const c = document.getElementById('c').getContext('2d'); let x = 0;
          globalThis.step = () => { c.fillStyle = 'blue'; c.fillRect(x, 10, 10, 10); x += 10; c.fillStyle = 'red'; c.fillRect(x, 10, 10, 10); }; 0`);
        for (let frame = 0; frame < 15; frame++) {
          await run('step()');
          await draw();
        }
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).join();
        console.log('PIXELS ' + [await pixel(5, 15), await pixel(135, 15), await pixel(145, 15), await pixel(155, 15), await pixel(155, 25)].join(' '));"#,
    &[(
      "canvas.html",
      "<body style='margin:0'><canvas id=c width=200 height=40 style='display:block;background:blue'></canvas></body>",
    )],
  );
  let pixels: Vec<_> = text
    .lines()
    .find_map(|line| line.strip_prefix("PIXELS "))
    .unwrap_or_else(|| panic!("{text}"))
    .split(' ')
    .collect();
  assert_eq!(
    pixels,
    ["255,0,0", "255,0,0", "255,0,0", "0,0,255", "255,0,0"],
    "BGR pixels: blue where the square was, red where it is: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvases_keep_the_ratio_of_their_attributes() {
  let text = run_hidden(
    &format!(
      r#"{RECTS}
            await load('canvas.html');
            await run("const x = document.getElementById('p').getContext('2d'); x.fillStyle = 'red'; x.fillRect(0, 0, 40, 20);\
                createImageBitmap(new OffscreenCanvas(50, 40)).then(bitmap => document.getElementById('b').getContext('bitmaprenderer').transferFromImageBitmap(bitmap))");
            await new Promise(resolve => setTimeout(resolve, 100));
            await draw();
            console.log('RECTS ' + await rects());
            const pixel = async (x, y) => [...(await win.webContents.capturePage({{ x, y, width: 1, height: 1 }})).toBitmap()].slice(0, 3).join();
            const [x, y] = JSON.parse(await run("(r => JSON.stringify([r.x, r.y]))(document.getElementById('p').getBoundingClientRect())"));
            console.log('PADDING ' + await pixel(x + 8, y + 8) + ' ' + await pixel(x + 16, y + 16) + ' ' + await pixel(x + 16, y + 52));
            "#
    ),
    &[(
      "canvas.html",
      "<body style='margin:0'><style>.w{display:flow-root;width:400px}</style>\
             <div class=w><canvas id=p width=40 height=20 style='display:block;padding:10px;border:4px solid black;background:blue;width:80px;height:auto'></canvas></div>\
             <div class=w><canvas id=a width=200 height=100 style='display:block;width:100%;height:auto'></canvas></div>\
             <div class=w style='width:100px'><canvas id=m width=200 height=100 style='display:block;max-width:100%;height:auto'></canvas></div>\
             <div class=w><canvas id=r width=200 height=100 style='display:block;width:100px;height:auto;aspect-ratio:1/1'></canvas></div>\
             <div class=w><canvas id=n width=200 height=100 style='display:block;width:100px;height:auto;aspect-ratio:auto 1/1'></canvas></div>\
             <div class=w><canvas id=d style='display:block;width:100%;height:auto'></canvas></div>\
             <div class=w style='display:flex'><canvas id=f width=200 height=100 style='width:100%;height:auto'></canvas></div>\
             <div class=w style='display:grid;grid-template-columns:300px'><canvas id=g width=200 height=100 style='width:100%;height:auto'></canvas></div>\
             <div class=w><canvas id=h width=200 height=100 style='display:block;height:50px'></canvas></div>\
             <div class=w><canvas id=b width=200 height=100 style='display:block;width:100px;height:auto'></canvas></div>\
             </body>",
    )],
  );
  let rects = rects(&text);
  for (id, rect) in [
    ("a", "0,0,400,200"),
    ("m", "0,0,100,50"),
    ("r", "0,0,100,100"),
    ("n", "0,0,100,50"),
    ("d", "0,0,400,200"),
    ("f", "0,0,400,200"),
    ("g", "0,0,300,150"),
    ("h", "0,0,100,50"),
    ("b", "0,0,100,50"),
    ("p", "0,0,108,68"),
  ] {
    assert_eq!(rects[id], rect, "canvas {id}, as in Chrome: {text}");
  }
  let padding: Vec<_> = text
    .lines()
    .find_map(|line| line.strip_prefix("PADDING "))
    .unwrap_or_else(|| panic!("{text}"))
    .split(' ')
    .collect();
  assert_eq!(
    padding,
    ["255,0,0", "0,0,255", "0,0,255"],
    "the drawing fills the content box, not the padding: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn failed_images_show_their_alt_text_like_chrome() {
  let (text, rects) = picture_rects(
    "alt.html",
    "<body style='margin:0;font:16px/18px sans-serif'><style>.w{width:300px}.g{display:grid;grid-template-columns:min-content}</style>\
         <div class=w><img id=a0 src='missing.png' alt='Hello'></div>\
         <div class=w><img id=a1 src='missing.png' alt='Hello' width=120 height=40 style='width:90px'></div>\
         <div class=w><img id=a2 src='missing.png' alt='Hello' width=150 height=40 style='display:block'></div>\
         <div class=w><img id=a3 src='missing.png' alt=''></div><div class=w><img id=a4 src='missing.png'></div>\
         <div class=w><img id=a5 src='missing.png' width=60></div><div class=w><img id=a6 src='missing.png' width=60 height=30></div>\
         <div class=w><img id=a7 src='missing.png' alt='' width=60 height=30></div><div class=w><img id=a8 alt='Hello'></div>\
         <div class=w><img id=w0 src='missing.png' alt='Hello'><img id=w1 src='missing.png' alt='Hello'></div>\
         <div class=w><img id=a9 src='missing.png' alt='Hello' width=120 height=40 style='display:inline-block'></div>\
         <div class=w style='width:60px'>x <img id=a10 src='missing.png' alt='Hello world again'></div>\
         <div class='w g' style='grid-template-columns:min-content 1fr'><img id=g0 src='missing.png' alt='Hello world'><i>z</i></div>\
         <div class='w g' style='grid-template-columns:min-content 1fr'><span id=g1>Hello world</span><i>z</i></div>\
         <div class='w g'><img id=g2 src='missing.png' alt='a verylongword'></div><div class='w g'><span id=g3>a verylongword</span></div>\
         <div class='w g' style='grid-template-columns:max-content'><img id=g4 src='missing.png' alt='Hello world'></div>\
         <div class='w g' style='grid-template-columns:max-content'><span id=g5>Hello world</span></div>\
         <div class='w g'><img id=g6 src='missing.png' alt='Hello world' style='white-space:nowrap'></div>\
         <div class=w style='width:40px'><img id=a11 src='missing.png' alt='Hello world'></div></body>",
  );
  let width = |id: &str| rects[id].split(',').nth(2).unwrap().parse::<f32>().unwrap();
  assert!(width("a0") > 40., "alt text: {text}");
  assert!(rects["a0"].ends_with(",18"), "one line high: {text}");
  for id in ["a1", "a8"] {
    assert_eq!(width(id), width("a0"), "{id} ignores its size: {text}");
  }
  for (id, rect) in [
    ("a2", "0,0,150,40"),
    ("a4", "0,0,16,16"),
    ("a5", "0,0,16,16"),
    ("a6", "0,0,60,30"),
    ("a7", "0,0,60,30"),
    ("a9", "0,0,120,40"),
  ] {
    assert_eq!(rects[id], rect, "{id}, as in Chrome: {text}");
  }
  assert!(rects["a3"].ends_with(",0,0"), "empty alt text: {text}");
  assert!(
    rects["w1"].starts_with(&format!("{},0,", width("w0"))),
    "inline after inline: {text}"
  );
  let height = |id: &str| rects[id].split(',').nth(3).unwrap().parse::<f32>().unwrap();
  assert!(
    rects["a10"].starts_with("0,18,60,") && height("a10") >= 36.,
    "long alt text wraps in its line: {text}"
  );
  for (id, word, high) in [("g0", "g1", 52.), ("g2", "g3", 36.)] {
    assert_eq!(
      width(id),
      width(word),
      "{id} is as wide as its longest word: {text}"
    );
    assert_eq!(
      height(id),
      high,
      "{id} text goes below the icon only when its first word doesn't fit beside it: {text}"
    );
  }
  assert!(
    (width("g4") - width("g5") - 16.).abs() < 0.02 && height("g4") == 18.,
    "the max-content width holds the icon: {text}"
  );
  assert!(
    (width("g6") - width("g5")).abs() < 0.02 && height("g6") == 18.,
    "the icon doesn't widen the min-content width of text that can't wrap: {text}"
  );
  assert_eq!(
    rects["a11"], "0,0,40,52",
    "an image wider than its line stays on it: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn images_that_fail_after_a_frame_show_their_alt_text() {
  let page = "<body style='margin:0;font:16px/18px sans-serif'><style>.w{width:300px}.g{display:grid;grid-template-columns:min-content}</style>\
         <div class=w><img id=a0 src='PICTURE' alt='Hello'></div><div class=w><img id=a1 src='missing.png' alt='Hello'></div>\
         <div class=w><img id=a2 alt='Hello'></div><div class='w g'><img id=g0 src='PICTURE' alt='a verylongword'></div><div class='w g'><span id=g1>a verylongword</span></div>\
         <div class='w g'><input id=s0 type=Submit></div><div class='w g'><input id=s1 type=submit></div></body>";
  let text = run_hidden(
        &format!(
            "{RECTS}{STEPS} const server = __omapp.http
                .createServer((request, response) => setTimeout(() => {{ response.statusCode = 404; response.end(); }}, 300))
                .listen(0, '127.0.0.1');
            const slow = 'http://127.0.0.1:' + server.address().port + '/x.png';
            await load('late.html');
            await run(`Promise.all([...document.querySelectorAll('img')].map(image => image.decode().catch(() => {{}})))`);
            await new Promise(resolve => setTimeout(resolve, 100));
            await draw();
            await run(`document.getElementById('a2').setAttribute('src', '${{slow}}')`);
            await draw();
            await run(`Promise.all(['a0', 'a2', 'g0'].map(id => {{
                const image = document.getElementById(id);
                if (id !== 'a2') image.setAttribute('src', 'missing.png');
                return image.decode().catch(() => {{}});
            }}))`);
            await new Promise(resolve => setTimeout(resolve, 100));
            await draw();
            console.log('RECTS ' + await rects());
            await step('other', () => run(`document.getElementById('s1').value = 'Go'`));"
        ),
        &[("late.html", &page.replace("PICTURE", PICTURE))],
    );
  let other = built(&text, "other");
  assert!(
    !other.contains(&"a0") && !other.contains(&"g0"),
    "{other:?}"
  );
  let rects = rects(&text);
  assert_eq!(
    rects["a0"], rects["a1"],
    "alt text after the picture: {text}"
  );
  assert_eq!(
    rects["a2"], rects["a1"],
    "alt text after a first frame without the picture: {text}"
  );
  let width = |id: &str| rects[id].split(',').nth(2).unwrap().parse::<f32>().unwrap();
  assert_eq!(
    width("g0"),
    width("g1"),
    "no size from the old picture: {text}"
  );
  assert!(
    width("s0") > 20. && width("s0") == width("s1"),
    "Submit label: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn videos_without_frames_take_the_ratio_of_their_attributes_like_chrome() {
  run_hidden(
    r#"
        await load('video.html');
        // The attributes are an `aspect-ratio: auto 20 / 10` hint, which author styles replace. Like Chrome, a video without a
        // frame has no natural size, so `auto 1/1` takes the ratio 1/1.
        const heights = JSON.parse(await run(`JSON.stringify([...document.querySelectorAll('video')].map(v => v.getBoundingClientRect().height))`));
        if (heights[0] !== 10 || heights[1] !== 100) fail('heights: ' + heights);
        "#,
    &[(
      "video.html",
      "<body style='margin:0'><video width=20 height=10 style='height:auto'></video>\
             <video width=20 height=10 style='width:100px;height:auto;aspect-ratio:auto 1/1'></video>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn videos_and_frames_without_a_natural_size_fill_the_line_with_a_ratio_like_chrome() {
  let (text, rects) = picture_rects(
    "fill.html",
    "<body style='margin:0'><style>.w{display:flow-root;width:400px}</style>\
         <div class=w><video id=a style='aspect-ratio:2'></video></div>\
         <div class=w><video id=b style='aspect-ratio:2;padding:10px;border:5px solid'></video></div>\
         <div class=w><video id=c style='aspect-ratio:2;max-width:250px'></video></div>\
         <div class=w><video id=d style='aspect-ratio:2;margin:0 20px'></video></div>\
         <div class=w><div style='float:left'><video id=e style='aspect-ratio:2'></video></div></div>\
         <div class=w style='display:flex'><div style='width:100px;flex:none'></div><video id=f style='aspect-ratio:2'></video></div>\
         <div class=w style='display:grid;grid-template-columns:150px'><video id=g style='aspect-ratio:2'></video></div>\
         <div class=w><iframe id=h style='aspect-ratio:2'></iframe></div>\
         <div class=w><object id=i style='aspect-ratio:1'></object></div>\
         <div class=w><video id=j width=100></video></div><div class=w><video id=k height=50></video></div>\
         <div class=w><video id=l></video></div></body>",
  );
  for (id, rect) in [
    ("a", "0,0,400,200"),
    ("b", "0,0,400,215"),
    ("c", "0,0,250,125"),
    ("d", "20,0,360,180"),
    ("e", "0,15.5,0,0"),
    ("f", "100,0,400,200"),
    ("g", "0,0,150,75"),
    ("h", "0,0,400,202"),
    ("i", "0,0,400,400"),
    ("j", "0,0,100,150"),
    ("k", "0,0,300,50"),
    ("l", "0,0,300,150"),
  ] {
    assert_eq!(rects[id], rect, "{id}, as in Chrome: {text}");
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn images_take_object_position_and_image_rendering_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('images.html');
        const red = c => c[0] > 230 && c[1] < 20 && c[2] < 20, blue = c => c[2] > 230 && c[0] < 20 && c[1] < 20;
        // contain, left: the whole image sits at the left of the box.
        let [left, right, rest] = [await pixel(5, 20), await pixel(35, 20), await pixel(60, 20)];
        if (!red(left) || !blue(right) || rest[0] !== 221) fail('contain left: ' + left + ' ' + right + ' ' + rest);
        // none, right 5px bottom 0px: the 2x2 image sits 5px from the right.
        [rest, left] = [await pixel(192, 38), await pixel(193, 38)];
        if (rest[0] !== 221 || !red(left)) fail('none right: ' + rest + ' ' + left);
        // pixelated: texels keep hard edges.
        [left, right] = [await pixel(31, 70), await pixel(32, 70)];
        if (!red(left) || !blue(right)) fail('pixelated: ' + left + ' ' + right);
        // smooth: edges repeat the edge texel, as in Chrome, and don't fade out.
        [left, right] = [await pixel(100, 70), await pixel(163, 70)];
        if (!red(left) || !blue(right)) fail('smooth edges: ' + left + ' ' + right);
        "#,
    &[(
      "images.html",
      "<style>body{margin:0}img{display:block;background:#ddd}</style>\
             <div style='display:flex'><img src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAwPCfCUQyMAAAFQcCATPcN/oAAAAASUVORK5CYII=' style='width:100px;height:40px;object-fit:contain;object-position:left'>\
             <img src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAwPCfCUQyMAAAFQcCATPcN/oAAAAASUVORK5CYII=' style='width:100px;height:40px;object-fit:none;object-position:right 5px bottom 0px'></div>\
             <div style='display:flex'><img src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAwPCfCUQyMAAAFQcCATPcN/oAAAAASUVORK5CYII=' style='width:64px;height:32px;image-rendering:pixelated'>\
             <img src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAwPCfCUQyMAAAFQcCATPcN/oAAAAASUVORK5CYII=' style='margin-left:36px;width:64px;height:32px'></div>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_svgs_draw_with_attribute_names_that_xml_rejects() {
  run_hidden(
    r#"
        await load('page.html');
        for (let index = 0; index < 5; index++) {
          const pixel = [...(await win.webContents.capturePage({ x: index * 40 + 10, y: 10, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
          if (pixel !== '255,0,0') fail(index + ': ' + pixel);
        }
        "#,
    &[(
      "page.html",
      &format!(
        "<!doctype html><body style='margin:0;background:#fff'><style>svg{{position:absolute;top:0;width:20px;height:20px}}</style>{}</body>",
        [
          ("@click='open = !open'", ""),
          ("class=a :class='{b: open}'", ""),
          ("x-on:click='a' x-transition:enter='b'", ""),
          ("", "@click.away='a' x-on:click='b' class=c :class='d' 1a='e'"),
          ("xml:space=preserve xmlns:own='urn:own' own:name=a", "xlink:title=a own:name=b"),
        ]
        .iter()
        .enumerate()
        .map(|(at, (svg, path))| format!(
          "<svg {svg} style='left:{}px' viewBox='0 0 20 20'><path {path} fill='red' d='M0 0h20v20H0z'/></svg>",
          at * 40
        ))
        .collect::<String>()
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_grid_items_size_by_their_view_box_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        console.log('SIZES ' + await run("[...'abcde'].map(id => { const r = document.getElementById(id).getBoundingClientRect(); return r.width + 'x' + r.height }).join(' ')"));
        "#,
    &[(
      "t.html",
      "<body style='margin:0'><style>.g{display:grid;grid-template-columns:auto 1fr}</style>\
             <div class=g><svg id=a viewBox='-50 -50 100 100' style='width:128px;height:auto'><circle r='40'/></svg><div>x</div></div>\
             <div class=g><svg id=b viewBox='0 0 100 50' style='width:60px'></svg></div>\
             <div class=g><svg id=c viewBox='0 0 100 50' width=40></svg></div>\
             <div class=g><svg id=d viewBox='0 0 100 50' style='height:10px'></svg></div>\
             <div class=g><svg id=e width=30 height=20></svg></div></body>",
    )],
  );
  let sizes = text
    .lines()
    .find_map(|line| line.strip_prefix("SIZES "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's values: the CSS size and the view box ratio give the other side.
  assert_eq!(sizes, "128x128 60x30 40x20 20x10 30x20");
}

#[test]
#[ignore = "requires the macOS window server"]
fn srcset_densities_size_images_like_chrome() {
  let (text, rects) = picture_rects(
    "srcset.html",
    "<body style='margin:0'><style>img{display:block}</style><div class=w><img id=x srcset='PICTURE 2x'></div>\
     <div class=w><img id=w srcset='PICTURE 100w' sizes='(min-width: 1px) 20px, 5px'></div>\
     <div class=w><picture><source srcset='PICTURE 4x'><img id=p src='missing.png'></picture></div>\
     <div class=w><img id=s src='PICTURE' srcset='PICTURE 0.5x'></div></body>",
  );
  for (id, rect) in [
    ("x", "0,0,25,20"),
    ("w", "0,0,10,8"),
    ("p", "0,0,12.5,10"),
    ("s", "0,0,50,40"),
  ] {
    assert_eq!(rects[id], rect, "{id}: {text}");
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn changing_the_density_of_a_decoded_image_updates_its_sibling_immediately() {
  run_hidden(
    r#"
      await load('density.html');
      await run("document.querySelector('img').decode()");
      const sizes = await run(`(() => {
        const image = document.querySelector('img'), source = image.currentSrc;
        return [2, 4, 1, 4].map(density => {
          image.srcset = source + ' ' + density + 'x';
          return [image.naturalWidth, image.getBoundingClientRect().width, image.nextElementSibling.getBoundingClientRect().x].join(',');
        }).join(' ');
      })()`);
      if (sizes !== '25,25,25 12,12.5,12.5 50,50,50 12,12.5,12.5') fail(sizes);
      await run("document.querySelector('img').decode()");
      await draw();
    "#,
    &[(
      "density.html",
      &format!(
        "<!doctype html><body style='margin:0;display:flex'><img style='align-self:start' srcset='{PICTURE} 2x'><i></i></body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvas_font_kerning_stretch_and_caps_shape_text_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const result = await run('result');
        if (result !== 'ok') fail(result);
        "#,
    &[(
      "page.html",
      r#"<body><script>
        const check = (got, want, what) => { if (JSON.stringify(got) !== JSON.stringify(want)) throw Error(what + ': ' + JSON.stringify(got)); };
        try {
        const x = document.createElement('canvas').getContext('2d'); x.font = '20px serif';
        const width = () => x.measureText('AVAWAY To').width, base = width();
        x.fontKerning = 'none'; x.fontKerning = 'bogus'; check([x.fontKerning, x._state.usedFont], ['none', 'nokern 20px serif'], 'kerning');
        check(Math.abs(width() - 118.31) < 0.1, true, 'width without kerning ' + width());
        x.fontKerning = 'normal'; check(width(), base, 'normal kerning');
        x.fontVariantCaps = 'all-small-caps'; check([x.font, width() < base], ['20px serif', true], 'all small caps');
        x.fontVariantCaps = 'small-caps'; check(x.font, 'small-caps 20px serif', 'small caps in the font');
        x.fontStretch = 'condensed'; x.fontStretch = 'CONDENSED'; check([x.fontStretch, x.font], ['condensed', 'small-caps 20px serif'], 'stretch');
        x.font = 'condensed 20px serif'; check([x.fontStretch, x.fontVariantCaps, width()], ['condensed', 'normal', base], 'the font sets both');
        x.textRendering = 'optimizeSpeed'; x.textRendering = 'optimizespeed'; check(x.textRendering, 'optimizeSpeed', 'text rendering');
        window.result = 'ok';
        } catch (error) { window.result = String(error); }
        </script></body>"#,
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvas_text_follows_direction_and_spacing_units_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const result = await run('result');
        if (result !== 'ok') fail(result);
        "#,
    &[(
      "page.html",
      r#"<body><canvas id=r dir=rtl width=100 height=50></canvas><canvas id=l width=100 height=50></canvas><script>
        const check = (got, want, what) => { if (JSON.stringify(got) !== JSON.stringify(want)) throw Error(what + ': ' + JSON.stringify(got)); };
        try {
        for (const [id, left] of [['r', true], ['l', false]]) {
        const context = document.getElementById(id).getContext('2d'); context.font = '20px sans-serif';
        check(context.measureText('abc').actualBoundingBoxLeft > 20, left, id + ' start');
        context.textAlign = 'end'; check(context.measureText('abc').actualBoundingBoxLeft > 20, !left, id + ' end');
        context.direction = 'ltr'; check(context.measureText('abc').actualBoundingBoxLeft > 20, true, id + ' ltr end');
        context.direction = 'bogus'; context.textAlign = 'bogus'; check([context.direction, context.textAlign], ['ltr', 'end'], 'bad values');
        }
        const rtl = document.getElementById('r').getContext('2d'); rtl.fillStyle = '#000'; rtl.font = '20px sans-serif'; rtl.fillText('III', 50, 30);
        const ink = [...rtl.getImageData(0, 0, 100, 50).data].some((value, index) => index % 4 === 3 && value && (index / 4) % 100 > 50);
        check(ink, false, 'rtl start draws left of x');
        // As in Chrome 156, `rtl` orders the runs of bidirectional text from the right.
        const draw = (direction, value) => {
          const context = Object.assign(document.createElement('canvas'), { width: 200, height: 50 }).getContext('2d');
          Object.assign(context, { font: '24px sans-serif', direction, textAlign: 'left' });
          context.fillText(value, 10, 35);
          return String(context.getImageData(0, 0, 200, 50).data);
        };
        check([draw('rtl', 'ab \u05d0\u05d1') === draw('ltr', '\u05d0\u05d1 ab'), draw('rtl', 'ab \u05d0\u05d1') === draw('ltr', 'ab \u05d0\u05d1')], [true, false], 'bidi order');
        const text = document.createElement('canvas').getContext('2d'); text.font = '20px sans-serif';
        const base = text.measureText('abc').width, grown = value => { text.letterSpacing = '0px'; text.letterSpacing = value; return [text.letterSpacing, Math.round(text.measureText('abc').width - base)]; };
        check([grown('1em'), grown('1rem'), grown('2pt'), grown('1.25PX'), grown('1e1px'), grown('1in'), grown('-2px')], [['1em', 60], ['1rem', 60], ['2pt', 8], ['1.25px', 4], ['10px', 30], ['1in', 288], ['-2px', -6]], 'letterSpacing units');
        check([grown('10%'), grown(' 3px'), grown('calc(1px + 1px)')], [['0px', 0], ['0px', 0], ['0px', 0]], 'bad letterSpacing');
        // As in Chrome 156: font units are of the glyphs of the context font, and viewport and line units are 0.
        const near = (value, glyph, key) => { const got = grown(value)[1]; text.letterSpacing = '0px'; return Math.abs(got - 3 * text.measureText(glyph)[key]) <= 1; };
        check([near('1ex', 'x', 'actualBoundingBoxAscent'), near('1ch', '0', 'width'), near('1cap', 'H', 'actualBoundingBoxAscent'), near('1rch', '0', 'width')], [true, true, true, true], 'font units');
        check([grown('2vw'), grown('1dvh'), grown('1lh'), grown('1cqw')], [['2vw', 0], ['1dvh', 0], ['1lh', 0], ['1cqw', 0]], 'viewport units');
        text.letterSpacing = '1em'; text.font = '40px sans-serif'; const wide = text.measureText('abc').width; text.letterSpacing = '0px';
        check(Math.round(wide - text.measureText('abc').width), 120, 'em follows the font');
        window.result = 'ok';
        } catch (error) { window.result = String(error); }
        </script></body>"#,
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvas_text_strokes_join_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const ink = await run('ink');
        // Chrome 156 gives miter 4495, round 4392 and bevel 4264, and a miter limit of 1 bevels.
        const want = { miter10: 4495, round10: 4392, bevel10: 4264, miter1: 4264 };
        for (const [key, value] of Object.entries(want))
          if (Math.abs(ink[key] - value) > value * 0.03) fail(key + ': ' + JSON.stringify(ink));
        if (!(ink.miter10 > ink.round10 && ink.round10 > ink.bevel10 && ink.miter1 === ink.bevel10)) fail(JSON.stringify(ink));
        "#,
    &[(
      "page.html",
      r#"<body><script>
        window.ink = {};
        for (const [join, limit] of [['miter', 10], ['miter', 1], ['round', 10], ['bevel', 10]]) {
          const context = Object.assign(document.createElement('canvas'), { width: 200, height: 200 }).getContext('2d');
          Object.assign(context, { font: '700 100px Helvetica', lineWidth: 16, lineJoin: join, miterLimit: limit });
          context.strokeText('V', 50, 140);
          const data = context.getImageData(0, 0, 200, 200).data;
          let sum = 0;
          for (let index = 3; index < data.length; index += 4) sum += data[index];
          window.ink[join + limit] = Math.round(sum / 255);
        }
        </script></body>"#,
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn canvas_images_drop_their_pixels_and_draw_again_after_their_tile_goes() {
  run_hidden(
    r#"
        await load('page.html');
        // [red, green, blue] at one CSS pixel.
        const at = async (x, y) => { const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap(); return [bytes[2], bytes[1], bytes[0]].join(); };
        const red = '255,0,0', green = '0,128,0';
        const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
        await appears(() => at(50, 50), value => value === red, 'the canvas');
        // The image drops its pixels in the timer frame, so a later draw changes only its part of the tile.
        await wait(700); await draw(); await wait(100);
        await run(`document.querySelector('canvas').getContext('2d').fillRect(0, 0, 10, 10)`);
        await appears(async () => [await at(5, 5), await at(50, 50)].join(' '), value => value === green + ' ' + red, 'the change');
        // Out of view the tile goes, and back in view the image comes again from the canvas.
        await wait(700); await draw();
        await run('scrollTo(0, 1500)'); await draw(); await wait(1500);
        await run('scrollTo(0, 0)');
        await appears(async () => [await at(5, 5), await at(50, 50)].join(' '), value => value === green + ' ' + red, 'the canvas again');
        "#,
    &[(
      "page.html",
      r#"<body style="margin:0;height:3000px"><canvas width=300 height=100 style="display:block"></canvas><script>
        const context = document.querySelector('canvas').getContext('2d');
        context.fillStyle = 'red'; context.fillRect(0, 0, 300, 100); context.fillStyle = 'green';
        </script></body>"#,
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn images_draw_in_every_frame_and_capture() {
  use base64::Engine;
  let encode = |width, height| {
    let mut bytes = Vec::new();
    image::RgbImage::from_pixel(width, height, image::Rgb([0, 0, 255]))
      .write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
      )
      .unwrap();
    format!(
      "data:image/png;base64,{}",
      base64::engine::general_purpose::STANDARD.encode(bytes)
    )
  };
  // Each row has its own file, so no other box holds its image.
  let (small, large) = (|rows| encode(20, rows), encode(800, 400));
  // One row of 20 px for each user of image files. The large image decodes at the size of its box, and its pixels
  // go after the upload, so the canvas decodes it again.
  let [s0, s1, s2, s3, s4, s5, s6] = std::array::from_fn(|row| small(10 + row as u32));
  let rows = [
    format!(
      "<div style='content:url({s0});width:36px;height:16px;border:2px solid red'>text</div>"
    ),
    format!("<div class=b style='--i:url({s1})'></div>"),
    format!(
      "<ul style='margin:0;padding-left:30px;list-style-image:url({s2});font:20px/20px Arial'><li>x</li></ul>"
    ),
    format!(
      "<div style='width:40px;height:20px;background:url({s3});background-size:100% 100%'></div>"
    ),
    format!(
      "<div style='width:20px;height:0;border:10px solid;border-image:url({s4}) 1 stretch'></div>"
    ),
    format!(
      "<div style='width:40px;height:20px;background:red;mask:url({s5}) 0 0/100% 100%'></div>"
    ),
    format!("<img src='{s6}' style='display:block;width:40px;height:20px'>"),
    format!("<img id=large src='{large}' style='display:block;width:40px;height:20px'>"),
    "<canvas id=c width=40 height=20 style='display:block'></canvas>".to_owned(),
  ];
  let page = format!(
    "<body style='margin:0'><style>.b{{height:20px}}.b::before{{content:var(--i);display:block;width:40px;height:20px}}</style>{}</body>",
    rows.join("")
  );
  let text = run_hidden(
    &format!(
      r#"{INPUT}
        await load('page.html');
        await until("document.readyState === 'complete' && document.getElementById('large').complete");
        const read = async full => {{
          const shot = await win.webContents.capturePage(full ? undefined : {{ x: 0, y: 0, width: 50, height: 180 }});
          const scale = shot.getSize().width / (full ? 400 : 50);
          return Array.from({{ length: 9 }}, (_, row) => [...shot.crop({{ x: 10 * scale, y: (row * 20 + 10) * scale, width: 1, height: 1 }}).toBitmap()].slice(0, 3).join()).join(' ');
        }};
        const expected = '255,0,0 255,0,0 255,0,0 255,0,0 255,0,0 0,0,255 255,0,0 255,0,0 255,0,0';
        // CSS images decode after the frame that needs them, and the canvas draws once the pixels of the large image
        // went after its upload.
        await run(`document.getElementById('c').getContext('2d').fillRect(0, 0, 40, 20), 0`);
        await appears(() => read(true), shot => shot.replace(/ [^ ]+$/, '') === expected.replace(/ [^ ]+$/, ''), 'the images');
        await run(`document.getElementById('c').getContext('2d').drawImage(document.getElementById('large'), 0, 0, 40, 20), 0`);
        const seen = [];
        for (let turn = 0; turn < 8; turn++) seen.push(await read(turn % 3 !== 0));
        console.log('SEEN ' + JSON.stringify(seen));"#
    ),
    &[("page.html", &page)],
  );
  let seen: Vec<String> = serde_json::from_str(
    text
      .lines()
      .find_map(|line| line.strip_prefix("SEEN "))
      .unwrap_or_else(|| panic!("{text}")),
  )
  .unwrap();
  // BGR: blue images, and red through the mask.
  for shot in seen {
    assert_eq!(
      shot, "255,0,0 255,0,0 255,0,0 255,0,0 255,0,0 0,0,255 255,0,0 255,0,0 255,0,0",
      "{text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn image_changes_draw_and_frames_without_them_hash_no_images() {
  use base64::Engine;
  let png = |rgb: [u8; 3]| {
    let mut bytes = Vec::new();
    image::RgbImage::from_pixel(4, 4, image::Rgb(rgb))
      .write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
      )
      .unwrap();
    format!(
      "data:image/png;base64,{}",
      base64::engine::general_purpose::STANDARD.encode(bytes)
    )
  };
  let (red, green) = (png([255, 0, 0]), png([0, 128, 0]));
  let blue = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4' fill='blue'/></svg>";
  // Many images below the ones that change, so the maps that the paint check reads are large.
  let page = format!(
    "<body style='margin:0;background:#fff'><style>.s{{position:absolute;top:0;width:20px;height:20px;display:block}}</style>\
     <img id=a class=s style='left:0' src=\"{red}\"><img id=b class=s style='left:30px' src=\"{red}\">\
     <img id=c class=s style='left:60px' src=\"{red}\"><div id=d class=s style='left:90px;background:url({red}) 0 0/100% 100%'></div>\
     <div id=e class=s style='left:150px'></div><div style='padding-top:40px'>{}</div></body>",
    format!("<img src=\"{red}\" style='width:4px;height:4px'>").repeat(300)
  );
  let text = run_hidden(
    &format!(
      r#"{INPUT}
        await load('page.html');
        await until("document.readyState === 'complete' && [...document.images].every(image => image.complete)");
        const at = async x => [...(await win.webContents.capturePage({{ x, y: 10, width: 1, height: 1 }})).toBitmap()].slice(0, 3).reverse().join();
        await appears(async () => [await at(10), await at(40), await at(70), await at(100)].join(' '), value => value === '255,0,0 255,0,0 255,0,0 255,0,0', 'the images');
        await draw(5);
        console.error('LAYOUT_COUNTS STILL');
        for (let n = 0; n < 5; n++) {{ await run(`document.getElementById('e').style.background = 'rgb(${{n}},0,0)', 0`); await draw(); }}
        await run('scrollTo(0, 30), 0'); await draw(2); await run('scrollTo(0, 0), 0'); await draw(2);
        console.error('MOVED');
        await run(`document.getElementById('a').src = '{green}', 0`);
        await appears(() => at(10), value => value === '0,128,0', 'the new source');
        await run(`document.getElementById('b').remove(), 0`);
        await appears(() => at(40), value => value === '255,255,255', 'the removal');
        await run(`(() => {{ const image = new Image(); image.className = 's'; image.style.left = '120px'; image.src = '{green}'; document.body.append(image); return 0; }})()`);
        await appears(() => at(130), value => value === '0,128,0', 'the new image');
        await run(`document.getElementById('c').src = "{blue}", 0`);
        await appears(() => at(70), value => value === '0,0,255', 'the SVG image');
        await run(`document.getElementById('d').style.backgroundImage = 'url({green})', 0`);
        await appears(() => at(100), value => value === '0,128,0', 'the background');"#
    ),
    &[("page.html", &page)],
  );
  if cfg!(debug_assertions) {
    let still = text
      .split_once("LAYOUT_COUNTS STILL")
      .unwrap()
      .1
      .split_once("MOVED")
      .unwrap()
      .0;
    let frames: Vec<_> = still
      .lines()
      .filter(|line| line.starts_with("LAYOUT "))
      .collect();
    assert!(
      frames.len() >= 5 && frames.iter().all(|line| line.contains(" ImageHashes=0 ")),
      "{still}"
    );
  }
}

// The colors come from Chrome.
#[test]
#[ignore = "requires the macOS window server"]
fn svg_files_in_images_follow_object_fit_and_the_radius() {
  run_hidden(
    r#"
        await load('page.html');
        const shot = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        const [red, blue, white] = ['255,0,0', '0,0,255', '255,255,255'];
        await appears(() => shot(50, 50), color => color === red || color === blue, 'the image');
        for (const [what, x, y, want] of [
          // 40x20, red on the left half, in boxes of 80x80.
          ['fill', 5, 5, red], ['fill', 75, 75, blue],
          ['contain', 105, 10, white], ['contain', 105, 40, red], ['contain', 175, 40, blue],
          ['cover', 235, 5, red], ['cover', 245, 75, blue],
          ['none', 310, 40, white], ['none', 325, 35, red], ['none', 355, 45, blue],
          ['position', 5, 105, red], ['position', 5, 150, white],
          ['radius', 101, 101, white], ['radius', 130, 140, red], ['radius', 179, 179, white],
        ]) {
          const got = await shot(x, y);
          if (got !== want) fail(what + ' at ' + x + ',' + y + ': ' + got);
        }
        "#,
    &[(
      "page.html",
      &format!(
        "<!doctype html><body style='margin:0;background:#fff'><style>img{{position:absolute;width:80px;height:80px}}</style>{}</body>",
        [
          "left:0;top:0",
          "left:100px;top:0;object-fit:contain",
          "left:200px;top:0;object-fit:cover",
          "left:300px;top:0;object-fit:none",
          "left:0;top:100px;object-fit:contain;object-position:0 0",
          "left:100px;top:100px;border-radius:40px",
        ]
        .map(|style| format!(
          "<img style='{style}' src=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='20' viewBox='0 0 40 20' preserveAspectRatio='none'%3E%3Cpath fill='red' d='M0 0h20v20H0z'/%3E%3Cpath fill='blue' d='M20 0h20v20H20z'/%3E%3C/svg%3E\">"
        ))
        .concat()
      ),
    )],
  );
}
