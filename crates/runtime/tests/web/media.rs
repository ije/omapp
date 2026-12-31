use omapp_runtime::{
  dom::Document, engine::LightJs, engine::Role, host::Host, host::context::JsContext, render::Page,
};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};

fn page(features: omapp_runtime::bundle::Features) -> (Rc<RefCell<Host>>, JsContext, String) {
  let host = Rc::new(RefCell::new(Host::default()));
  let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/");
  let base = url::Url::from_directory_path(&folder).unwrap();
  {
    let mut host = host.borrow_mut();
    host.update_app(|app| app.features = features);
    let mut store = host.store.borrow_mut();
    store.pages.insert(
      1,
      Page {
        doc: Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    store.state(1).base = Some(base.clone());
  }
  let engine = JsContext::new(LightJs::load().unwrap(), host.clone(), Role::Renderer(1)).unwrap();
  (host, engine, base.to_string())
}

// Allow CoreAudio's one-time executable-folder scan to finish. target/debug/deps can make it take seconds.
// A value that starts with "pending" waits, and the last one shows in the panic.
fn wait(engine: &JsContext, ready: &str) -> String {
  let started = std::time::Instant::now();
  let mut value = String::new();
  for _ in 0..30000 {
    engine.tick().unwrap();
    value = engine.eval(ready, "media-test").unwrap();
    if !value.starts_with("pending") {
      return value;
    }
    std::thread::sleep(Duration::from_millis(2));
  }
  panic!(
    "Media did not finish after {:?}: {ready} is {value}",
    started.elapsed()
  );
}

// An HTTP server of the app in a main context for the files of `folder`. It answers range requests unless the URL has
// `?plain`, sends at most `?cap=N` bytes in a response, and stops a response that starts before byte `?hold=N` there until the test calls
// `release()`. A response that starts before byte `?fail=N` breaks there after `release()`, and with `&down` all later
// requests fail.
// `requests` lists the range header of each request. The retry delays and the wait before `stalled` are 30% of the
// real ones: still far more than the 0.3 s that media plays at speed 4 before it waits.
fn serve(folder: &Path) -> (JsContext, u16) {
  omapp_runtime::player::WAITS.store(30, std::sync::atomic::Ordering::Relaxed);
  let main = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  let port = main
    .eval(
      &format!(
        "const fs = process.getBuiltinModule('node:fs'); globalThis.requests = []; let down = false, gate = Promise.withResolvers(); globalThis.release = () => {{ gate.resolve(); gate = Promise.withResolvers(); }};
        __omapp.serve({{ hostname: '127.0.0.1', port: 0, fetch: request => {{
          const url = new URL(request.url), data = fs.readFileSync({:?} + url.pathname.slice(1)), size = data.length,
            range = url.searchParams.has('plain') ? null : request.headers.get('range'), from = range ? +/^bytes=(\\d+)-/.exec(range)[1] : 0,
            end = Math.min(size, from + +(url.searchParams.get('cap') ?? Infinity));
          requests.push(request.headers.get('range') ?? 'none');
          if (down) return new Response(null, {{ status: 503 }});
          let fail = +(url.searchParams.get('fail') ?? Infinity);
          if (from >= fail) fail = Infinity;
          if (from >= size) return new Response(null, {{ status: 416, headers: {{ 'content-range': `bytes */${{size}}` }} }});
          let at = from, hold = +(url.searchParams.get('hold') ?? Infinity);
          if (from >= hold) hold = Infinity;
          const body = new ReadableStream({{ async pull(controller) {{
            if (at >= hold) await gate.promise;
            if (at >= hold) hold = Infinity;
            if (at >= fail) {{ await gate.promise; down = url.searchParams.has('down'); return controller.error(new Error('broken')); }}
            const next = Math.min(end, at + 4096, at < hold ? hold : Infinity, at < fail ? fail : Infinity);
            controller.enqueue(data.slice(at, next));
            at = next;
            if (at >= end) controller.close();
          }} }});
          return new Response(body, {{ status: range ? 206 : 200, headers: {{ 'content-length': String(end - from), ...(range && {{ 'accept-ranges': 'bytes', 'content-range': `bytes ${{from}}-${{end - 1}}/${{size}}` }}) }} }});
        }} }}).port",
        folder.to_str().unwrap().to_owned() + "/"
      ),
      "server",
    )
    .unwrap();
  (main, port.parse().unwrap())
}

fn wait_served(main: &JsContext, engine: &JsContext, ready: &str) -> String {
  let started = std::time::Instant::now();
  let mut value = String::new();
  for _ in 0..30000 {
    main.tick().unwrap();
    engine.tick().unwrap();
    value = engine.eval(ready, "media-test").unwrap();
    if !value.starts_with("pending") {
      return value;
    }
    std::thread::sleep(Duration::from_millis(1));
  }
  panic!(
    "Media did not finish after {:?}: {ready} is {value}",
    started.elapsed()
  );
}

#[test]
fn remote_media_plays_while_it_downloads() {
  let (_host, engine, _) = page(omapp_runtime::bundle::Features::default());
  let folder = tempfile::tempdir().unwrap();
  let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media");
  std::fs::copy(media.join("long.mp4"), folder.path().join("long.mp4")).unwrap();
  // Two megabytes of 16-bit silence at 8 kHz: 131 seconds.
  let mut wave =
    b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\0\x20\0"
      .to_vec();
  wave.resize(wave.len() + (2 << 20), 0);
  std::fs::write(folder.path().join("silence.wav"), wave).unwrap();
  let (main, port) = serve(folder.path());
  let url = format!("http://127.0.0.1:{port}");
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); media.muted = true; media.playbackRate = 4; {EVENTS} media.src = '{url}/long.mp4?hold=6000'"),
      "media-test",
    )
    .unwrap();
  // The server holds the rest of the file.
  assert_eq!(
    wait_served(
      &main,
      &engine,
      "events.includes('canplay') ? [media.duration.toFixed(1), media.videoWidth, events.join()].join() : media.error?.message ?? 'pending'"
    ),
    "4.0,64,loadstart,durationchange,resize,loadedmetadata,loadeddata,canplay,canplaythrough"
  );
  // As in Chrome, the bytes that arrived give the buffered times in proportion to the size.
  assert_eq!(
    engine
      .eval(
        "[media.buffered.length, media.buffered.start(0), media.buffered.end(0).toFixed(3), media.seekable.end(0)].join()",
        "media-test"
      )
      .unwrap(),
    format!("1,0,{:.3},4", 6000. / 12945. * 4.)
  );
  assert_eq!(main.eval("requests.join()", "server").unwrap(), "bytes=0-");
  main.eval("release()", "server").unwrap();
  let end = "media.ended && done ? [media.currentTime.toFixed(1), media.error].join() : media.error?.message ?? 'pending'";
  engine
    .eval(
      "globalThis.done = false; media.currentTime = 3.5; media.play().then(() => done = true)",
      "media-test",
    )
    .unwrap();
  assert_eq!(wait_served(&main, &engine, end), "4.0,");
  assert_eq!(
    engine
      .eval(
        "[media.buffered.length, media.buffered.end(0)].join()",
        "media-test"
      )
      .unwrap(),
    "1,4"
  );
  // A server that sends parts of the file gets a request for each next part. One that ignores ranges sends all of
  // it, and as in Chrome, the media seeks there only to the start.
  for (query, requests) in [
    ("cap=4000", "bytes=0-,bytes=4000-,bytes=8000-,bytes=12000-"),
    ("plain", "bytes=0-"),
  ] {
    main.eval("requests.length = 0", "server").unwrap();
    engine
      .eval(
        &format!("media.src = '{url}/long.mp4?{query}'; done = false; media.oncanplay = () => {{ media.oncanplay = null; media.currentTime = 3; globalThis.seekable = media.seekable.end(0); media.play().then(() => done = true); }}"),
        "media-test",
      )
      .unwrap();
    assert_eq!(wait_served(&main, &engine, end), "4.0,", "{query}");
    assert_eq!(
      engine.eval("seekable", "media-test").unwrap(),
      if query == "plain" { "0" } else { "4" }
    );
    assert_eq!(
      main.eval("requests.join()", "server").unwrap(),
      requests,
      "{query}"
    );
  }
  // A seek far from the downloaded bytes requests them while the first response still waits.
  main.eval("requests.length = 0", "server").unwrap();
  engine
    .eval(
      &format!("media.src = '{url}/silence.wav?hold=65536'; events.length = 0; media.oncanplay = () => {{ media.oncanplay = null; media.currentTime = 120; }}"),
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait_served(
      &main,
      &engine,
      "events.includes('seeked') ? [media.currentTime, media.duration.toFixed(0)].join() : media.error?.message ?? 'pending'"
    ),
    "120,131"
  );
  assert_eq!(
    main.eval("requests.join()", "server").unwrap(),
    "bytes=0-,bytes=1920044-"
  );
}

#[test]
fn remote_media_waits_for_bytes_and_reports_network_errors() {
  let (host, engine, _) = page(omapp_runtime::bundle::Features::default());
  // Hardware decode opens slowly on the VirtIO GPU of a virtual machine, so `stalled` can come first.
  let gpu = host
    .borrow()
    .store
    .borrow_mut()
    .graphics
    .entry(1)
    .or_default()
    .call("adapter", b"[{}]")
    .unwrap();
  if gpu["info"]["description"]
    .as_str()
    .is_some_and(|name| name.contains("VirtIO"))
  {
    eprintln!("Skipped: virtual GPU");
    return;
  }
  let folder = tempfile::tempdir().unwrap();
  let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media");
  std::fs::copy(media.join("long.mp4"), folder.path().join("long.mp4")).unwrap();
  let (main, port) = serve(folder.path());
  let url = format!("http://127.0.0.1:{port}");
  // As in Chrome 156: `waiting` when the played media runs out, `stalled` 3 s (here 0.9 s) after the last bytes, and
  // the time stops until the bytes come.
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); media.muted = true; media.playbackRate = 4; {EVENTS} for (const type of ['waiting', 'stalled', 'progress', 'suspend']) media.addEventListener(type, () => events.push(type)); media.src = '{url}/long.mp4?hold=8000'; media.play(); media.addEventListener('waiting', () => globalThis.stopped = media.currentTime); media.addEventListener('stalled', () => globalThis.stalled = media.currentTime)"),
      "media-test",
    )
    .unwrap();
  let stopped = wait_served(
    &main,
    &engine,
    "globalThis.stalled !== undefined ? [stopped > 0.5, stopped === stalled, media.readyState, media.networkState].join() : media.error?.message ?? 'pending'",
  );
  assert_eq!(stopped, "true,true,2,2");
  main.eval("release()", "server").unwrap();
  assert_eq!(
    wait_served(
      &main,
      &engine,
      "events.includes('ended') ? [events.includes('progress'), events.includes('suspend'), ...events.filter(type => type !== 'progress' && type !== 'suspend')].join() : media.error?.message ?? 'pending'"
    ),
    "true,true,loadstart,play,waiting,durationchange,resize,loadedmetadata,loadeddata,canplay,playing,canplaythrough,waiting,stalled,canplay,playing,canplaythrough,pause,ended"
  );
  // A response that breaks is requested again from where it broke. The server breaks it once the bytes before
  // arrived.
  let arrived = "media.buffered.length && media.buffered.end(0).toFixed(2) === '2.47' ? 'yes' : media.error?.message ?? 'pending'";
  main.eval("requests.length = 0", "server").unwrap();
  engine
    .eval(
      &format!("media.src = '{url}/long.mp4?fail=8000'"),
      "media-test",
    )
    .unwrap();
  assert_eq!(wait_served(&main, &engine, arrived), "yes");
  main.eval("release()", "server").unwrap();
  assert_eq!(
    wait_served(
      &main,
      &engine,
      "media.readyState === 4 && media.buffered.end(0) === 4 ? [media.buffered.length, media.error].join() : media.error?.message ?? 'pending'"
    ),
    "1,"
  );
  assert_eq!(
    main.eval("requests.join()", "server").unwrap(),
    "bytes=0-,bytes=8000-"
  );
  // A network error after the metadata is MEDIA_ERR_NETWORK, and pauses.
  engine
    .eval(
      &format!("media.src = '{url}/long.mp4?fail=8000&down'; events.length = 0; media.play()"),
      "media-test",
    )
    .unwrap();
  assert_eq!(wait_served(&main, &engine, arrived), "yes");
  main.eval("release()", "server").unwrap();
  assert_eq!(
    wait_served(
      &main,
      &engine,
      "media.error && events.at(-1) === 'pause' ? [media.error.code, media.paused, media.networkState, events.slice(-2).join()].join() : 'pending'"
    ),
    "2,true,1,error,pause"
  );
}

const EVENTS: &str = "globalThis.events = []; for (const type of ['loadstart', 'durationchange', 'resize', 'loadedmetadata', 'loadeddata', 'canplay', 'canplaythrough', 'play', 'playing', 'pause', 'seeking', 'seeked', 'ended', 'error', 'emptied']) media.addEventListener(type, () => events.push(type));";

#[test]
fn videos_decode_frames_seek_and_end() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::default());
  for (file, codecs) in [
    ("clip.mp4", "video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""),
    ("clip.webm", "video/webm; codecs=\"vp9, opus\""),
    // VideoToolbox decodes it on macOS.
    (
      "hevc.mp4",
      "video/mp4; codecs=\"hvc1.1.6.L93.B0, mp4a.40.2\"",
    ),
  ] {
    engine
            .eval(
                &format!(
                    "globalThis.media = document.createElement('video'); media.muted = true; document.body.replaceChildren(media); {EVENTS} media.src = '{base}{file}'; media.canPlayType('{}')",
                    codecs.replace('"', "\\\"")
                ),
                "media-test",
            )
            .map(|value| assert_eq!(value, "probably"))
            .unwrap();
    assert_eq!(
      wait(
        &engine,
        "media.readyState === 4 ? [media.duration.toFixed(1), media.videoWidth, media.videoHeight, media.currentTime].join() : media.error?.message ?? 'pending'"
      ),
      "1.0,64,48,0"
    );
    let id: usize = engine
      .eval("media._id", "media-test")
      .unwrap()
      .parse()
      .unwrap();
    let image = host.borrow().store.borrow().pages[&1].state.media.images[&id].clone();
    assert_eq!(
      [image.size().width as u32, image.size().height as u32],
      [64, 48]
    );
    for (value, expected) in image.bytes()[..4].iter().zip([32, 128, 224, 255]) {
      assert!(value.abs_diff(expected) <= 6, "{:?}", &image.bytes()[..4]);
    }
    engine
      .eval("media.currentTime = 0.5", "media-test")
      .unwrap();
    assert_eq!(
      wait(
        &engine,
        "media.seeking ? 'pending' : media.currentTime.toFixed(1)"
      ),
      "0.5"
    );
    engine
      .eval(
        "media.play().then(() => globalThis.started = true)",
        "media-test",
      )
      .unwrap();
    assert_eq!(
      wait(
        &engine,
        "media.ended ? [started, media.paused, media.currentTime.toFixed(1)].join() : 'pending'"
      ),
      "true,true,1.0"
    );
    assert_eq!(
      wait(
        &engine,
        "events.includes('ended') ? events.join() : 'pending'"
      ),
      "loadstart,durationchange,resize,loadedmetadata,loadeddata,canplay,canplaythrough,seeking,seeked,canplay,canplaythrough,play,playing,pause,ended"
    );
    assert!(!std::sync::Arc::ptr_eq(
      &image,
      &host.borrow().store.borrow().pages[&1].state.media.images[&id]
    ));
  }
}

#[test]
fn seeking_past_the_last_frame_shows_it() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
        .eval(
            &format!("globalThis.media = document.createElement('video'); document.body.replaceChildren(media); media.src = '{base}clip.mp4'"),
            "media-test",
        )
        .unwrap();
  wait(&engine, "media.readyState === 4 ? 'ready' : 'pending'");
  let id: usize = engine
    .eval("media._id", "media-test")
    .unwrap()
    .parse()
    .unwrap();
  let first = host.borrow().store.borrow().pages[&1].state.media.images[&id].clone();
  engine
    .eval("media.currentTime = media.duration", "media-test")
    .unwrap();
  wait(&engine, "media.seeking ? 'pending' : 'done'");
  assert!(!std::sync::Arc::ptr_eq(
    &first,
    &host.borrow().store.borrow().pages[&1].state.media.images[&id]
  ));
}

#[test]
fn video_frame_callbacks_get_the_frame_metadata() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
        .eval(
            &format!("globalThis.media = document.createElement('video'); media.muted = true; document.body.replaceChildren(media); media.src = '{base}clip.mp4'; globalThis.frames = []; const record = (now, data) => {{ frames.push(data); if (frames.length < 3) media.requestVideoFrameCallback(record); }}; media.requestVideoFrameCallback(record); media.cancelVideoFrameCallback(media.requestVideoFrameCallback(() => frames.push('cancelled'))); media.play()"),
            "media-test",
        )
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "frames.length < 3 ? media.error?.message ?? 'pending' : frames.map(f => [f.width, f.height, f.mediaTime >= 0 && f.mediaTime <= 1, f.presentedFrames > 0, typeof f.presentationTime].join()).join(' ') + ' ' + (frames[2].mediaTime > frames[0].mediaTime && frames[2].presentedFrames > frames[0].presentedFrames)"
    ),
    "64,48,true,true,number 64,48,true,true,number 64,48,true,true,number true"
  );
}

// Each frame shows when the audio clock reaches its time, so the frame that shows is the one of the audio that plays.
#[test]
fn video_frames_follow_the_audio_clock() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); media.muted = true; document.body.replaceChildren(media); media.src = '{base}long.mp4'; globalThis.gaps = []; const record = (now, data) => {{ gaps.push(media.currentTime - data.mediaTime); if (gaps.length < 12) media.requestVideoFrameCallback(record); }}; media.requestVideoFrameCallback(record); media.play()"),
      "media-test",
    )
    .unwrap();
  let gaps: Vec<f64> = wait(
    &engine,
    "gaps.length < 12 ? media.error?.message ?? 'pending' : gaps.join()",
  )
  .split(',')
  .map(|gap| gap.parse().unwrap())
  .collect();
  // The first frame shows at the load, before the clock runs. The frames are 0.1 s apart. A busy machine can run a
  // callback late, but not most of them.
  let mut sorted = gaps[1..].to_vec();
  sorted.sort_by(f64::total_cmp);
  assert!(
    sorted[0] >= -0.01 && sorted[sorted.len() / 2] < 0.1,
    "{gaps:?}"
  );
}

#[test]
fn media_plays_to_the_end_and_loops() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  for (element, file) in [("audio", "tone.mp3"), ("video", "clip.mp4")] {
    engine
      .eval(
        &format!("globalThis.media = document.createElement('{element}'); media.muted = true; media.playbackRate = 4; media.src = '{base}{file}'; {EVENTS} globalThis.times = []; media.addEventListener('seeked', () => {{ if (times.push(media.currentTime) === 2) media.loop = false; }}); media.loop = true; media.play()"),
        "media-test",
      )
      .unwrap();
    // As in Chrome 156, each loop is a seek to the start, with no `ended` or `pause`. At speed 4 a loop is 0.25 s,
    // and a busy machine can run the `seeked` handler that late. So the time there only has to be before the end,
    // where a clock that did not start again stays.
    assert_eq!(
      wait(
        &engine,
        "events.includes('ended') ? [events.slice(events.indexOf('playing')).join(), times.every(time => time < media.duration), media.duration > 0.9, media.currentTime === media.duration, media.constructor.name].join() : media.error?.message ?? 'pending'"
      ),
      format!(
        "playing,canplaythrough,seeking,seeked,canplay,playing,canplaythrough,seeking,seeked,canplay,playing,canplaythrough,pause,ended,true,true,true,{}",
        if element == "audio" {
          "HTMLAudioElement"
        } else {
          "HTMLVideoElement"
        }
      )
    );
  }
}

#[test]
fn text_tracks_load_webvtt_and_follow_the_time() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); media.muted = true; document.body.replaceChildren(media); media.innerHTML = '<track default kind=subtitles src=\"{base}cues.vtt\" srclang=en label=English>';
        globalThis.log = []; const element = media.querySelector('track'), track = element.track;
        media.textTracks.onchange = () => log.push('change'); media.textTracks.onaddtrack = event => log.push('addtrack ' + event.track.kind);
        element.onload = () => log.push('load'); element.addEventListener('cuechange', () => log.push('element cuechange'));
        track.oncuechange = () => log.push('cuechange ' + [...track.activeCues].map(cue => cue.id || cue.text).join());
        media.src = '{base}clip.mp4'"),
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.readyState === 4 && log.includes('element cuechange') ? (() => { const track = media.textTracks[0], [first, second] = track.cues; return [log.join(), media.textTracks.length, track === media.textTracks.getTrackById(''), track.mode, track.kind, track.label, track.language, media.querySelector('track').readyState, track.cues.length, first.id, first.startTime, first.endTime, JSON.stringify(first.text), first.align, first.line, first.snapToLines, first.getCueAsHTML().childNodes[1].outerHTML, second.id, second.endTime, track.cues.getCueById('intro') === first, first instanceof VTTCue && first instanceof TextTrackCue].join(' | '); })() : media.error?.message ?? 'pending'"
    ),
    "addtrack subtitles,change,load,cuechange intro,element cuechange | 1 | true | showing | subtitles | English | en | 2 | 2 | intro | 0 | 0.4 | \"Hello <b>world</b>\\nSecond line\" | start | 90 | false | <b>world</b> |  | 0.9 | true | true"
  );
  let id: usize = engine
    .eval("media._id", "media-test")
    .unwrap()
    .parse()
    .unwrap();
  // The value of the video node gives the cues that its cue box shows: their runs of text and flags, the left and the
  // width of the box, the text alignment, and the line.
  let shown = || {
    let node = format!("{:?}", host.borrow().store.borrow().pages[&1].doc.nodes[id]);
    node[node.rfind("value: ").unwrap() + 7..node.len() - 2].to_owned()
  };
  let intro = format!(
    "{:?}",
    Some(r#"[[[["Hello ",0],["world",1],["\nSecond line",0]],0,100,0,90,false,0]]"#)
  );
  assert_eq!(shown(), intro);
  for (time, active, text) in [
    (
      "0.6",
      "Tom &amp; Jerry",
      format!(
        "{:?}",
        Some(r#"[[[["Tom & Jerry",0]],0,100,1,null,true,0]]"#)
      ),
    ),
    ("0.45", "", "None".into()),
    ("0.2", "intro", intro.clone()),
  ] {
    engine
      .eval(
        &format!("log.length = 0; media.currentTime = {time}"),
        "media-test",
      )
      .unwrap();
    assert_eq!(
      wait(
        &engine,
        "log.includes('element cuechange') ? log.join() : 'pending'"
      ),
      format!("cuechange {active},element cuechange")
    );
    assert_eq!(shown(), text);
  }
  // A hidden track keeps its active cues and shows none. A disabled track has no cues.
  engine
    .eval("media.textTracks[0].mode = 'hidden'", "media-test")
    .unwrap();
  assert_eq!(shown(), "None");
  assert_eq!(
    engine
      .eval("(() => { const track = media.textTracks[0], active = track.activeCues.length; track.mode = 'disabled'; return [active, track.cues, track.activeCues].join(); })()", "media-test")
      .unwrap(),
    "1,,"
  );
  // Cues of a script track fire enter and exit while the media plays.
  engine
    .eval(
      "log.length = 0; globalThis.extra = media.addTextTrack('metadata', 'extra'); const cue = new VTTCue(0.5, 0.7, 'x'); cue.onenter = () => log.push('enter ' + (media.currentTime >= 0.5)); cue.onexit = () => log.push('exit ' + (media.currentTime >= 0.7)); extra.addCue(cue); globalThis.removed = (() => { try { media.textTracks[0].removeCue(cue); } catch (error) { return error.name; } })(); media.currentTime = 0; media.play()",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.ended && log.some(entry => entry.startsWith('exit')) ? [log.filter(entry => !entry.startsWith('cuechange ')).join(), extra.mode, media.textTracks.length, removed, extra.cues[0].track === extra].join(' | ') : 'pending'"
    ),
    "change,addtrack metadata,enter true,exit true | hidden | 2 | NotFoundError | true"
  );
}

#[test]
fn audio_params_clamp_and_periodic_waves_check_their_arrays() {
  let (_host, engine, _base) = page(omapp_runtime::bundle::Features::NONE);
  let script = "(() => {
        const context = new OfflineAudioContext(1, 128, 8000), frequency = context.createOscillator().frequency;
        frequency.setValueAtTime(100, 0).linearRampToValueAtTime(10000, 1);
        const values = [frequency._at(0.25), frequency._at(0.5), ...frequency._run(0, 4, 4)];
        frequency.cancelScheduledValues(0); frequency.value = 99999; values.push(frequency.value);
        const error = fn => { try { fn(); return 'none'; } catch (e) { return e.name; } };
        const wave = new PeriodicWave(context), real = new PeriodicWave(context, { real: [5, 2, 3] });
        const osc = context.createOscillator(), filter = context.createBiquadFilter();
        values.push(osc.detune.maxValue, -osc.detune.minValue, filter.detune.maxValue, filter.gain.maxValue.toFixed(3), filter.gain.minValue < -1e38);
        osc.detune.value = 1e6; values.push(osc.detune.value);
        values.push((1 / new PeriodicWave(context, { imag: [0, 1, 1] })._scale).toFixed(3), new PeriodicWave(context, { imag: [0, 1, 1], disableNormalization: true })._scale);
        return [...values, error(() => context.createPeriodicWave(new Float32Array(3), new Float32Array(4))), error(() => context.createPeriodicWave([0], [1])), error(() => new PeriodicWave(context, { imag: [1] })), error(() => context.createPeriodicWave(undefined, undefined)), error(() => context.createPeriodicWave([0, NaN], [0, 1])), (1 / new PeriodicWave(context, { imag: Array.from({ length: 40 }, (_, k) => k && 1 / k) })._scale).toFixed(3), ...wave._real, ...wave._imag, ...real._real, ...real._imag].join();
    })()";
  assert_eq!(
    engine.eval(script, "media-test").unwrap(),
    "2575,4000,100,2575,4000,4000,4000,153600,153600,153600,1541.274,true,153600,1.760,1,IndexSizeError,IndexSizeError,IndexSizeError,TypeError,TypeError,1.812,0,0,0,1,0,2,3,0,0,0"
  );
}

// Offline rendering makes no sound.
#[test]
fn offline_audio_mixes_down_and_checks_its_calls_like_chrome() {
  let (_host, engine, _base) = page(omapp_runtime::bundle::Features::NONE);
  let script = "(async () => {
        const error = fn => { try { fn(); return 'none'; } catch (e) { return e.name; } };
        const context = new OfflineAudioContext(1, 64, 48000), source = context.createBufferSource(), buffer = context.createBuffer(2, 64, 48000), states = [];
        buffer.getChannelData(0).fill(1);
        source.buffer = buffer;
        source.connect(context.destination);
        source.start();
        context.onstatechange = () => states.push(context.state);
        const data = (await context.startRendering()).getChannelData(0), again = await context.startRendering().then(() => 'none', e => e.name);
        const other = new OfflineAudioContext(1, 64, 48000), gain = other.createGain(), wave = other.createPeriodicWave([0, 1], [0, 0]);
        globalThis.result = [data[0], data[63], states.join(' '), again, gain.connect(gain.gain) === undefined, new OscillatorNode(other, { periodicWave: wave }).type,
          error(() => other.createOscillator().start(-1)), error(() => { const osc = other.createOscillator(); osc.start(); osc.stop(-1); }),
          error(() => new OfflineAudioContext(1, 0, 48000)), error(() => new OfflineAudioContext({ length: 1 })), error(() => new OfflineAudioContext(33, 1, 48000))].join();
    })(); 'started'";
  assert_eq!(engine.eval(script, "media-test").unwrap(), "started");
  assert_eq!(
    wait(&engine, "globalThis.result ?? 'pending'"),
    "0.5,0.5,running closed,InvalidStateError,true,custom,RangeError,RangeError,NotSupportedError,TypeError,NotSupportedError"
  );
}

#[test]
fn web_audio_renders_oscillators_filters_and_automation_like_chrome() {
  let (_host, engine, _base) = page(omapp_runtime::bundle::Features::NONE);
  let script = "(async () => {
        const offline = new OfflineAudioContext(1, 9600, 48000);
        const osc = offline.createOscillator(), gain = offline.createGain();
        osc.frequency.value = 1000;
        gain.gain.setValueAtTime(0, 0);
        gain.gain.linearRampToValueAtTime(1, 0.05);
        osc.connect(gain).connect(offline.destination);
        osc.start(0);
        osc.stop(0.1);
        const high = offline.createOscillator(), filter = offline.createBiquadFilter();
        high.frequency.value = 8000;
        filter.frequency.value = 500;
        high.connect(filter).connect(offline.destination);
        high.start(0.15);
        const data = (await offline.startRendering()).getChannelData(0);
        const peak = data.slice(8400).reduce((max, value) => Math.max(max, Math.abs(value)), 0);
        const param = new AudioContext().createGain().gain;
        param.setValueAtTime(0, 1).linearRampToValueAtTime(1, 2).exponentialRampToValueAtTime(0.01, 3);
        const response = [new Float32Array(1), new Float32Array(1)], probe = offline.createBiquadFilter();
        probe.frequency.value = 1000;
        probe.Q.value = 0;
        probe.getFrequencyResponse(Float32Array.of(1000), ...response);
        const live = new AudioContext(), tone = live.createOscillator(), quiet = live.createGain();
        quiet.gain.value = 0;
        tone.connect(quiet).connect(live.destination);
        tone.onended = () => globalThis.ended = true;
        tone.start();
        tone.stop(live.currentTime + 0.05);
        globalThis.result = [data[12], data[2412], peak < 0.05, param._at(0.5), param._at(1.5), param._at(2.5), response[0][0]].map(value => typeof value === 'number' ? value.toFixed(3) : value).join();
    })(); 'started'";
  assert_eq!(engine.eval(script, "media-test").unwrap(), "started");
  // Chrome's values: the ramp's start and end on the crests of the sine, a filtered tone, the automation timeline and
  // the gain of a low-pass filter at its cutoff.
  assert_eq!(
    wait(
      &engine,
      "globalThis.result && globalThis.ended ? result : 'pending'"
    ),
    "0.005,1.000,true,1.000,0.500,0.100,1.000"
  );
}

#[cfg(target_os = "macos")]
fn media_threads() -> usize {
  let pid = std::process::id() as i32;
  let mut ids = vec![0u64; 4096];
  let size = (ids.len() * 8) as i32;
  let bytes = unsafe {
    libc::proc_pidinfo(
      pid,
      6, // PROC_PIDLISTTHREADS
      0,
      ids.as_mut_ptr().cast(),
      size,
    )
  };
  ids[..bytes.max(0) as usize / 8]
    .iter()
    .filter(|&&id| {
      let mut info = unsafe { std::mem::zeroed::<libc::proc_threadinfo>() };
      let size = std::mem::size_of_val(&info) as i32;
      let read = unsafe {
        libc::proc_pidinfo(
          pid,
          libc::PROC_PIDTHREADINFO,
          id,
          (&raw mut info).cast(),
          size,
        )
      };
      read == size
        && unsafe { std::ffi::CStr::from_ptr(info.pth_name.as_ptr()) }.to_bytes() == b"omapp-media"
    })
    .count()
}

#[cfg(target_os = "linux")]
fn media_threads() -> usize {
  std::fs::read_dir("/proc/self/task")
    .unwrap()
    .filter(|task| {
      std::fs::read_to_string(task.as_ref().unwrap().path().join("comm"))
        .is_ok_and(|name| name.trim() == "omapp-media")
    })
    .count()
}

#[cfg(not(windows))]
#[test]
fn web_audio_sounds_free_their_players() {
  let (_host, engine, _base) = page(omapp_runtime::bundle::Features::NONE);
  engine
        .eval(
            "globalThis.ended = 0; globalThis.live = new AudioContext(); globalThis.quiet = live.createGain(); quiet.gain.value = 0; quiet.connect(live.destination);
            for (let i = 0; i < 40; i++) setTimeout(() => { const tone = live.createOscillator(); tone.connect(quiet); tone.onended = () => { globalThis.twice ||= tone.ended; tone.ended = true; ended++; }; tone.start(); tone.stop(live.currentTime + 0.02); }, i * 5)",
            "media-test",
        )
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "globalThis.twice ? 'twice' : ended === 40 ? 'done' : `pending: ${ended} ended at ${live.currentTime.toFixed(1)} s`",
    ),
    "done"
  );
  // Other tests in this binary can hold a few players at the same time.
  for _ in 0..2500 {
    engine.tick().unwrap();
    if media_threads() < 20 {
      return;
    }
    std::thread::sleep(Duration::from_millis(2));
  }
  panic!(
    "{} media threads stay after the sounds end",
    media_threads()
  );
}

#[cfg(not(windows))]
#[test]
fn paused_players_hold_no_threads() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
    .eval(
      &format!(
        "globalThis.sounds = Array.from({{ length: 40 }}, () => Object.assign(new Audio('{base}tone.mp3'), {{ muted: true }}))"
      ),
      "media-test",
    )
    .unwrap();
  wait(
    &engine,
    "sounds.every(sound => sound.readyState === 4) ? 'ready' : 'pending'",
  );
  // Other tests in this binary can hold a few players at the same time.
  for _ in 0..2500 {
    engine.tick().unwrap();
    if media_threads() < 20 {
      break;
    }
    std::thread::sleep(Duration::from_millis(2));
  }
  assert!(
    media_threads() < 20,
    "{} media threads for paused players",
    media_threads()
  );
  engine
    .eval(
      "sounds[0].currentTime = 0.5; sounds[0].play(); sounds[1].play()",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "sounds[0].ended && sounds[1].ended ? [sounds[0].error, sounds[1].currentTime > 0.9].join() : 'pending'"
    ),
    ",true"
  );
}

#[test]
fn audio_survives_layout_and_rate_changes() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  // Also faster, with and without the pitch kept.
  for (rate, pitch) in [(1., true), (1.5, true), (1.5, false)] {
    engine
      .eval(
        &format!("globalThis.media = new Audio('{base}switch.mp3'); media.muted = true; media.playbackRate = {rate}; media.preservesPitch = {pitch}; {EVENTS} media.play()"),
        "media-test",
      )
      .unwrap();
    assert_eq!(
      wait(
        &engine,
        "media.ended ? [media.error, media.currentTime > 0.9, events.includes('error'), media.preservesPitch].join() : media.error?.message ?? 'pending'"
      ),
      format!(",true,false,{pitch}")
    );
  }
}

#[test]
fn absurd_pixel_aspect_ratios_fit_the_frame_size_limit() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
        .eval(
            &format!("globalThis.media = document.createElement('video'); document.body.replaceChildren(media); media.src = '{base}wide.mp4'"),
            "media-test",
        )
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.readyState === 4 ? [media.videoWidth, media.videoHeight].join() : media.error?.message ?? 'pending'"
    ),
    "8192,32"
  );
  let id: usize = engine
    .eval("media._id", "media-test")
    .unwrap()
    .parse()
    .unwrap();
  let image = host.borrow().store.borrow().pages[&1].state.media.images[&id].clone();
  assert_eq!(
    [image.size().width as u32, image.size().height as u32],
    [8192, 32]
  );
}

#[test]
fn videos_turn_as_their_display_matrix_says() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); document.body.replaceChildren(media); media.src = '{base}turned.mp4'"),
      "media-test",
    )
    .unwrap();
  // As in Chrome 156, the size is that of the turned frame, and the left half of the frame shows at the top.
  assert_eq!(
    wait(
      &engine,
      "media.readyState === 4 ? [media.videoWidth, media.videoHeight].join() : media.error?.message ?? 'pending'"
    ),
    "48,64"
  );
  let id: usize = engine
    .eval("media._id", "media-test")
    .unwrap()
    .parse()
    .unwrap();
  let image = host.borrow().store.borrow().pages[&1].state.media.images[&id].clone();
  assert_eq!(
    [image.size().width as u32, image.size().height as u32],
    [48, 64]
  );
  for (y, expected) in [(2, [32, 32, 224]), (61, [224, 32, 32])] {
    let at = (y * 48 + 24) * 4;
    let pixel = &image.bytes()[at..at + 3];
    assert!(
      pixel
        .iter()
        .zip(expected)
        .all(|(value, expected)| value.abs_diff(expected) <= 8),
      "{y}: {pixel:?}"
    );
  }
}

#[test]
fn videos_need_the_media_feature() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::NONE);
  engine
        .eval(&format!("globalThis.media = document.createElement('video'); {EVENTS} media.src = '{base}clip.mp4'; globalThis.rejected = ''; media.play().catch(error => rejected = error.name)"), "media-test")
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "rejected ? [rejected, media.error.code, media.canPlayType('video/mp4'), events.join()].join() : 'pending'"
    ),
    "NotSupportedError,4,,loadstart,error"
  );
  assert!(
    engine
      .eval("media.error.message", "media-test")
      .unwrap()
      .contains(r#"Add "media" to "features""#)
  );
}

#[test]
fn audio_plays_only_wave_files_without_the_media_feature() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::NONE);
  engine
        .eval(
            &format!("globalThis.media = new Audio('{base}tone.wav'); media.muted = true; {EVENTS} media.currentTime = 0.2; media.play()"),
            "media-test",
        )
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.ended ? [media.duration, media.currentTime, events.includes('seeked'), media.canPlayType('audio/wav; codecs=1'), media.canPlayType('audio/mpeg')].join() : media.error?.message ?? 'pending'"
    ),
    "0.5,0.5,true,probably,"
  );
  // 0.1 seconds of 8-bit silence, from memory.
  engine
        .eval(
            "globalThis.media = new Audio('data:audio/wav;base64,' + btoa(atob('UklGRkQDAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YSADAAA=') + '\\x80'.repeat(800)))",
            "media-test",
        )
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.readyState === 4 ? media.duration : media.error?.message ?? 'pending'"
    ),
    "0.1"
  );
  engine
    .eval(
      &format!("globalThis.media = document.createElement('audio'); media.src = '{base}tone.mp3'"),
      "media-test",
    )
    .unwrap();
  let error = wait(&engine, "media.error?.message ?? 'pending'");
  assert!(error.contains("Only PCM WAV files play"), "{error}");
}

#[test]
fn broken_media_reports_an_error() {
  let (_host, engine, _) = page(omapp_runtime::bundle::Features::default());
  engine
        .eval(&format!("globalThis.media = document.createElement('audio'); {EVENTS} media.src = 'data:audio/mpeg;base64,AAAAAAAA'"), "media-test")
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "events.includes('error') ? [media.error.code, media.networkState, events.join()].join() : 'pending'"
    ),
    "4,3,loadstart,error"
  );
}

// A `blob:` source plays from the bytes of its Blob, and a revoked one fails like Chrome.
#[test]
fn blob_sources_play_their_bytes() {
  use base64::Engine;
  let (_host, engine, _) = page(omapp_runtime::bundle::Features::default());
  let clip =
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/clip.mp4")).unwrap();
  let clip = base64::engine::general_purpose::STANDARD.encode(clip);
  engine
    .eval(
      &format!("globalThis.media = document.createElement('video'); media.muted = true; globalThis.url = URL.createObjectURL(new Blob([Uint8Array.fromBase64('{clip}')])); media.src = url"),
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "media.readyState === 4 ? [media.duration.toFixed(1), media.videoWidth, media.buffered.end(0).toFixed(1)].join() : media.error?.message ?? 'pending'"
    ),
    "1.0,64,1.0"
  );
  engine
    .eval("URL.revokeObjectURL(url); media.src = url", "media-test")
    .unwrap();
  assert_eq!(wait(&engine, "media.error?.code ?? 'pending'"), "4");
}

#[test]
fn sources_from_inner_html_start_the_load() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::default());
  engine
        .eval(&format!("globalThis.media = document.createElement('audio'); {EVENTS} media.innerHTML = '<source src=\"{base}tone.wav\">'"), "media-test")
        .unwrap();
  assert_eq!(
    wait(
      &engine,
      "events.includes('loadedmetadata') ? media.currentSrc.endsWith('/tone.wav') : 'pending ' + events.join()"
    ),
    "true"
  );
}

#[test]
fn players_live_with_their_nodes_not_their_wrappers() {
  let (host, engine, base) = page(omapp_runtime::bundle::Features::NONE);
  let time = |id: u64| host.borrow().store.borrow().players[&1].time(id);
  let collect = || {
    for _ in 0..4 {
      engine.collect_garbage();
      engine.tick().unwrap();
      engine.call("__omappDomSweep", &["true"]).unwrap();
    }
  };
  engine
    .eval(
      &format!("document.body.innerHTML = `<audio muted src='{base}tone.wav'></audio>`; document.querySelector('audio').play()"),
      "media-test",
    )
    .unwrap();
  let check = "(() => { const media = document.querySelector('audio'); return media.currentTime > 0.05 ? (media.pause(), globalThis.paused = media.currentTime, 'paused') : 'pending'; })()";
  assert_eq!(wait(&engine, check), "paused");
  let id: u64 = engine
    .eval("document.querySelector('audio')._id", "media-test")
    .unwrap()
    .parse()
    .unwrap();
  engine
    .eval(
      "globalThis.weak = new WeakRef(document.querySelector('audio'))",
      "media-test",
    )
    .unwrap();
  collect();
  // The parent holds the wrapper of an attached node, so the wrapper and its media state stay.
  assert_eq!(
    engine
      .eval(
        "weak.deref() === document.querySelector('audio')",
        "media-test"
      )
      .unwrap(),
    "true"
  );
  assert!(
    time(id) > 0.,
    "A GC closed the player of an element in the document"
  );
  engine
    .eval("document.querySelector('audio').play()", "media-test")
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "document.querySelector('audio').currentTime > paused + 0.05 ? 'played' : 'pending'"
    ),
    "played"
  );
  engine
    .eval(
      "(() => { const media = document.querySelector('audio'); media.pause(); media.remove(); })()",
      "media-test",
    )
    .unwrap();
  collect();
  assert_eq!(time(id), 0., "A dropped element keeps its player");
}

// A page whose audio input is a tone of 440 Hz at 48 kHz in one channel.
fn microphone() -> JsContext {
  omapp_runtime::player::TONE.store(440, std::sync::atomic::Ordering::Relaxed);
  let (_host, engine, _) = page(omapp_runtime::bundle::Features::NONE);
  // The frequency of samples, from the first and the last time that they go up through zero.
  engine
    .eval(
      "globalThis.hertz = (samples, rate) => { const ups = []; for (let i = 1; i < samples.length; i++) if (samples[i - 1] < 0 && samples[i] >= 0) ups.push(i); return Math.round((ups.length - 1) * rate / (ups.at(-1) - ups[0])); };
      globalThis.peak = samples => Math.round(samples.reduce((peak, sample) => Math.max(peak, Math.abs(sample)), 0) * 10) / 10;
      globalThis.sleep = time => new Promise(resolve => setTimeout(resolve, time));
      globalThis.run = work => work().then(value => globalThis.result = JSON.stringify(value), error => globalThis.result = 'failed: ' + error.stack);",
      "media-test",
    )
    .unwrap();
  engine
}

#[test]
fn the_microphone_records_to_wave_files() {
  let engine = microphone();
  engine
    .eval(
      "run(async () => {
        const devices = await navigator.mediaDevices.enumerateDevices(), stream = await navigator.mediaDevices.getUserMedia({ audio: true }), [track] = stream.getAudioTracks();
        const recorder = new MediaRecorder(stream), events = [];
        for (const name of ['start', 'dataavailable', 'pause', 'resume', 'stop']) recorder.addEventListener(name, event => events.push(name));
        // The time of the pause is not in the file. A busy computer makes the times longer, so the page measures them.
        let recorded = -performance.now();
        recorder.start();
        await sleep(200);
        recorder.pause();
        recorded += performance.now();
        await sleep(200);
        recorder.resume();
        recorded -= performance.now();
        await sleep(100);
        const file = await new Promise(resolve => { recorder.ondataavailable = event => resolve(event.data); recorder.stop(); });
        recorded += performance.now();
        await sleep(0);
        const view = new DataView(await file.arrayBuffer()), samples = new Int16Array(view.buffer, 44), seconds = samples.length / 48000;
        const audio = new Audio(URL.createObjectURL(file));
        await new Promise((resolve, reject) => { audio.onloadedmetadata = resolve; audio.onerror = () => reject(new Error(audio.error.message)); });
        // A file in parts, at 16 kHz in the track, and silence while the track is off.
        const slow = await navigator.mediaDevices.getUserMedia({ audio: { sampleRate: 16000 } }), parts = [], second = new MediaRecorder(slow, { mimeType: 'audio/wav' });
        second.ondataavailable = event => parts.push(event.data);
        second.start(40);
        await sleep(150);
        slow.getTracks()[0].enabled = false;
        second.requestData();
        await sleep(100);
        slow.getTracks()[0].stop();
        await new Promise(resolve => second.onstop = resolve);
        const joined = new Blob(parts), bytes = new DataView(await joined.arrayBuffer()), words = new Int16Array(bytes.buffer, 44), tail = words.subarray(words.length - 800);
        const played = new Audio(URL.createObjectURL(joined));
        await new Promise((resolve, reject) => { played.onloadedmetadata = resolve; played.onerror = () => reject(new Error(played.error.message)); });
        return [devices.map(device => [device.kind, device.deviceId, device.label]), [track.kind, track.label, track.readyState, stream.active], track.getSettings(),
          [file.type, file.size - 44 === view.getUint32(40, true), view.getUint16(22, true), view.getUint32(24, true), view.getUint16(34, true)],
          [Math.abs(seconds - recorded / 1000) < 0.1 || [seconds, recorded], Math.abs(audio.duration - seconds) < 0.001, hertz(samples.subarray(0, 4800), 48000), peak(samples) / 32768], events,
          [parts.length > 3, bytes.getUint32(24, true), bytes.getUint32(40, true), hertz(words.subarray(0, 1600), 16000), peak(words.subarray(0, 1600)) / 32768, peak(tail), played.duration > 0.1 || played.duration],
          [second.state, slow.active, slow.getTracks()[0].readyState]];
      })",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(&engine, "globalThis.result ?? 'pending'"),
    r#"[[["audioinput","tone","Test tone"]],["audio","Test tone","live",true],{"deviceId":"tone","groupId":"","sampleRate":48000,"channelCount":1,"echoCancellation":false,"noiseSuppression":false,"autoGainControl":false},["audio/wav",true,1,48000,16],[true,true,440,0.5],["start","pause","resume","dataavailable","stop"],[true,16000,4294967259,440,0.5,0,true],["inactive",false,"ended"]]"#
  );
}

#[test]
fn web_audio_reads_the_microphone() {
  let engine = microphone();
  engine
    .eval(
      "run(async () => {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 2 } }), context = new AudioContext({ sampleRate: 16000 });
        const source = context.createMediaStreamSource(stream), analyser = context.createAnalyser(), low = context.createBiquadFilter(), quiet = context.createAnalyser(), processor = context.createScriptProcessor(1024, 1, 1), half = context.createGain(), both = context.createAnalyser();
        low.frequency.value = 40;
        analyser.smoothingTimeConstant = 0;
        source.connect(analyser);
        source.connect(low).connect(quiet);
        // A node after two paths gets their sum.
        half.gain.value = 0.5;
        source.connect(both);
        source.connect(half).connect(both);
        source.connect(processor).connect(context.destination);
        const buffers = [], started = performance.now(), due = since => (performance.now() - since) * 16 / 1024;
        processor.onaudioprocess = event => buffers.push([event.inputBuffer.sampleRate, event.inputBuffer.length, event.inputBuffer.numberOfChannels, hertz(event.inputBuffer.getChannelData(0), 16000), peak(event.inputBuffer.getChannelData(0))]);
        await sleep(400);
        const steady = Math.abs(buffers.length - due(started)) < 2.5 || [buffers.length, due(started)];
        const wave = new Float32Array(analyser.fftSize), bytes = new Uint8Array(analyser.fftSize), levels = new Float32Array(analyser.frequencyBinCount), bars = new Uint8Array(analyser.frequencyBinCount), filtered = new Float32Array(2048);
        analyser.getFloatTimeDomainData(wave);
        analyser.getByteTimeDomainData(bytes);
        analyser.getFloatFrequencyData(levels);
        analyser.getByteFrequencyData(bars);
        quiet.getFloatTimeDomainData(filtered);
        const sum = new Float32Array(2048);
        both.getFloatTimeDomainData(sum);
        const top = levels.indexOf(Math.max(...levels)), count = buffers.length;
        // A suspended context, a source without outputs and an ended track give no more buffers.
        // The sound of the time that a context was suspended does not come when it resumes.
        await context.suspend();
        await sleep(400);
        const suspended = buffers.length - count;
        const again = performance.now();
        await context.resume();
        await sleep(100);
        const resumed = buffers.length > count && buffers.length - count < due(again) + 2.5 || [buffers.length - count, due(again)];
        stream.getTracks()[0].stop();
        const ended = buffers.length;
        await sleep(150);
        return [buffers[2], steady, hertz(wave, 16000), peak(wave), Math.round(Math.max(...bytes) / 4), Math.round(Math.min(...bytes) / 4), top * 16000 / analyser.fftSize, Math.round(levels[top]), bars[top], bars[top + 200], peak(filtered.subarray(1024)) < 0.1, hertz(sum, 16000), peak(sum),
          suspended, resumed, buffers.length - ended, MediaRecorder.isTypeSupported('audio/webm'), (() => { try { new MediaRecorder(stream, { mimeType: 'audio/webm' }); } catch (error) { return error.name; } })(),
          await navigator.mediaDevices.getUserMedia({ video: true }).catch(error => error.name), await navigator.mediaDevices.getUserMedia({}).catch(error => error.name), (await navigator.permissions.query({ name: 'microphone' })).state];
      })",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(&engine, "globalThis.result ?? 'pending'"),
    r#"[[16000,1024,1,440,0.5],true,440,0.5,48,16,437.5,-20,255,0,true,440,0.8,0,true,0,false,"NotSupportedError","NotFoundError","TypeError","granted"]"#
  );
}

// Decodes tests/media/tone.wav into `buffer` and lists the audio elements that play. A gain of 0 keeps them silent.
fn decoded() -> (Rc<RefCell<Host>>, JsContext) {
  use base64::Engine;
  let (host, engine, _) = page(omapp_runtime::bundle::Features::NONE);
  let tone =
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/tone.wav")).unwrap();
  let tone = base64::engine::general_purpose::STANDARD.encode(tone);
  engine
    .eval(
      &format!(
        "globalThis.urls = []; globalThis.played = []; globalThis.state = 'pending';
        const [create, revoke, play] = [URL.createObjectURL, URL.revokeObjectURL, HTMLMediaElement.prototype.play];
        URL.createObjectURL = blob => {{ const url = create(blob); urls.push(url); return url; }};
        URL.revokeObjectURL = url => {{ urls.splice(urls.indexOf(url), 1); revoke(url); }};
        HTMLMediaElement.prototype.play = function () {{ if (!played.includes(this)) played.push(this); return play.call(this); }};
        globalThis.live = new AudioContext(); globalThis.quiet = live.createGain(); quiet.gain.value = 0; quiet.connect(live.destination);
        globalThis.tone = Uint8Array.fromBase64('{tone}').buffer;
        globalThis.source = () => {{ const node = live.createBufferSource(); node.buffer = buffer; node.loop = true; node.connect(quiet); return node; }};
        live.decodeAudioData(tone).then(value => {{ globalThis.buffer = value; state = 'ok'; }}, error => state = String(error));"
      ),
      "media-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "state"), "ok");
  (host, engine)
}

#[test]
fn decoded_audio_frees_its_file() {
  let (_host, engine) = decoded();
  engine
    .eval(
      "const before = urls.length; live.decodeAudioData(new ArrayBuffer(8)).catch(error => state = error.name + (urls.length - before)); state = 'pending'",
      "media-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "state"), "EncodingError0");
  engine
    .eval("globalThis.buffer = null", "media-test")
    .unwrap();
  for _ in 0..500 {
    engine.collect_garbage();
    engine.tick().unwrap();
    if engine.eval("urls.length", "media-test").unwrap() == "0" {
      return;
    }
    std::thread::sleep(Duration::from_millis(2));
  }
  panic!("The encoded file stays");
}

#[test]
fn decoded_audio_stops_at_its_stop_time() {
  let (_host, engine) = decoded();
  engine
    .eval(
      "globalThis.ends = []; const begin = live.currentTime;
      const later = source(); later.onended = () => ends.push(['later', live.currentTime - begin >= .3, played[0]._open]); later.start(); later.stop(begin + .3);
      setTimeout(() => { const now = source(); now.onended = () => ends.push(['now', live.currentTime - begin < 5]); now.start(); now.stop(); now.stop(); }, 400);",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "ends.length === 2 ? ends.join(';') : 'pending ' + ends"
    ),
    "later,true,false;now,true"
  );
}

#[test]
fn audio_contexts_hold_their_sounds_and_clock_while_suspended() {
  let (_host, engine) = decoded();
  engine
    .eval(
      "globalThis.ends = 0; const node = source(); node.onended = () => ends++; node.start();
      const tone = live.createOscillator(); tone.connect(quiet); tone.onended = () => ends++; tone.start(); tone.stop(live.currentTime + .4);",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    wait(
      &engine,
      "played.length === 2 && played.every(audio => audio._open) ? 'playing' : 'pending'"
    ),
    "playing"
  );
  engine
    .eval(
      "live.suspend(); globalThis.at = live.currentTime; state = 'pending'; setTimeout(() => state = [live.currentTime === at, played.every(audio => audio.paused), ends].join(), 600)",
      "media-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "state"), "true,true,0");
  engine
    .eval(
      "live.resume(); state = [live.currentTime - at < .3, played.every(audio => !audio.paused)].join()",
      "media-test",
    )
    .unwrap();
  assert_eq!(engine.eval("state", "media-test").unwrap(), "true,true");
  assert_eq!(
    wait(&engine, "ends === 1 ? 'ended' : 'pending ' + ends"),
    "ended"
  );
  engine
    .eval(
      "live.close(); state = [live.state, played.some(audio => audio._open), urls.length].join()",
      "media-test",
    )
    .unwrap();
  assert_eq!(
    engine.eval("state", "media-test").unwrap(),
    "closed,false,1"
  );
}

#[test]
fn a_rate_of_zero_holds_the_media() {
  let (_host, engine, base) = page(omapp_runtime::bundle::Features::NONE);
  engine
    .eval(
      &format!("globalThis.media = document.createElement('audio'); media.muted = true; media.src = '{base}tone.wav'; media.playbackRate = 0; media.play(); globalThis.state = 'pending'; setTimeout(() => state = [media.paused, media.playbackRate, media.currentTime, media.readyState].join(), 1000)"),
      "media-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "state"), "false,0,0,4");
  engine.eval("media.playbackRate = 4", "media-test").unwrap();
  assert_eq!(wait(&engine, "media.ended ? 'ended' : 'pending'"), "ended");
}
