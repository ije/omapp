use super::*;

#[test]
#[ignore = "requires the macOS window server"]
fn scrollbars_fade_after_a_drag_that_ends_outside_the_window() {
  run_hidden(
    r#"
        await load('page.html');
        const input = body => MCP('input', { window: win.id, ...body });
        // Counts the device pixels of the bar's column that are not the white page.
        const knob = async () => (await win.webContents.capturePage({ x: 393, y: 0, width: 1, height: 200 })).toBitmap().filter((value, index) => index % 4 === 0 && value < 250).length;
        await input({ action: 'drag', x: 393, y: 15, to_x: 600, to_y: 60 });
        const [held, top] = [await knob(), await run("document.getElementById('s').scrollTop")];
        await new Promise(resolve => setTimeout(resolve, 1600));
        const idle = await knob();
        if (!held || !top || idle) fail('bar after the drag: ' + held + ' knob pixels at ' + top + ', then ' + idle);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff;overflow:hidden'>\
             <div id=s style='width:400px;height:200px;overflow:auto'><div style='height:3000px'></div></div></body>",
    )],
  );
}

// The places come from Chrome with overlay scroll bars on macOS, in CSS pixels at scale 2.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the macOS window server"]
fn overlay_scrollbars_have_the_places_of_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        // One capture for all places, because the bars fade out after a second.
        const shot = async () => (await win.webContents.capturePage({ x: 0, y: 0, width: 250, height: 200 })).toBitmap().filter((_, index) => index % 4 === 0);
        const across = (pixels, x, y) => [...pixels.subarray((y * 500 + x + 80) * 2, (y * 500 + x + 100) * 2)];
        const knob = row => [row.findIndex(value => value < 160) / 2 - 20, row.findLastIndex(value => value < 160) / 2 - 19.5].join();
        const down = (pixels, x) => {
          const values = [...pixels].filter((_, index) => index % 500 === x * 2);
          return [values.findIndex(value => value < 160) / 2, values.findLastIndex(value => value < 160) / 2 + .5].join();
        };
        await run("for (const box of document.querySelectorAll('div div')) box.scrollTop = 20");
        await draw();
        const still = await shot();
        const idle = [knob(across(still, 0, 24)), down(still, 94), knob(across(still, 150, 24)), down(still, 245)].join(' ');
        if (idle !== '-9,-2 6,42 -7.5,-1.5 6,42') fail('idle: ' + idle);
        for (const [left, want] of [[0, '-13,-2'], [150, '-11,-2']]) {
          await MCP('input', { window: win.id, action: 'move', x: left + 95, y: 25 });
          await draw();
          const hovered = await shot();
          const [thumb, track] = [knob(across(hovered, left, 24)), across(hovered, left, 150)];
          const edge = track.findIndex(value => value < 240) / 2 - 20;
          if (thumb !== want || edge !== (left ? -14 : -16)) fail('hovered: ' + thumb + ' ' + edge);
        }
        "#,
    &[(
      "page.html",
      "<!doctype html><body style='margin:0;background:#fff'><style>div div{position:absolute;top:0;width:100px;height:200px;overflow:auto}\
             p{margin:0;height:1000px}</style><div><div><p></p></div><div style='left:150px;scrollbar-width:thin'><p></p></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn background_images_decode_and_draw() {
  run_hidden(
    r#"
        await load('page.html');
        const red = async () => {
            const bytes = (await win.webContents.capturePage({ x: 10, y: 10, width: 40, height: 40 })).toBitmap();
            let count = 0;
            for (let i = 0; i < bytes.length; i += 4) if (bytes[i + 2] > 200 && bytes[i + 1] < 60 && bytes[i] < 60) count++;
            return count;
        };
        await appears(red, count => count >= 1600, 'the background image');
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><div style='width:60px;height:60px;background-size:100% 100%;\
             background-image:url(data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn shadow_tree_tops_do_not_share_styles_with_light_boxes() {
  run_hidden(
    r#"
        await load('page.html');
        await draw(3);
        const width = await run("document.getElementById('outer').shadowRoot.getElementById('mid').getBoundingClientRect().width === innerWidth");
        if (!width) fail('nested host is not as wide as the page');
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><div id=outer></div><div id=other></div><script>\
             const outer = document.getElementById('outer'), s1 = outer.attachShadow({ mode: 'open' });\
             s1.innerHTML = '<div id=mid></div><button>b1</button>';\
             s1.getElementById('mid').attachShadow({ mode: 'open' }).innerHTML = '<button>b2</button>';\
             document.getElementById('other').attachShadow({ mode: 'open' }).innerHTML = '<button>b3</button>';\
             </script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_boxes_draw_their_outlines_on_each_row() {
  run_hidden(
    r#"
        await load('page.html');
        // Counts the blue device pixels (BGRA) of each row of the paragraph.
        const pixels = async top => { const bytes = (await win.webContents.capturePage({ x: 0, y: top, width: 200, height: 20 })).toBitmap(); let count = 0; for (let at = 0; at < bytes.length; at += 4) if (bytes[at] > 200 && bytes[at + 1] < 80 && bytes[at + 2] < 80) count++; return count; };
        const rows = [await pixels(0), await pixels(20)];
        if (!(rows[0] > 100 && rows[1] > 100)) fail('outline pixels: ' + rows);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff'><p style='margin:0;width:150px;font:16px/20px sans-serif'>\
             x <a href='#x' style='outline:2px solid #0000ff;color:#000;text-decoration:none'>an outlined link that wraps</a> y</p></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn window_focus_and_blur_reach_the_page_like_chrome() {
  run_hidden_with_hooks(
    r#"
        const expect = async (step, code, value) => { const got = await run(code); if (got !== value) fail(step + ': ' + got + ' instead of ' + value); };
        await load('focus.html');
        await expect('hidden window', "[document.hasFocus(), document.activeElement.localName].join()", 'false,body');
        await expect('focus without events', "t.focus(), [document.activeElement.id, log.splice(0).join(), t.matches(':focus')].join()", 't,,false');
        await expect('window focus', "__omappDispatch('window:focus', []), [document.hasFocus(), log.splice(0).join(), t.matches(':focus'), document.body.matches(':focus-within')].join()", 'true,focus:win,focus:t,focusin:t,true,true');
        await run("__omappInput('か', null, null, true, [1, 1])");
        await expect('window blur', "__omappDispatch('window:blur', []), [document.hasFocus(), document.activeElement.id, log.splice(0).join(), t.value, __omappEditing().marked, t.matches(':focus')].join()", 'false,t,compositionend:か:t,blur:t,focusout:t,blur:win,か,,false');
        await expect('blur without events', "t.blur(), [document.activeElement.localName, log.splice(0).join()].join()", 'body,');
        "#,
    &[(
      "focus.html",
      "<body><textarea id=t></textarea><script>globalThis.log = []; globalThis.t = document.getElementById('t');\
             for (const type of ['focus', 'blur', 'focusin', 'focusout', 'compositionend']) addEventListener(type, event => log.push(type + (event.data ? ':' + event.data : '') + ':' + (event.target === window ? 'win' : event.target.id)), true);</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn shadow_hosts_take_pseudo_elements_and_container_rules() {
  run_hidden(
    r#"
        const state = "(r => [r.width, r.height, getComputedStyle(card).color, empty.getBoundingClientRect().height].join())(card.getBoundingClientRect())";
        const expect = async (step, code, value) => {
            await run(code);
            await draw(3);
            const got = await run(state);
            if (got !== value) fail(step + ': ' + got + ' instead of ' + value);
        };
        await load('host.html');
        await expect('first', '0', '200,58,rgb(0, 128, 0),9');
        await expect('class', "card.classList.remove('on')", '200,48,rgb(0, 128, 0),9');
        await expect('wide', "outer.style.width = '600px'", '300,56,rgb(0, 128, 0),9');
        await expect('narrow', "outer.style.width = '200px'", '100,33,rgb(0, 0, 0),9');
        "#,
    &[(
      "host.html",
      "<body style='margin:0'><div id=outer style='width:400px;container-type:inline-size'>\
             <x-card id=card class=on><span>s</span></x-card><div id=empty></div></div>\
             <style>#empty{width:100px;container-type:inline-size}\
             @container (width < 150px){#empty::before{content:'';display:block;height:9px}}</style><script>\
             globalThis.outer = document.getElementById('outer'); globalThis.card = document.getElementById('card');\
             globalThis.empty = document.getElementById('empty');\
             card.attachShadow({mode:'open'}).innerHTML = `<style>\
             :host{display:block;container-type:inline-size;width:50cqw}\
             @container (width > 300px){:host{color:rgb(0, 128, 0)}}\
             :host::before{content:'';display:block;height:15cqw}\
             @container (width < 250px){:host::after{content:'';display:block;height:7px}}\
             :host(.on)::before{height:20cqw}\
             slot{display:block;width:100px;container-type:inline-size}\
             @container (width < 150px){::slotted(span){display:block;height:11px}}\
             </style><slot></slot>`;</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn slotted_and_part_pseudo_elements_paint_and_query_inner_containers() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse().join();
        const state = "['s', 'p', 'q'].map(id => (id == 's' ? slotted : shadow.getElementById(id)).getBoundingClientRect().height).join()";
        const expect = async (step, code, value) => {
            await run(code);
            await draw(3);
            const got = await run(state);
            if (got !== value) fail(step + ': ' + got + ' instead of ' + value);
        };
        await load('parts.html');
        await expect('first', '0', '9,7,5');
        const green = await pixel(5, 5);
        if (green !== '0,128,0') fail('slotted ::before pixel: ' + green);
        await expect('wide', "shadow.getElementById('in').style.width = '200px'", '9,0,5');
        await expect('narrow', "shadow.getElementById('in').style.width = '100px'", '9,7,5');
        await expect('class', "slotted.className = ''", '0,7,5');
        "#,
    &[(
      "parts.html",
      "<body style='margin:0;background:white'><div id=outer style='width:400px;container-type:inline-size'>\
             <x-card id=card><span id=s class=a></span></x-card></div>\
             <style>@container (width < 150px){#card::part(p)::after{content:'';display:block;height:7px}}</style><script>\
             globalThis.slotted = document.getElementById('s');\
             globalThis.shadow = document.getElementById('card').attachShadow({mode:'open'});\
             shadow.innerHTML = `<style>:host{display:block}::slotted(span){display:block}\
             ::slotted(.a)::before{content:'';display:block;height:9px;background:rgb(0, 128, 0)}\
             #in{width:100px;container-type:inline-size}:host::part(q)::before{content:'';display:block;height:5px}\
             </style><slot></slot><div id=in><div id=p part=p></div></div><div id=q part=q></div>`;</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn transformed_boxes_far_from_the_window_draw_where_their_transforms_move_them() {
  // Paint leaves out a transformed box by the place that its transform gives the boxes in it.
  run_hidden(
    r#"
        win.setContentSize(400, 300);
        await load('page.html');
        const green = async (x, y) => {
            const b = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            return b[1] > 100 && b[0] < 60 && b[2] < 60;
        };
        for (const top of [0, 2600, 5000, 0]) {
            await run(`scrollTo(0, ${top}); 0`);
            await draw();
            const want = top ? [] : [[40, 40], [230, 40]];
            for (const [x, y] of [[40, 40], [230, 40]]) {
                if (await green(x, y) !== want.some(([a, b]) => a === x && b === y)) fail(`at ${top}: ${x},${y} `);
            }
        }
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white;height:9000px'>\
             <div style='position:absolute;left:10px;top:4000px;width:60px;height:60px;background:green;\
             transform:translateY(-3990px) rotate(10deg)'></div>\
             <div style='position:absolute;left:200px;top:5000px'><div style='width:60px;height:60px;\
             background:green;transform:translateY(-4960px) rotate(45deg)'></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn borders_that_the_interest_area_cut_draw_after_a_scroll_jump() {
  // Debug builds check each copied paint against a fresh one. Rows below a short window are not painted.
  run_hidden(
    r#"
        win.setContentSize(800, 600);
        await load('rows.html');
        await draw();
        for (const top of [510, 37, 1500, 1499]) {
            await run(`document.getElementById('s').scrollTop = ${top}`);
            await draw(2);
        }
        "#,
    &[(
      "rows.html",
      "<body style='margin:8px;font:12px/16px Helvetica'><style>\
             #s{width:150px;height:200px;overflow:auto;border:1px solid}\
             #s div{height:40px;border-bottom:1px solid #ccc;box-sizing:border-box}\
             #s div:nth-child(3n){border-top:2px solid #c66}</style><div id=s>\
             <div>0</div><div>1</div><div>2</div><div>3</div><div>4</div><div>5</div><div>6</div><div>7</div>\
             <div>8</div><div>9</div><div>10</div><div>11</div><div>12</div><div>13</div><div>14</div><div>15</div>\
             <div>16</div><div>17</div><div>18</div><div>19</div><div>20</div><div>21</div><div>22</div><div>23</div>\
             <div>24</div><div>25</div><div>26</div><div>27</div><div>28</div><div>29</div><div>30</div><div>31</div>\
             <div>32</div><div>33</div><div>34</div><div>35</div><div>36</div><div>37</div><div>38</div><div>39</div>\
             <div>40</div><div>41</div><div>42</div><div>43</div><div>44</div><div>45</div><div>46</div><div>47</div>\
             </div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn scrolled_copies_follow_offsets_outlines_and_moving_interest_areas() {
  // Debug builds check each copied paint and kept prepaint against a fresh one.
  run_hidden(
    r#"
        await load('copies.html');
        for (let index = 0; index < 120; index++) {
            await run('scrollBy(0, 7)');
            await draw();
        }
        "#,
    &[(
      "copies.html",
      "<body style='margin:0;height:4000px'><style>\
             .b{width:180px;height:40px;margin:8px;background:#9cf;box-shadow:0 2px 6px #0006}\
             </style><div style='filter:drop-shadow(0 0 1px red);position:relative;z-index:1'>\
             <div class=b style='outline:2px solid #333'></div>\
             <div class=b style='position:absolute;left:200px;top:0;transform:translate(30px,5px)'></div>\
             <div class=b style='position:relative;z-index:2'></div></div>\
             <div style='height:900px'></div><input style='width:180px;height:30px;border:2px solid #333'>\
             <div style='filter:opacity(.9)'><div class=b style='outline:2px solid #333'></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn scrolls_outside_the_interest_area_shift_their_boxes() {
  // #s is below the interest area of the page, so its content has an empty clip. Its transformed rows, as in a
  // virtual list, keep it from becoming a spacer. Each step scrolls it and reads the geometry of a row, like the
  // scroll handler of a virtual list. Debug builds check each shifted prepaint against a fresh one.
  let rows = (0..40)
    .map(|index| {
      format!(
        "<div id=r{index} class=r style='transform:translateY({}px)'>row {index}</div>",
        index * 40
      )
    })
    .collect::<String>();
  let text = run_hidden(
    r#"
        console.log('LAYOUT_COUNTS');
        await load('rows.html');
        await draw();
        for (let step = 1; step <= 12; step++) {
            const top = await run(`(() => { document.getElementById('s').scrollTop = ${step * 30}; return document.getElementById('r5').getBoundingClientRect().top })()`);
            if (top !== 1700 - step * 30) fail('row at ' + top + ' after step ' + step);
            await draw();
        }
        await run('scrollTo(0, 1400)');
        await draw();
        // Bitmaps are BGRA. Row 11, a blue one, is at 205px.
        const pixel = (await win.webContents.capturePage({x: 20, y: 205, width: 1, height: 1})).toBitmap();
        if (pixel[0] < 200 || pixel[2] > 60) fail('row 11 is not drawn: ' + Array.from(pixel.slice(0, 4)));
        "#,
    &[(
      "rows.html",
      &format!(
        "<body style='margin:0;height:3000px'><style>#b{{position:relative;height:1600px}}\
         .r{{position:absolute;left:0;right:0;height:40px}}.r:nth-child(even){{background:#00f}}</style>\
         <div style='height:1500px'></div><div id=s style='width:200px;height:200px;overflow:auto'>\
         <div id=b>{rows}</div></div></body>"
      ),
    )],
  );
  // Only debug builds count the work.
  if cfg!(debug_assertions) {
    let shifts = (text.lines())
      .filter_map(|line| line.split(" Shifts=").nth(1))
      .filter_map(|rest| rest.split(' ').next()?.parse::<u32>().ok())
      .sum::<u32>();
    assert!(shifts > 0, "{text}");
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn shifted_boxes_keep_the_viewports_of_the_scrolls_in_them() {
  // Each second step paints #b again while the box around the scroll in it shifts. In the next step #b
  // shifts, and the regions of the rows must keep the viewport of the scroll. Debug builds check each shifted
  // prepaint against a fresh one.
  let rows = "<div class=i></div>".repeat(12);
  run_hidden(
    r#"
        await load('rows.html');
        for (let step = 0; step < 30; step++) {
            await run('step()');
            await draw();
        }
        "#,
    &[(
      "rows.html",
      &format!(
        "<body style='margin:0;height:3000px'><style>#b{{padding:100px 8px;background:#eef}}\
         .s{{width:150px;height:100px;overflow:auto;background:#fff}}.i{{height:24px;cursor:pointer;border-bottom:1px solid}}\
         </style><div id=b><div><div class=s>{rows}</div></div></div><script>let n = 0;\
         globalThis.step = () => {{ scrollBy(0, n < 15 ? 5 : -5); b.getBoundingClientRect(); if (n++ % 2 === 0) b.style.background = n % 4 === 1 ? '#efe' : '#eef'; }};\
         const b = document.getElementById('b');</script></body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn listed_boxes_in_layers_keep_copies_of_their_paint_in_place() {
  // A z-indexed row in an opacity layer takes its mask from prepaint, which holds the interest area of the page
  // scroll outside the layer. Debug builds check each copied paint against a fresh one.
  let rows = (0..60)
    .map(|i| format!("<div style='opacity:.9'><div class=y>row {i}</div></div>"))
    .collect::<String>();
  run_hidden(
    r#"
        await load('rows.html');
        const click = async (x, y) => {
          await MCP('input', {window:win.id, action:'click', x, y});
        };
        for (let step = 1; step <= 40; step++) {
          const offset = 53 * (step <= 20 ? step : 40 - step);
          await run('scrollTo(0,' + offset + ')');
          const y = step % 2 ? 22 : (210 - offset % 110) % 110;
          const inside = (offset + y) % 110 < 90;
          const row = Math.floor((offset + y) / 110);
          const pixel = (await win.webContents.capturePage({x:100, y, width:1, height:1})).toBitmap();
          if (pixel[0] < 240 || (inside ? pixel[2] > 70 || pixel[1] > 175 : pixel[2] < 240))
            fail('listed row at ' + offset + ' pixel ' + Array.from(pixel.slice(0,4)));
          if (step % 3 === 0) {
            await click(100, y);
            const hit = await run('lastHit');
            if (hit !== (inside ? 'row ' + row : 'gap')) fail('click at ' + offset + ' hit ' + hit);
          }
        }
        "#,
    &[(
      "rows.html",
      &format!(
        "<body style='margin:0;height:6000px;background:white'><style>.y{{height:90px;margin-bottom:20px;background:#08f;\
         position:relative;z-index:1}}</style><div style='position:absolute;top:0;width:300px'>{rows}</div>\
         <script>var lastHit=''; addEventListener('click', e => lastHit = e.target.className === 'y' ? e.target.textContent : 'gap');</script></body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svgs_far_outside_the_window_draw_as_copies_of_their_paint() {
  // The icon at the top of a tall row goes far outside the window while the row still shows. Debug builds check
  // each copied paint against a fresh one.
  let rows = (0..40)
    .map(|i| {
      format!(
        "<div class=r><svg width=14 height=14><circle cx=7 cy=7 r=6 fill=#36c /></svg>{i}</div>"
      )
    })
    .collect::<String>();
  run_hidden(
    r#"
        await load('rows.html');
        for (let step = 0; step < 60; step++) {
            await run('scrollBy(0, 53)');
            await draw();
        }
        "#,
    &[(
      "rows.html",
      &format!(
        "<body style='margin:0'><style>.r{{height:400px;border-top:1px solid}}</style>{rows}</body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn gradients_that_scroll_into_view_draw_while_the_rest_copies() {
  // Each box rasters its gradient in its first paint, while the boxes above copy their last paint. Debug builds
  // check each copied paint against a fresh one.
  let rows = (0..40)
        .map(|i| {
            let [r, b] = [i * 6, 255 - i * 6];
            format!("<div id=b{i} style='height:60px;background:linear-gradient(rgb({r},0,{b}),rgb({r},0,{b}))'></div>")
        })
        .collect::<String>();
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).join();
        await load('rows.html');
        const seen = [];
        for (let step = 0; step < 12; step++) {
            await run('scrollBy(0, 53)');
            await draw();
            const want = await run("(i => [255 - i * 6, 0, i * 6].join())(Math.floor((scrollY + 250) / 60))");
            const got = await pixel(20, 250);
            if (got !== want) seen.push(step + ':' + got + '!=' + want);
        }
        if (seen.length) fail('gradients: ' + seen.join(' '));
        "#,
    &[(
      "rows.html",
      &format!("<body style='margin:0'>{rows}</body>"),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn z_indexed_boxes_keep_the_cuts_of_scrolls_between_them_and_their_context() {
  // The red boxes paint in the root context, cut by the viewports of the scrolls around them. A page scroll moves
  // the viewport of #a with them, and a scroll of #b moves #c but not the viewport of #b. Debug builds check each
  // shifted prepaint and copied paint against a fresh one.
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).join();
        const edge = async id => JSON.parse(await run(`(r => JSON.stringify([r.top, r.bottom]))(document.getElementById('${id}').getBoundingClientRect())`));
        await load('cuts.html');
        const seen = [];
        for (let step = 0; step < 12; step++) {
            await run('scrollBy(0, 7)');
            await draw();
            const [, bottom] = await edge('a');
            seen.push(await pixel(50, bottom - 3) + '/' + await pixel(50, bottom + 3));
        }
        await run('scrollTo(0, 0)');
        await draw();
        for (let step = 0; step < 12; step++) {
            await run("document.getElementById('b').scrollTop += 5");
            await draw();
            const [top] = await edge('b');
            seen.push(await pixel(250, top + 3) + '/' + await pixel(250, top - 3));
        }
        if (seen.some(pair => pair !== '0,0,255/255,255,255')) fail('cuts: ' + seen.join(' '));
        "#,
    &[(
      "cuts.html",
      "<body style='margin:0;height:3000px;background:#fff'><style>\
             .s{overflow:auto;scrollbar-width:none;width:150px;height:100px;background:#fff}\
             .r{position:absolute;left:0;top:-200px;width:100px;height:600px;background:#f00;z-index:1}</style>\
             <div id=a class=s style='position:absolute;top:110px;left:0'>\
             <div style='position:relative;height:300px'><div class=r></div></div></div>\
             <div id=b class=s style='position:absolute;top:60px;left:200px;height:150px'><div style='height:600px'>\
             <div id=c class=s><div style='position:relative;height:300px'><div class=r></div></div></div></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn fixed_root_backgrounds_fill_the_viewport_like_chrome() {
  run_hidden(
    r#"
        await load('fixed.html');
        for (const top of [0, 500]) {
            await run(`scrollTo(0, ${top})`);
            const image = await win.webContents.capturePage();
            const { width, height } = image.getSize(), bitmap = image.toBitmap();
            const pixel = y => [...bitmap.subarray(4 * (y * width + 200), 4 * (y * width + 200) + 3)].reverse();
            const [first, last] = [pixel(1), pixel(height - 2)];
            if (!(first[0] > 245 && first[2] < 10 && last[2] > 245 && last[0] < 10)) fail(top + ': ' + first + ' ' + last);
        }
        "#,
    &[(
      "fixed.html",
      "<body style='margin:0;height:2000px'><style>html{background:linear-gradient(#f00,#00f) fixed}</style></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn borders_outlines_and_spaced_tiles_paint_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('paint.html');
        const near = (got, want) => got.every((value, at) => Math.abs(value - want[at]) < 12);
        const one = __omapp.screen.getPrimaryDisplay().scaleFactor === 1;
        const checks = [
            ['border above an image layer', 15, 5, [128, 0, 0]],
            ['groove outline, top', 150, 13, [116, 87, 58]],
            ['groove outline, bottom', 150, 76, [255, 191, 128]],
            ['gap between spaced tiles', 270, 40, [255, 255, 255]],
            ['spaced tile', 300, 40, [0, 0, 255]],
            ['corner of a wider dashed side', 285, 101, [170, 0, 0]],
            ['first dot beside a side without a border', 21, 124, [0, 0, 170]],
            ['rounded dashes start after the top left corner', 49, 161, [170, 0, 0]],
            // Like Chrome, the dashes start at another place at a scale of 1.
            ['gap of a rounded border', one ? 55 : 53, 161, [255, 255, 255]],
            ['next rounded dash', one ? 59 : 55, 161, [170, 0, 0]],
            ['square corner of a partly rounded dashed border', 308, 161, [170, 0, 0]],
            ['other square corner', 201, 218, [170, 0, 0]],
            ['dot on a square corner of a partly rounded border', 348, 162, [170, 0, 0]],
        ];
        for (const [name, x, y, want] of checks) {
            const got = await pixel(x, y);
            if (!near(got, want)) fail(name + ': ' + got);
        }
        "#,
    &[(
      "paint.html",
      "<body style='margin:0;background:#fff'>\
             <div style='position:absolute;left:0;top:0;width:60px;height:60px;border:10px solid rgba(0,0,0,.5);background:linear-gradient(#f00,#f00)'></div>\
             <div style='position:absolute;left:120px;top:20px;width:60px;height:50px;outline:8px groove rgb(200,150,100)'></div>\
             <div style='position:absolute;left:220px;top:20px;width:100px;height:40px;background:linear-gradient(#00f,#00f) 0 0/40px 40px space'></div>\
             <div style='position:absolute;left:220px;top:100px;width:60px;height:40px;border-style:dashed;border-color:#a00;border-width:2px 8px 4px 1px'></div>\
             <div style='position:absolute;left:20px;top:120px;width:100px;height:20px;border-style:dotted;border-color:#00a;border-width:6px 0 2px 0'></div>\
             <div style='position:absolute;left:40px;top:160px;width:106px;height:52px;border:2px dashed #a00;border-radius:8px'></div>\
             <div style='position:absolute;left:200px;top:160px;width:102px;height:52px;border:4px dashed #a00;border-radius:20px 0 0 0'></div>\
             <div style='position:absolute;left:346px;top:160px;width:102px;height:52px;border:4px dotted #a00;border-radius:0 20px 0 20px'></div>\
             </body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn text_strokes_draw_hollow_glyphs_like_chrome() {
  run_hidden(
    r#"
        await load('stroke.html');
        await draw();
        // One row through the middle of the `I`, as [red, green, blue] per pixel.
        const row = async y => {
            const bytes = (await win.webContents.capturePage({ x: 0, y, width: 100, height: 1 })).toBitmap();
            return Array.from({ length: 100 }, (_, x) => [bytes[x * 4 + 2], bytes[x * 4 + 1], bytes[x * 4]]);
        };
        // Runs of pixels: b for the stroke, w for white or the fill.
        const runs = (pixels, stroke) => pixels.map(([r, g, b]) => stroke(r, g, b) ? 'b' : 'w').join('').replace(/(.)\1*/g, '$1');
        const blue = (r, g, b) => b > 200 && r < 100 && g < 100;
        if (runs(await row(60), blue) !== 'wbwbw') fail('hollow stroke: ' + runs(await row(60), blue));
        const green = (r, g, b) => g > 100 && r < 80 && b < 80;
        if (runs(await row(160), green) !== 'wbwbw') fail('strokeText: ' + runs(await row(160), green));
        const selected = await row(260);
        if (selected.some(pixel => blue(...pixel))) fail('a ::selection style keeps the stroke');
        "#,
    &[(
      "stroke.html",
      "<style>body{margin:0;background:#fff}div{height:100px;font:700 100px/100px Helvetica;-webkit-text-stroke:4px #00f;-webkit-text-fill-color:transparent}\
             #s::selection{background:#fff}</style>\
             <div>I</div><canvas id=c width=100 height=100 style=display:block></canvas><div id=s>I</div>\
             <script>const x=document.getElementById('c').getContext('2d');x.font='700 100px Helvetica';x.lineWidth=4;x.strokeStyle='#0a0';x.strokeText('I',0,95);\
             const r=document.createRange();r.selectNodeContents(document.getElementById('s'));getSelection().addRange(r)</script>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn emphasis_marks_draw_over_letters_and_grow_the_line_like_chrome() {
  run_hidden(
    r#"
        await load('marks.html');
        await draw();
        const bytes = (await win.webContents.capturePage({ x: 0, y: 0, width: 200, height: 200 })).toBitmap();
        // The capture has device pixels.
        const scale = Math.round(Math.sqrt(bytes.length / 160000));
        const pixel = (x, y) => [2, 1, 0].map(at => bytes[(y * scale * 200 * scale + x * scale) * 4 + at]);
        // Runs of marks in the row with the most of them, in a band of rows.
        const marks = (from, to, ink) => {
            let best = '';
            for (let y = from; y < to; y++) {
                const row = Array.from({ length: 200 }, (_, x) => ink(...pixel(x, y)) ? 'm' : 'w').join('').replace(/(.)\1*/g, '$1');
                if (row.length > best.length) best = row;
            }
            return best;
        };
        const red = (r, g, b) => r > 200 && g < 80 && b < 80, blue = (r, g, b) => b > 200 && r < 80 && g < 80;
        // Two letters with a space between them get two marks, over the text in a line that grew for them.
        if (marks(0, 20, red) !== 'wmwmw') fail('marks over: ' + marks(0, 20, red));
        if (marks(30, 60, red) !== 'w') fail('marks inside the line: ' + marks(30, 60, red));
        if (marks(100, 150, blue) !== 'wmwmw') fail('marks under: ' + marks(100, 150, blue));
        const height = await win.webContents.executeJavaScript('document.getElementById("a").getBoundingClientRect().height');
        if (height !== 59) fail('line height: ' + height);
        "#,
    &[(
      "marks.html",
      "<style>body{margin:0;background:#fff}div{font:40px/1 Helvetica;display:flow-root;padding-left:10px}</style>\
             <div id=a style='text-emphasis:circle #f00'>I I</div>\
             <div style='text-emphasis:circle #00f;text-emphasis-position:under'>I, I</div>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn emphasis_marks_grow_lines_only_on_their_side_like_chrome() {
  // Marks reach half the font size beyond the em box. A line with a negative leading grows only on the side of its
  // marks, and its other side stays the line height. Chrome's heights at device scale 2 and 1; each block has a
  // border so that no block borrows room from the one before it.
  let cases = [
    ("16px/20px Helvetica", "over", 26., 27.),
    ("16px/20px Helvetica", "under", 26.5, 26.),
    ("16px Helvetica", "over", 25., 26.),
    ("16px Helvetica", "under", 26., 25.),
    ("30px/30px Helvetica", "over", 44.5, 45.),
    ("40px/20px Helvetica", "over", 49., 49.),
    ("40px/20px Helvetica", "under", 51.5, 52.),
    ("40px/20px Arial", "over", 48., 48.),
    ("40px/20px Georgia", "over", 48., 48.),
    ("16px/16px Arial", "over", 23., 24.),
    ("12px/1.5 Georgia", "under", 21.5, 22.),
  ];
  let page = cases
    .iter()
    .map(|(font, side, ..)| {
      format!("<section style='border-top:1px solid'><div style='font:{font};text-emphasis:dot;text-emphasis-position:{side} right'>Ab</div></section>")
    })
    .collect::<String>();
  for (scale, one) in [("", false), ("// SCALE_ONE", true)] {
    let text = run_hidden(
      &format!(
        r#"{scale}
            await load('page.html');
            await draw();
            console.log('HEIGHTS ' + await win.webContents.executeJavaScript(`[...document.querySelectorAll('section>div')].map(e => e.getBoundingClientRect().height).join(',')`));
            "#
      ),
      &[(
        "page.html",
        &format!("<body style='margin:0'>{page}</body>"),
      )],
    );
    let heights: Vec<f32> = (text.lines().find_map(|line| line.strip_prefix("HEIGHTS ")))
      .unwrap_or_else(|| panic!("{text}"))
      .split(',')
      .map(|value| value.parse().unwrap())
      .collect();
    for ((font, side, two, at_one), got) in cases.iter().zip(heights) {
      assert_eq!(
        got,
        if one { *at_one } else { *two },
        "{font} {side} {scale}\n{text}"
      );
    }
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn focus_rings_paint_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('ring.html');
        await draw();
        const near = (got, want) => got.every((value, at) => Math.abs(value - want[at]) < 12);
        const checks = [
            ['ring on the border edge', 20, 40, [0, 0, 255]],
            ['white ring outside', 18, 40, [255, 255, 255]],
            ['box inside the ring', 22, 40, [128, 128, 128]],
            ['round corner of 3px', 18, 18, [51, 51, 51]],
            ['ring inside a border', 121, 40, [0, 0, 255]],
            ['border under the ring', 123, 40, [0, 255, 0]],
            ['outline color keyword', 220, 40, [0, 95, 204]],
        ];
        for (const [name, x, y, want] of checks) {
            const got = await pixel(x, y);
            if (!near(got, want)) fail(name + ': ' + got);
        }
        "#,
    &[(
      "ring.html",
      "<body style='margin:0;background:#333'>\
             <div style='position:absolute;left:20px;top:20px;width:60px;height:40px;background:#808080;outline:auto;outline-color:#00f'></div>\
             <div style='position:absolute;left:120px;top:20px;width:60px;height:40px;background:#808080;border:4px solid #0f0;outline:auto #00f'></div>\
             <div style='position:absolute;left:220px;top:20px;width:60px;height:40px;background:#808080;outline:auto 1px -webkit-focus-ring-color'></div>\
             </body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn out_of_flow_boxes_follow_the_clip_of_their_containing_block() {
  // The box with `overflow: hidden` stays where it was while the clip of the scroller around it changes.
  let page = "<body style='margin:0'><div id=s style='height:200px;overflow:auto'>\
        <div style='position:relative;height:400px'><div style='overflow:hidden;width:100px;height:50px'>\
        <div id=a style='position:absolute;left:0;top:0;width:300px;height:300px;background:red;cursor:pointer'>\
        </div></div></div></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const s = 'document.getElementById("s")';
            for (const [name, code, y] of [['short', `${{s}}.style.height = '120px'`, 110], ['tall', `${{s}}.style.height = '250px'`, 240], ['scroll', `${{s}}.scrollTop = 30`, 240]]) {{
                await step(name, () => run(code));
                console.log('PIXELS ' + name + ' ' + await pixel(150, y) + ' ' + await pixel(150, y + 15));
            }}
            "#
    ),
    &[("page.html", page)],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter(|line| line.starts_with("PIXELS"))
    .collect();
  assert_eq!(
    pixels,
    [
      "PIXELS short 0,0,255 255,255,255",
      "PIXELS tall 0,0,255 255,255,255",
      "PIXELS scroll 0,0,255 255,255,255",
    ],
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn clip_paths_clip_out_of_flow_descendants_like_chrome() {
  let page = "<body style='margin:0;background:white'><div style='position:relative;width:200px;height:50px'>\
        <div id=c style='height:50px;clip-path:inset(0 50% 0 0)'>\
        <div style='position:absolute;inset:0;background:red'></div></div></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            console.log('PIXELS half ' + await pixel(50, 25) + ' ' + await pixel(150, 25));
            await step('narrow', () => run("document.getElementById('c').style.clipPath = 'inset(0 80% 0 0)'"));
            console.log('PIXELS narrow ' + await pixel(20, 25) + ' ' + await pixel(50, 25));
            "#
    ),
    &[("page.html", page)],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter(|line| line.starts_with("PIXELS"))
    .collect();
  assert_eq!(
    pixels,
    [
      "PIXELS half 0,0,255 255,255,255",
      "PIXELS narrow 0,0,255 255,255,255",
    ],
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn legacy_clip_rect_clips_absolute_boxes_like_chrome() {
  let page = "<body style='margin:0;background:white'>\
        <div style='position:absolute;left:0;top:0;width:100px;height:100px;background:red;clip:rect(0 20px 20px 0)'></div>\
        <div style='position:absolute;left:0;top:100px;width:100px;height:100px;background:red;clip:rect(0,0,0,0)'></div>\
        <div style='position:relative;left:200px;width:100px;height:100px;background:red;clip:rect(0 20px 20px 0)'></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const row = async points => {{ const out = []; for (const [x, y] of points) out.push(await pixel(x, y) === '255,255,255' ? 'w' : 'r'); return out.join(''); }};
            console.log('PIXELS ' + await row([[10, 10], [50, 10], [10, 50], [10, 110], [250, 50]]));
            "#
    ),
    &[("page.html", page)],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter(|line| line.starts_with("PIXELS"))
    .collect();
  assert_eq!(pixels, ["PIXELS rwwwr"], "{text}");
}

// The colors are those of Chrome.
#[test]
#[ignore = "requires the macOS window server"]
fn shapes_mask_boxes_offset_paths_and_clip_margins_draw_like_chrome() {
  let page = "<body style='margin:0;width:400px;background:white'><style>div{width:100px;height:100px;box-sizing:border-box;\
        background:red;float:left}</style>\
        <div style='clip-path:shape(from 0 0,hline to 100%,vline by 50%,hline to 0,close)'></div>\
        <div style='clip-path:content-box;padding:20px'></div>\
        <div style='clip-path:xywh(0 0 50% 100%);filter:drop-shadow(40px 0 red)'></div>\
        <div id=m style='padding:20px;mask:linear-gradient(#000 0 0) content-box exclude,linear-gradient(#000 0 0)'></div>\
        <div style='background:none'><i style='display:block;width:20px;height:20px;background:red;\
        offset-path:ray(90deg);offset-distance:30px'></i></div>\
        <div style='background:none;overflow:clip;overflow-clip-margin:10px;width:50px;margin:0 50px 0 20px'>\
        <b style='display:block;width:200px;height:50px;background:red'></b></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const row = async points => {{ const out = []; for (const [x, y] of points) out.push(await pixel(x, y) === '255,255,255' ? 'w' : 'r'); return out.join(''); }};
            console.log('PIXELS ' + await row([[50, 25], [50, 75], [150, 10], [150, 50], [240, 50], [260, 50], [350, 5], [350, 50], [80, 150], [50, 150], [115, 110], [125, 110], [175, 110], [185, 110]]));
            await step('padding', () => run("document.getElementById('m').style.padding = '2px'"));
            console.log('PIXELS ' + await row([[350, 5], [350, 1]]));
            "#
    ),
    &[("page.html", page)],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter(|line| line.starts_with("PIXELS"))
    .collect();
  assert_eq!(pixels, ["PIXELS rwwrrwrwrwwrrw", "PIXELS wr"], "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn faded_inline_text_stays_in_its_lines() {
  let (text, rects) = picture_rects(
    "faded.html",
    "<body style='margin:0;font:20px/30px Helvetica'><style>.w{width:300px}</style>\
         <div class=w><p id=p style='margin:0'>C <span id=c style='opacity:.5;padding:0 20px'>wraps across many \
         lines of text here to show line pieces</span> end</p></div>\
         <div class=w><p style='margin:0'>E <span style='opacity:.4'>box <b id=b style='display:inline-block;\
         width:20%;height:20px'></b> after</span></p></div></body>",
  );
  for (id, expected) in [
    ("p", "0,0,300,90"),
    ("c", "0,3.5,281.2,53"),
    ("b", "56.7,2,60,20"),
  ] {
    let at: Vec<f32> = rects[id].split(',').map(|v| v.parse().unwrap()).collect();
    let want: Vec<f32> = expected.split(',').map(|v| v.parse().unwrap()).collect();
    assert!(
      at.iter().zip(&want).all(|(a, b)| (a - b).abs() < 0.6),
      "{id} at {expected}, as in Chrome: {text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn faded_inline_boxes_with_backgrounds_draw_as_groups_in_their_lines() {
  run_hidden(
    r#"
        await load('group.html');
        await draw();
        const rect = await run("(r => [r.x, r.y].map(Math.round).join())(document.getElementById('g').getBoundingClientRect())");
        if (rect !== '18,4') fail('the box left its line: ' + rect);
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        const back = await pixel(21, 26);
        if (!/^12[78],12[78],255$/.test(back)) fail('the background is not half faded: ' + back);
        "#,
    &[(
      "group.html",
      "<body style='margin:0;font:20px/30px Helvetica'><p style='margin:0'>A <span id=g \
             style='opacity:.5;background:rgb(0,0,255);color:#000'>faded</span> end</p></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn lines_pushed_down_by_tall_rows_paint_below_the_clip_top() {
  run_hidden(
    r#"
        await load('page.html');
        await draw();
        // Counts the dark device pixels of the text. Each hard line holds a 100 px inline-block, so the
        // lines in the window are far below where their line height alone would put them. The last line is
        // below the window, so only lines in the middle can paint.
        const ink = (await win.webContents.capturePage({ x: 0, y: 0, width: 400, height: 300 })).toBitmap().filter((value, index) => index % 4 === 0 && value < 128).length;
        if (ink < 50) fail('no text in view: ' + ink);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff'>\
             <p style='margin:0;position:relative;top:-250px;font-size:20px;line-height:20px;color:#000'>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span><br>\
             XX<span style='display:inline-block;width:10px;height:100px'></span></p></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn backgrounds_borders_and_outlines_paint_like_chrome() {
  let dots = "url(data:image/svg+xml,%3Csvg%20xmlns=%22http://www.w3.org/2000/svg%22%20width=%2220%22%20height=%2220%22%3E%3Ccircle%20cx=%2210%22%20cy=%2210%22%20r=%228%22%20fill=%22teal%22/%3E%3C/svg%3E)";
  let page = format!(
    "<body style='margin:0;background:white'><style>div{{position:absolute;box-sizing:border-box}}</style>\
         <div style='left:0;top:0;width:100px;height:120px;border:10px solid transparent;background:linear-gradient(red,blue)'></div>\
         <div style='left:110px;top:0;width:100px;height:120px;border:10px solid black;background:linear-gradient(red,blue)'></div>\
         <div style='left:220px;top:0;width:100px;height:120px;border:10px solid transparent;background:yellow padding-box'></div>\
         <div style='left:0;top:130px;width:100px;height:40px;background:linear-gradient(to right,red,transparent)'></div>\
         <div style='left:110px;top:130px;width:100px;height:40px;background:{dots}'></div>\
         <div style='left:220px;top:130px;width:100px;height:40px;background:{dots} no-repeat right 10px bottom 0'></div>\
         <div id=dashes style='left:0;top:200px;width:100px;height:20px;border:1px dashed black'></div>\
         <div style='left:150px;top:200px;width:50px;height:50px;outline:4px solid black;outline-offset:2px'></div></body>"
  );
  let text = run_hidden(
    r#"
        await load('paint.html');
        // The dots are teal.
        await appears(async () => [...(await win.webContents.capturePage({ x: 120, y: 140, width: 1, height: 1 })).toBitmap()].slice(0, 3).join(), color => color === '128,128,0', 'the dots');
        for (const [x, y] of [[50, 5], [115, 5], [225, 60], [50, 150], [120, 140], [300, 160], [230, 160], [145, 195]]) {
            const image = await win.webContents.capturePage({ x, y, width: 1, height: 1 });
            const [b, g, r] = image.toBitmap();
            console.log(`PIXEL ${x} ${y} ${r} ${g} ${b}`);
        }
        const row = await win.webContents.capturePage({ x: 0, y: 200, width: 100, height: 1 });
        const bytes = row.toBitmap(), width = row.getSize().width;
        let runs = 0;
        for (let x = 0, dark = false; x < width; x++) {
            const now = bytes[x * 4] < 128;
            runs += now && !dark;
            dark = now;
        }
        console.log('DASHES ' + runs);
        "#,
    &[("paint.html", &page)],
  );
  let pixel = |x: u32, y: u32| -> [u8; 3] {
    let line = text
      .lines()
      .find_map(|line| line.strip_prefix(&format!("PIXEL {x} {y} ")))
      .unwrap_or_else(|| panic!("{text}"));
    let parts: Vec<u8> = line.split(' ').map(|v| v.parse().unwrap()).collect();
    [parts[0], parts[1], parts[2]]
  };
  let near = |x: u32, y: u32, expected: [u8; 3]| {
    let actual = pixel(x, y);
    assert!(
      actual
        .iter()
        .zip(expected)
        .all(|(a, e)| a.abs_diff(e) <= 12),
      "pixel at {x},{y} is {actual:?}, Chrome paints {expected:?}"
    );
  };
  // The gradient repeats under a transparent border, so the top border shows its bottom end.
  near(50, 5, [13, 0, 242]);
  // A border paints over the layers under it.
  near(115, 5, [0, 0, 0]);
  // `padding-box` keeps the color out of the border.
  near(225, 60, [255, 255, 255]);
  // Gradients mix premultiplied colors, so red fades to transparent without gray.
  near(50, 150, [255, 128, 128]);
  // A small SVG image repeats at its own size.
  near(120, 140, [0, 128, 128]);
  // Four-value positions measure from the named edges.
  near(300, 160, [0, 128, 128]);
  near(230, 160, [255, 255, 255]);
  // Outlines keep the square corners of the box.
  near(145, 195, [0, 0, 0]);
  assert!(
    text.contains("DASHES 20"),
    "1px dashes are 3px long with 2px gaps: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn backdrop_blurs_and_drop_shadows_spread_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('effects.html');
        // Chrome reads only the backdrop under the box, so the red page around it doesn't bleed in.
        for (const [x, y] of [[51, 100], [100, 51], [148, 100], [100, 148]]) {
            const color = await pixel(x, y);
            if (color[0] > 20 || color[2] < 200) fail('backdrop edge ' + [x, y] + ': ' + color);
        }
        // Chrome blurs drop-shadow(0 0 6px) with a standard deviation of 6px, twice the box-shadow one.
        const shadow = await pixel(256, 240);
        if (shadow[0] > 230 || shadow[0] < 190) fail('drop shadow: ' + shadow);
        "#,
    &[(
      "effects.html",
      "<body style='margin:0;background:red'>\
             <div style='position:absolute;left:50px;top:50px;width:100px;height:100px;background:blue'>\
             <div style='height:100%;backdrop-filter:blur(8px)'></div></div>\
             <div style='position:absolute;left:200px;top:160px;width:150px;height:100px;background:white'>\
             <div style='margin:30px 0 0 30px;width:50px;height:44px;background:black;filter:drop-shadow(0 0 6px black)'></div></div>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn backdrop_filters_follow_the_transform_of_their_box_like_chrome() {
  run_hidden(
    r#"
        await load('turned.html');
        await draw(3);
        // The colors are from Chrome.
        for (const [x, y, ...chrome] of [[10, 10, 255, 255, 255], [50, 50, 0, 0, 0], [115, 15, 255, 255, 255], [150, 50, 0, 0, 0], [150, 5, 0, 0, 0], [210, 50, 255, 255, 255], [260, 50, 0, 0, 0], [295, 50, 0, 0, 0], [92, 170, 248, 0, 7], [96, 170, 207, 0, 48], [104, 170, 33, 0, 222], [108, 170, 4, 0, 251]]) {
            const color = [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
            if (color.some((value, at) => Math.abs(value - chrome[at]) > 10)) fail([x, y] + ': ' + color + ', not ' + chrome);
        }
        "#,
    &[(
      "turned.html",
      "<body style='margin:0;background:#fff'><style>div{position:absolute}@keyframes s{to{transform:translateX(100px)}}\
             .i{width:100px;height:100px;backdrop-filter:invert(1)}.b{left:0;top:120px;width:200px;height:100px}</style>\
             <div class=i style='left:0;transform:scale(.5)'></div><div class=i style='left:100px;transform:rotate(45deg) scale(.7)'></div>\
             <div class=i style='left:200px;width:50px;animation:s 1000s linear -500s'></div>\
             <div class=b style='background:linear-gradient(90deg,red 50%,blue 50%)'></div>\
             <div class=b style='backdrop-filter:blur(8px);transform:scale(.5)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn masks_and_clip_paths_cut_backdrop_filters_like_chrome() {
  run_hidden(
    r#"
        await load('cut.html');
        await draw(3);
        // The colors are from Chrome.
        for (const [x, y, ...chrome] of [[5, 50, 14, 14, 14], [50, 50, 129, 129, 129], [95, 50, 244, 244, 244], [110, 20, 0, 0, 0], [190, 90, 255, 255, 255], [210, 50, 255, 255, 255], [250, 50, 0, 0, 0], [222, 22, 255, 255, 255], [305, 5, 255, 255, 255], [350, 50, 0, 0, 0]]) {
            const color = [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
            if (color.some((value, at) => Math.abs(value - chrome[at]) > 10)) fail([x, y] + ': ' + color + ', not ' + chrome);
        }
        "#,
    &[(
      "cut.html",
      "<body style='margin:0;background:#fff'><style>div{position:absolute;width:100px;height:100px;backdrop-filter:invert(1)}</style>\
             <div style='left:0;mask-image:linear-gradient(90deg,#000,transparent)'></div>\
             <div style='left:100px;clip-path:polygon(0 0,100% 0,0 100%)'></div>\
             <div style='left:200px;clip-path:inset(20px round 10px)'></div>\
             <div style='left:300px;clip-path:circle(40px)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn drop_shadows_blend_with_their_box_like_chrome() {
  run_hidden(
    r#"
        await load('shadow.html');
        await draw(3);
        // The colors are from Chrome.
        for (const [x, y, ...chrome] of [[30, 30, 0, 255, 0], [100, 100, 0, 255, 0], [130, 130, 255, 0, 0], [130, 30, 255, 255, 0]]) {
            const color = [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
            if (color.some((value, at) => Math.abs(value - chrome[at]) > 10)) fail([x, y] + ': ' + color + ', not ' + chrome);
        }
        "#,
    &[(
      "shadow.html",
      "<body style='margin:0;background:#ff0'><div style='position:absolute;left:20px;top:20px;width:100px;height:100px;\
             background:#0ff;filter:drop-shadow(20px 20px 0 #f0f);mix-blend-mode:multiply'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn blurred_shadows_of_mixed_radii_have_no_seams_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('shadow.html');
        // Each side of the box takes its own corners: the shadow beside a straight edge under a big corner is smooth.
        const [above, below] = [await pixel(158, 139), await pixel(158, 141)];
        if (Math.abs(above[0] - below[0]) > 4) fail('seam: ' + above + ' / ' + below);
        "#,
    &[(
      "shadow.html",
      "<body style='margin:0;background:white'><div style='position:absolute;left:50px;top:50px;width:100px;height:100px;\
             background:white;border-top-right-radius:90px;box-shadow:0 0 20px black'></div>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn text_wraps_inside_padding_and_borders_like_chrome() {
  let (text, rects) = picture_rects(
    "wrap.html",
    "<body style='margin:0;font:10px/12px Menlo'><style>.w{width:200px}</style>\
         <div class=w><div id=b0 style='width:50px;border:5px solid'>aaaa aaaa</div></div>\
         <div class=w><div id=b1 style='width:50px;padding:0 5px'>aaaa aaaa</div></div></body>",
  );
  assert_eq!(rects["b0"], "0,0,60,34", "{text}");
  assert_eq!(rects["b1"], "0,0,60,24", "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn positioned_boxes_paint_after_in_flow_boxes_in_tree_order_like_chrome() {
  let rows = [
    "<div class=a></div><div class=g style='position:relative'></div>",
    "<div class=g style='position:absolute'></div><div class=r></div>",
    "<div class=a></div><div class=g style='opacity:.99'></div>",
    "<div style='position:relative'><div class=g style='position:relative;z-index:2'></div></div><div class=a style='z-index:1'></div>",
    "<div class=a><div class=a></div></div><div class=g style='position:relative'></div>",
    "<div style='display:flex'><div class=a></div><div class=g style='position:relative'></div></div>",
  ];
  let page = format!(
    "<body style='margin:0;background:white'><style>.p{{position:relative;height:40px}}\
         .a{{position:absolute;top:0;left:0;width:40px;height:40px;background:red}}\
         .r{{width:40px;height:40px;background:red}}.g{{width:40px;height:40px;background:lime}}</style>{}</body>",
    rows.map(|row| format!("<div class=p>{row}</div>")).join("")
  );
  let text = run_hidden(
        &format!(
            "await load('order.html');
            for (let row = 0; row < {}; row++) {{
                const image = await win.webContents.capturePage({{ x: 20, y: row * 40 + 20, width: 1, height: 1 }});
                console.log('PIXEL ' + row + ' ' + image.toBitmap()[1]);
            }}",
            rows.len()
        ),
        &[("order.html", &page)],
    );
  let green: Vec<u8> = text
    .lines()
    .filter_map(|line| line.strip_prefix("PIXEL "))
    .map(|line| line.rsplit(' ').next().unwrap().parse().unwrap())
    .collect();
  assert_eq!(green.len(), rows.len(), "{text}");
  for (row, value) in green.iter().enumerate() {
    assert!(*value > 200, "the green box covers in row {row}: {text}");
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn children_paint_over_borders_and_clip_at_the_padding_box_like_chrome() {
  let text = run_hidden(
    r#"await load('borders.html');
        for (const [x, y] of [[5, 25], [5, 85]]) {
            const image = await win.webContents.capturePage({ x, y, width: 1, height: 1 });
            console.log('PIXEL ' + [...image.toBitmap()].slice(0, 3).join(','));
        }"#,
    &[(
      "borders.html",
      "<body style='margin:0;background:white'><style>.b{height:40px;border:10px solid red;margin-bottom:10px}\
             .g{height:40px;margin:-10px -10px 0;background:lime}</style>\
             <div class=b><div class=g></div></div>\
             <div class=b style='overflow:hidden;border-color:transparent'><div class=g></div></div></body>",
    )],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter_map(|line| line.strip_prefix("PIXEL "))
    .collect();
  assert_eq!(pixels, ["0,255,0", "255,255,255"], "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn outlines_stay_outside_the_overflow_clip_of_their_box_like_chrome() {
  let text = run_hidden(
    r#"await load('outline.html');
        await run(`document.getElementById('s').scrollTop = 40`);
        await draw();
        for (const [x, y] of [[8, 30], [40, 8], [40, 69]]) {
            const image = await win.webContents.capturePage({ x, y, width: 1, height: 1 });
            console.log('PIXEL ' + [...image.toBitmap()].slice(0, 3).join(','));
        }"#,
    &[(
      "outline.html",
      "<body style='margin:0;background:white'>\
             <div id=s style='position:absolute;left:10px;top:10px;width:100px;height:58px;overflow:auto;outline:2px solid red'>\
             <div style='height:300px;background:lime'></div></div></body>",
    )],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter_map(|line| line.strip_prefix("PIXEL "))
    .collect();
  assert_eq!(pixels, ["0,0,255"; 3], "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn root_backgrounds_paint_the_whole_canvas_like_chrome() {
  let page = "<body style='margin:20px;height:50px;background:linear-gradient(red,blue)'></body>";
  let text = run_hidden(
    r#"
        await load('root.html');
        const shot = async step => {
            await new Promise(done => setTimeout(done, 200));
            await draw();
            for (const [x, y] of [[5, 5], [5, 95], [5, 250], [30, 30]]) {
                const [b, g, r] = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                console.log(`PIXEL ${step} ${x} ${y} ${r} ${g} ${b}`);
            }
        };
        await shot(0);
        await run("document.documentElement.style.background = 'lime'");
        await shot(1);
        await run("document.documentElement.style.cssText = 'height: 100%'; document.body.style.height = '100%'; document.body.innerHTML = '<div style=\"height: 2000px\"></div>'");
        await draw();
        await run('scrollTo(0, 700)');
        await shot(2);
        "#,
    &[("root.html", page)],
  );
  let near = |step: u32, x: u32, y: u32, expected: [i32; 3]| {
    let line = text
      .lines()
      .find_map(|line| line.strip_prefix(&format!("PIXEL {step} {x} {y} ")))
      .unwrap_or_else(|| panic!("{text}"));
    let actual: Vec<i32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
    assert!(
      actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() <= 12),
      "step {step}: pixel at {x},{y} is {actual:?}, Chrome paints {expected:?}"
    );
  };
  // The body gradient covers the canvas in tiles of the root box, which is 90 px tall.
  near(0, 5, 5, [240, 0, 15]);
  near(0, 5, 95, [240, 0, 15]);
  near(0, 5, 250, [56, 0, 199]);
  // With a root background of its own, the body gradient stays in the body box.
  near(1, 5, 5, [0, 255, 0]);
  near(1, 5, 250, [0, 255, 0]);
  near(1, 30, 30, [203, 0, 52]);
  // Far below a root box of the viewport height (268 px), the tiles still cover the canvas.
  near(2, 5, 5, [94, 0, 161]);
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_backgrounds_keep_the_ratio_of_their_view_box_like_chrome() {
  let square = "url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Crect width='10' height='10' fill='red'/%3E%3C/svg%3E\")";
  let page = format!(
    "<style>body{{margin:0;background:white}}div{{width:40px;height:20px;background:{square} no-repeat 0 0 / 40px 20px}}</style><body><div></div></body>"
  );
  let text = run_hidden(
    r#"
        await load('svg.html');
        await new Promise(done => setTimeout(done, 300));
        await draw();
        for (const x of [5, 20, 35]) {
            const [b, g, r] = (await win.webContents.capturePage({ x, y: 10, width: 1, height: 1 })).toBitmap();
            console.log(`PIXEL ${x} ${r} ${g} ${b}`);
        }
        "#,
    &[("svg.html", &page)],
  );
  // The square fits the 40x20 tile as a 20 px square in its middle.
  for (x, color) in [(5, "255 255 255"), (20, "255 0 0"), (35, "255 255 255")] {
    assert!(
      text.contains(&format!("PIXEL {x} {color}")),
      "{x}, as in Chrome: {text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn gradients_that_repeat_on_one_axis_stay_sharp_on_wide_boxes_like_chrome() {
  // One raster of these boxes would pass the raster limit and blur.
  let page = "<style>body{margin:0;background:white}div{background:white linear-gradient(black 0 8px,white 8px) 4px 4px / 6px 16px}</style>\
        <body><div style='width:20000px;height:20px;background-image:linear-gradient(to right,black 0 8px,white 8px);background-size:16px 6px;background-repeat:repeat-x'></div>\
        <div style='height:100px;overflow:hidden'><div style='width:20px;height:20000px;background-repeat:repeat-y'></div></div>\
        <div style='height:40px;overflow:hidden;background:white'><div style='width:20px;height:40000px;background-image:linear-gradient(black 0 1px,white 1px);background-size:16px 10px;background-position:2px 5px;background-repeat:repeat-x'></div></div></body>";
  // The root box is empty, and its background still repeats over the canvas.
  let root = "<html style='background:white linear-gradient(to right,red 0 3px,white 3px) 0 200px / 10px 20px repeat-x'><body style='margin:0'></body></html>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const pixels = [];
            for (const [x, y] of [[4, 6], [11, 6], [12, 6], [20, 6], [11, 2], [11, 12], [6, 24], [6, 31], [6, 32], [6, 40], [2, 31], [12, 31]]) pixels.push(await pixel(x, y));
            console.log('PIXELS ' + pixels.join(' '));
            console.log('TALL ' + [await pixel(4, 124), await pixel(4, 125), await pixel(4, 126), await pixel(4, 135)].join(' '));
            await load('root.html');
            console.log('ROOT ' + [await pixel(1, 210), await pixel(5, 210), await pixel(11, 210), await pixel(1, 190)].join(' '));
            "#
    ),
    &[("page.html", page), ("root.html", root)],
  );
  // Tiles repeat only on their axis, and their edges are sharp.
  assert!(
        text.contains(
            "PIXELS 0,0,0 0,0,0 255,255,255 0,0,0 255,255,255 255,255,255 0,0,0 0,0,0 255,255,255 0,0,0 255,255,255 255,255,255"
        ),
        "{text}"
    );
  // A box taller than a raster keeps a sharp tile on the axis that doesn't repeat.
  assert!(
    text.contains("TALL 255,255,255 0,0,0 255,255,255 255,255,255"),
    "{text}"
  );
  assert!(
    text.contains("ROOT 0,0,255 255,255,255 0,0,255 255,255,255"),
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn long_inline_svgs_keep_their_device_pixels_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      await draw(3);
      const out = [];
      for (const [x, y] of [[10, 10], [11, 10], [301, 10], [8, 50], [12, 50], [300, 50], [304, 50], [10, 85], [11, 85], [301, 85]]) {
        const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
        out.push(bytes[1] > 200 ? 'f' : bytes[1] < 60 ? '0' : '?');
      }
      // Chrome's colors: 1px stripes of SVGs wider than 4096 device pixels, the last one far wider than 8192.
      if (out.join('') !== '0ff0ff00ff') fail(out.join(''));
    "#,
    &[(
      "page.html",
      "<body style='margin:0'><svg width=2400 height=20 style='display:block'><defs><pattern id=p width=2 height=20 \
       patternUnits=userSpaceOnUse><rect width=1 height=20 /></pattern></defs><rect width=2400 height=20 fill=url(#p) /></svg>\
       <svg width=700 height=700 viewBox='0 0 700 700' style='display:block;width:2800px;height:60px' preserveAspectRatio=none>\
       <defs><pattern id=q width=2 height=700 patternUnits=userSpaceOnUse><rect width=1 height=700 /></pattern></defs>\
       <rect width=700 height=700 fill=url(#q) /></svg><svg width=20000 height=10 style='display:block'><defs><pattern id=r \
       width=2 height=10 patternUnits=userSpaceOnUse><rect width=1 height=10 /></pattern></defs>\
       <rect width=20000 height=10 fill=url(#r) /></svg></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_svgs_with_visible_overflow_paint_outside_their_box_like_chrome() {
  let page = "<body style='margin:0;background:white'><style>svg{position:absolute;top:50px;width:10px;height:10px}</style>\
        <svg style='left:50px;overflow:visible'><rect x=-20 y=-20 width=40 height=40 fill=red /><rect x=100 y=60 width=20 height=20 fill=blue /></svg>\
        <svg style='left:300px'><rect x=-20 y=-20 width=40 height=40 fill=red /></svg></body>";
  // A long spill from a box far below the view keeps its device scale.
  let far = "<body style='margin:0;background:white;height:7000px'><div style='position:absolute;top:6000px;left:10px'>\
        <svg width=10 height=10 style='overflow:visible;display:block'><rect y=-5990 width=21 height=90 fill=red /></svg></div>\
        <div style='position:absolute;top:1500px;left:100px'><div><svg width=10 height=10 style='overflow:visible;display:block'><rect y=-1490 width=20 height=1490 fill=red /></svg></div></div>\
        <div style='position:absolute;top:1500px;left:150px'><div><svg width=10 height=10 style='overflow:visible'><rect y=-1490 width=20 height=1490 fill=red /></svg></div></div>\
        <div style='position:absolute;top:0;left:200px;width:50px'><div style='height:1500px'></div><div><div>\
        <svg width=10 height=10 style='overflow:visible;display:block'><rect y=-1490 width=20 height=1490 fill=red /></svg></div></div></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            console.log('PIXELS ' + [await pixel(35, 35), await pixel(55, 55), await pixel(160, 120), await pixel(285, 55), await pixel(305, 55)].join(' '));
            await load('far.html');
            console.log('FAR ' + [await pixel(15, 50), await pixel(30, 99), await pixel(31, 50), await pixel(15, 100)].join(' '));
            console.log('AROUND ' + [await pixel(105, 50), await pixel(155, 50), await pixel(205, 50)].join(' '));
            "#
    ),
    &[("page.html", page), ("far.html", far)],
  );
  // An `<svg>` clips to its box by default, as in Chrome.
  assert!(
    text.contains("PIXELS 0,0,255 0,0,255 255,0,0 255,255,255 0,0,255"),
    "{text}"
  );
  assert!(
    text.contains("FAR 0,0,255 0,0,255 255,255,255 255,255,255"),
    "{text}"
  );
  // The blocks around such an `<svg>` don't become spacers either.
  assert!(text.contains("AROUND 0,0,255 0,0,255 0,0,255"), "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_foreign_objects_lay_out_their_html_over_the_drawing_like_chrome() {
  // HTML in a `<foreignObject>` in translated groups of an SVG that its view box scales by 2.
  let page = "<body style='margin:0;background:white'><svg width=300 height=200 viewBox='0 0 150 100' style='display:block'>\
        <rect width=150 height=100 fill='#eee'/><g id=g transform='translate(20, 10)'><g transform='translate(5, 5)'>\
        <foreignObject id=fo x=2 y=3 width=60 height=24><div id=d xmlns='http://www.w3.org/1999/xhtml' \
        style='display:table-cell;white-space:nowrap;font:16px Helvetica;line-height:1.5;background:#00f;color:#fff'>\
        <span id=sp>Start</span></div></foreignObject></g></g></svg></body>";
  // The shape of a Mermaid flowchart with HTML labels, in an SVG with a maximum width.
  let label = |x: f32, y: f32, width: f32, id: &str, text: &str, class: &str| {
    format!(
      "<g transform='translate({x}, {y})'><g class=label transform='translate({}, -12)'><rect/><foreignObject width={width} height=24>\
       <div xmlns='http://www.w3.org/1999/xhtml' style='display: table-cell; white-space: nowrap; line-height: 1.5; max-width: 200px; \
       text-align: center;'><span class={class}><p id={id}>{text}</p></span></div></foreignObject></g></g>",
      -width / 2.
    )
  };
  let mermaid = format!(
    "<body style='margin:0;background:white'><svg id=m width='100%' xmlns='http://www.w3.org/2000/svg' style='max-width: 138.5px;' \
     viewBox='-8 -8 138.5 216'><style>#m{{font-family:'trebuchet ms',verdana,arial,sans-serif;font-size:16px;fill:#333}}\
     #m .label{{color:#333}}#m .node rect{{fill:#ECECFF;stroke:#9370DB;stroke-width:1px}}#m p{{margin:0}}\
     #m .edgeLabel{{background-color:rgba(232,232,232,0.8);text-align:center}}</style><g class=root>\
     <path d='M61.25,54L61.25,146' style='stroke:#333;fill:none'/><g class=edgeLabels>{}</g><g class=nodes>\
     <g class=node transform='translate(61.25, 27)'><rect x=-61.25 y=-27 width=122.5 height=54/></g>{}\
     <g class=node transform='translate(61.25, 173)'><rect x=-48 y=-27 width=96 height=54/></g>{}</g></g></svg></body>",
    label(61.25, 100., 27., "e", "yes", "edgeLabel"),
    label(61.25, 27., 62.5, "a", "Christmas", "nodeLabel"),
    label(61.25, 173., 36., "b", "Shop", "nodeLabel"),
  );
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const rect = id => run(`(b => [b.x, b.y, b.width, b.height].map(v => Math.round(v)).join())(document.getElementById('${{id}}').getBoundingClientRect())`);
            const hit = (x, y) => run(`document.elementFromPoint(${{x}}, ${{y}}).id`);
            console.log('RECTS ' + [await rect('fo'), await rect('d'), await hit(60, 40), await hit(160, 80)].join(' '));
            console.log('PIXELS ' + [await pixel(56, 38), await pixel(160, 80)].join(' '));
            await step('move', () => run(`document.getElementById('g').setAttribute('transform', 'translate(40, 30)')`));
            console.log('MOVED ' + [await rect('d'), await pixel(96, 78), await pixel(56, 38)].join(' '));
            await step('text', () => run(`document.getElementById('sp').textContent = 'S'`));
            console.log('TEXT ' + await rect('d'));
            await load('mermaid.html');
            console.log('MERMAID ' + [await rect('m'), await rect('a'), await rect('b'), await rect('e')].join(' '));
            "#
    ),
    &[("page.html", page), ("mermaid.html", &mermaid)],
  );
  // Numbers from Chrome: the label is a shrunk table cell, and the box of the `<foreignObject>` takes the pointer
  // around it.
  assert!(
    text.contains("RECTS 54,36,120,48 54,36,68,48 d fo"),
    "{text}"
  );
  assert!(text.contains("PIXELS 255,0,0 238,238,238"), "{text}");
  assert!(
    text.contains("MOVED 94,76,68,48 255,0,0 238,238,238"),
    "{text}"
  );
  assert!(text.contains("TEXT 94,76,21,48"), "{text}");
  assert!(
    text.contains("MERMAID 0,0,139,216 38,23,70,24 51,169,34,24 56,96,23,24"),
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_foreign_objects_follow_turned_groups_and_nested_svgs_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse().join();
        await load('page.html');
        // Chrome's pixels: a group turned around (50, 50), a nested `<svg>` that scales by 2, and a skewed group.
        const got = [[90, 20], [20, 10], [190, 40], [165, 40], [65, 150], [5, 150], [35, 125]];
        const pixels = [];
        for (const [x, y] of got) pixels.push(await pixel(x, y));
        const want = ['0,255,0', '255,255,255', '0,0,255', '255,255,255', '255,0,0', '255,255,255', '255,0,0'];
        if (pixels.join(' ') !== want.join(' ')) fail(pixels.join(' '));
        const hit = await run(`document.elementFromPoint(90, 20).id`);
        if (hit !== 'turned') fail(hit);
        "#,
    &[(
      "page.html",
      "<!DOCTYPE html><body style='margin:0;background:white'><svg width=300 height=200 style='display:block'>\
       <g transform='rotate(90 50 50)'><foreignObject width=40 height=20><div id=turned style='background:#0f0;width:40px;height:20px'></div></foreignObject></g>\
       <svg x=150 width=100 height=100 viewBox='0 0 50 50'><foreignObject x=10 y=10 width=20 height=20><div style='background:#00f;width:20px;height:20px'></div></foreignObject></svg>\
       <g transform='translate(0 120) skewX(45)'><foreignObject width=40 height=40><div style='background:#f00;width:40px;height:40px'></div></foreignObject></g>\
       </svg></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn plain_ranges_progress_bars_and_clipped_fields_paint_like_chrome() {
  let text = run_hidden(
    r#"await load('parts.html');
        await draw();
        for (const [x, y] of [[10, 10], [60, 10], [25, 45], [75, 45], [12, 80]]) {
            const image = await win.webContents.capturePage({ x, y, width: 1, height: 1 });
            console.log('PIXEL ' + [...image.toBitmap()].slice(0, 3).join(','));
        }"#,
    &[(
      "parts.html",
      "<body style='margin:0;background:white'><style>*{position:absolute;left:0;margin:0}\
             .r{appearance:none;top:0;width:100px;height:20px;padding:0;background:none}\
             .r::-webkit-slider-runnable-track{height:4px;background:#00f}\
             .r::-webkit-slider-thumb{appearance:none;width:20px;height:20px;margin-top:-8px;background:#f00}\
             progress{appearance:none;top:40px;width:100px;height:10px}\
             input:not(.r){top:60px;width:100px;height:40px;padding:0;border:0;font:40px/40px Menlo;color:#f00;background:#fff;background-clip:padding-box}</style>\
             <input class=r type=range value=0><progress value=50 max=100></progress><input value='\u{2588}\u{2588}'></body>",
    )],
  );
  let pixels: Vec<_> = text
    .lines()
    .filter_map(|line| line.strip_prefix("PIXEL "))
    .collect();
  assert_eq!(
    pixels,
    ["0,0,255", "255,0,0", "0,128,0", "128,128,128", "0,0,255"],
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn background_clip_text_shows_the_background_through_the_text_like_chrome() {
  let row = |id: &str, background: &str| {
    format!(
      "<div id={id} style='width:200px;font:40px Helvetica;color:transparent;{background};-webkit-background-clip:text;text-decoration:line-through 20px'>MMMM</div>"
    )
  };
  let page = format!(
    "<body style='margin:0'>{}{}</body>",
    row("a", "background:linear-gradient(90deg,red,blue)"),
    row("b", "background-color:#c33")
  );
  let text = run_hidden(
    r#"
        await load('clip.html');
        const shot = async step => {
            await new Promise(done => setTimeout(done, 200));
            await draw();
            for (const [x, y] of [[5, 22], [120, 22], [160, 22], [190, 22], [5, 5], [5, 68], [190, 68]]) {
                const [b, g, r] = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                console.log(`PIXEL ${step} ${x} ${y} ${r} ${g} ${b}`);
            }
        };
        await shot(0);
        await run("document.getElementById('a').textContent = 'MMMMM'");
        await shot(1);
        await run("document.getElementById('a').style.backgroundClip = 'border-box'");
        await shot(2);
        "#,
    &[("clip.html", &page)],
  );
  let near = |step: u32, x: u32, y: u32, expected: [i32; 3]| {
    let line = text
      .lines()
      .find_map(|line| line.strip_prefix(&format!("PIXEL {step} {x} {y} ")))
      .unwrap_or_else(|| panic!("{text}"));
    let actual: Vec<i32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
    assert!(
      actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() <= 12),
      "step {step}: pixel at {x},{y} is {actual:?}, Chrome paints {expected:?}"
    );
  };
  // The gradient shows only in the text and its line, with the colors of its place in the box.
  near(0, 5, 22, [248, 0, 6]);
  near(0, 120, 22, [101, 0, 153]);
  near(0, 190, 22, [255, 255, 255]);
  near(0, 5, 5, [255, 255, 255]);
  // A background color fills only the text too.
  near(0, 5, 68, [204, 51, 51]);
  near(0, 190, 68, [255, 255, 255]);
  // New text after the first frame shows the background.
  near(1, 160, 22, [51, 0, 204]);
  // Without the text clip, the gradient fills the box.
  near(2, 5, 5, [248, 0, 6]);
  near(2, 190, 22, [13, 0, 242]);
}

#[test]
#[ignore = "requires the macOS window server"]
fn replaced_content_paints_above_gradient_backgrounds_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        await run('redraw()');
        await draw();
        const out = [];
        for (const [x, y] of [[20, 20], [50, 5], [20, 60], [50, 75], [28, 108], [5, 92], [1, 100], [20, 156], [50, 140], [20, 196], [50, 180]]) {
            const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        console.log('COLORS ' + out.join(' '));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>canvas,svg{display:block;width:60px;height:40px}</style>\
             <canvas id=a width=60 height=40 style='background:linear-gradient(#00f,#00f),radial-gradient(#0f0,#0f0)'></canvas>\
             <canvas id=b width=60 height=40 style='background:linear-gradient(90deg,#00f,#00f) 0 0/20px 20px,#0f0'></canvas>\
             <canvas id=c width=60 height=40 style='padding:5px;border:3px solid #000;background:linear-gradient(#00f,#00f)'></canvas>\
             <svg style='background:linear-gradient(#00f,#00f)'><rect x=10 y=10 width=20 height=20 fill=red /></svg>\
             <canvas id=d width=60 height=40 style='background:conic-gradient(#00f 0 100%)'></canvas>\
             <script>const draw = (id, color) => { const ctx = document.getElementById(id).getContext('2d'); ctx.fillStyle = color; ctx.fillRect(10, 10, 20, 20) };\
             for (const id of 'abcd') draw(id, '#f00'); globalThis.redraw = () => { draw('a', '#ff0'); draw('c', '#ff0') }</script></body>",
    )],
  );
  let colors = text
    .lines()
    .find_map(|line| line.strip_prefix("COLORS "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's colors: canvas and SVG pixels cover the background layers, also after a redraw.
  assert_eq!(colors, "ff0 00f f00 00f ff0 00f 000 f00 00f f00 00f");
}

#[test]
#[ignore = "requires the macOS window server"]
fn resized_gradients_keep_their_zoom() {
  run_hidden(
    r#"
        await load('t.html');
        // Chrome draws the stop at 12px in the first box and 24px in the second.
        const check = async () => {
            const image = await win.webContents.capturePage({ x: 0, y: 0, width: 100, height: 80 });
            const { width } = image.getSize(), scale = width / 100, bytes = image.toBitmap();
            const pixel = (x, y) => {
                const at = (y * width + x) * scale * 4;
                return bytes[at] > 200 ? 'b' : bytes[at + 2] > 200 ? 'r' : '?';
            };
            const colors = [20, 60].map(y => [6, 18, 30].map(x => pixel(x, y)).join('')).join(' ');
            if (colors !== 'rbb rrb') fail('gradient colors ' + colors);
        };
        await check();
        await run("document.getElementById('b').style.width = '100px'");
        await draw();
        await check();
        "#,
    &[(
      "t.html",
      "<body style='margin:0'><style>div{background:linear-gradient(to right,red 12px,blue 12px);width:200px;height:40px;font-size:16px;line-height:1}\
             #b{zoom:2;height:20px;font-size:8px}</style><div></div><div id=b></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn conic_gradients_take_math_angles_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const out = [];
        for (const box of [0, 100, 200]) for (const [x, y] of [[75, 25], [25, 25], [25, 75], [75, 75]]) {
            const bytes = (await win.webContents.capturePage({ x: box + x, y, width: 1, height: 1 })).toBitmap();
            out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        console.log('COLORS ' + out.join(' '));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>div>i{display:block;width:100px;height:100px}</style><div style='display:flex'>\
             <i style='background:conic-gradient(red calc(0.25 * 360deg), transparent 0)'></i>\
             <i style='background:conic-gradient(red calc(0.25 * 360deg - 0.4deg), transparent calc(0.25 * 360deg + 0.4deg))'></i>\
             <i style='--share:0.25;background:conic-gradient(red calc(var(--share) * 360deg), transparent 0)'></i></div></body>",
    )],
  );
  let colors = text
    .lines()
    .find_map(|line| line.strip_prefix("COLORS "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's colors: red fills the first quarter of the turn only.
  assert_eq!(colors, ["f00 fff fff fff"; 3].join(" "));
}

#[test]
#[ignore = "requires the macOS window server"]
fn conic_gradients_keep_thin_stops_and_masks_composite_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const out = [];
        for (const box of [0, 100, 200, 300]) for (const [x, y] of [[80, 20], [20, 20], [58, 42], [42, 58]]) {
            const bytes = (await win.webContents.capturePage({ x: box + x, y, width: 1, height: 1 })).toBitmap();
            out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        const ticks = (await win.webContents.capturePage({ x: 0, y: 100, width: 100, height: 100 })).toBitmap();
        let red = 0;
        for (let at = 0; at < ticks.length; at += 4) if (ticks[at + 2] > 200 && ticks[at + 1] < 100) red++;
        console.log('COLORS ' + out.join(' ') + ' TICKS ' + red / (ticks.length / 4));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>div>i{display:block;width:100px;height:100px;background:red;\
             mask:radial-gradient(closest-side, transparent 60%, #000 60%), conic-gradient(#000 90deg, transparent 0)}</style>\
             <div style='display:flex'><i style='mask-composite:intersect'></i><i style='mask-composite:subtract'></i>\
             <i style='mask-composite:exclude'></i><i></i></div>\
             <b style='display:block;width:100px;height:100px;background:repeating-conic-gradient(from -0.15deg, red 0deg 0.3deg, transparent 0.3deg 6deg)'></b></body>",
    )],
  );
  let line = text
    .lines()
    .find_map(|line| line.strip_prefix("COLORS "))
    .unwrap_or_else(|| panic!("{text}"));
  let (colors, ticks) = line.split_once(" TICKS ").unwrap();
  // Chrome's colors: a point in the ring and the quarter, in the ring only, in the quarter only, and in neither.
  assert_eq!(
    colors,
    "f00 fff fff fff fff f00 fff fff fff f00 f00 fff f00 f00 f00 fff"
  );
  // Lines of 0.3deg every 6deg cover 5% of the turn.
  let ticks: f32 = ticks.parse().unwrap();
  assert!((0.025..0.08).contains(&ticks), "{ticks}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn masks_place_and_repeat_image_layers_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const out = [];
        for (const [x, y] of [[15, 5], [100, 5], [185, 5], [15, 25], [100, 25], [185, 25], [15, 45], [28, 45], [40, 45], [50, 45], [100, 45]]) {
            const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        console.log('COLORS ' + out.join(' '));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>.m{position:relative;width:200px;height:10px;margin-bottom:10px}\
             .b,.p::before{position:absolute;inset:2px 8px;background:#f00;\
             mask:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 22 6'%3E%3Cpath d='M0 0H22V6H0Z'/%3E%3C/svg%3E\") left center / 22px 6px no-repeat,\
             url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 22 6'%3E%3Cpath d='M0 0H22V6H0Z'/%3E%3C/svg%3E\") right center / 22px 6px no-repeat}\
             .p::before{content:''}.r{position:absolute;inset:2px 8px;background:#00f;\
             mask:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 22 6'%3E%3Cpath d='M0 0H11V6H0Z'/%3E%3C/svg%3E\") 4px 0 / 22px 6px repeat-x}</style>\
             <div class=m><div class=b></div></div><div class='m p'></div><div class=m><div class=r></div></div></body>",
    )],
  );
  let colors = text
    .lines()
    .find_map(|line| line.strip_prefix("COLORS "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's colors: each image layer has its size, place and repeat, also on a pseudo-element.
  assert_eq!(colors, "f00 fff f00 f00 fff f00 00f fff 00f fff 00f");
}

#[test]
#[ignore = "requires the macOS window server"]
fn masks_use_svg_mask_elements_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        // Chrome's colors: a luminance mask in the user space of the border box, one in its bounding box, and one
        // on a pseudo-element.
        const first = await look([[5, 50], [15, 50], [45, 50], [60, 50], [90, 50], [110, 20], [140, 40], [160, 20], [110, 70], [210, 20], [240, 40], [260, 20]]);
        if (first !== 'fff f00 f00 f88 fff 00f 00f fff fff 0f0 0f0 fff') fail('first: ' + first);
        await run("document.querySelector('#m rect').setAttribute('width', '10')");
        const changed = await look([[15, 50], [25, 50]]);
        if (changed !== 'f00 fff') fail('changed: ' + changed);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex;background:#fff'><style>div{width:100px;height:100px}\
       .p::before{content:'';display:block;width:100px;height:100px;background:#0f0;mask:url(\"#o\")}</style>\
       <svg width=0 height=0 style='position:absolute'><mask id=m><rect x=10 y=0 width=40 height=100 fill=white />\
       <rect x=50 y=0 width=20 height=100 fill='#808080'/></mask>\
       <mask id=o maskContentUnits=objectBoundingBox><rect width=.5 height=.5 fill=white /></mask></svg>\
       <div style='background:red;mask:url(#m)'></div><div style='background:blue;mask:url(#o)'></div><div class=p></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_masks_and_filters_take_stylesheet_rules_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        // Chrome's colors: `fill`, `opacity` and `stroke` of mask children from rules.
        const masks = await look([[5, 50], [15, 50], [55, 50], [75, 50], [95, 50], [115, 50], [125, 50], [150, 50]]);
        if (masks !== 'fff f00 f88 f88 fff fff 00f 00f') fail('masks: ' + masks);
        await run("document.querySelector('#m .o').classList.remove('o')");
        const changed = await look([[75, 50]]);
        if (changed !== 'f00') fail('changed: ' + changed);
        // Chrome halves red to about 126 in sRGB and 187 in linearRGB.
        const red = async x => (await win.webContents.capturePage({ x, y: 50, width: 1, height: 1 })).toBitmap()[2];
        const [srgb, linear] = [await red(250), await red(350)];
        if (!(srgb > 110 && srgb < 145 && linear > 170 && linear < 200)) fail('filters: ' + srgb + ' ' + linear);
        // Chrome blurs red into green to about 164 green in sRGB and 190 in linearRGB.
        const green = async x => (await win.webContents.capturePage({ x, y: 150, width: 1, height: 1 })).toBitmap()[1];
        const [blurred, blurredLinear] = [await green(50), await green(150)];
        if (!(blurredLinear > blurred + 15)) fail('blurs: ' + blurred + ' ' + blurredLinear);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex;flex-wrap:wrap;align-content:start;width:400px;background:#fff'>\
       <style>div{width:100px;height:100px}#m rect{fill:white} #m .g{fill:#808080} #m .o{opacity:.5} #c{fill:white;stroke:white;stroke-width:20px}\
       #s,.x{color-interpolation-filters:sRGB} .g{background:linear-gradient(to right,red 50%,#0f0 50%)}</style>\
       <svg width=0 height=0 style='position:absolute'><mask id=m><rect x=10 y=0 width=40 height=100 />\
       <rect class=g x=50 y=0 width=20 height=100 /><rect class=o x=70 width=20 height=100 /></mask>\
       <mask id=n><circle id=c cx=50 cy=50 r=20 fill=none /></mask>\
       <filter id=s><feColorMatrix values='.5 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 1 0'/></filter>\
       <filter id=l><feColorMatrix values='.5 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 1 0'/></filter>\
       <filter id=b><feGaussianBlur stdDeviation=8 /></filter><filter id=t class=x><feGaussianBlur stdDeviation=8 /></filter></svg>\
       <div style='background:red;mask:url(#m)'></div><div style='background:blue;mask:url(#n)'></div>\
       <div style='background:red;filter:url(#s)'></div><div style='background:red;filter:url(#l)'></div>\
       <div class=g style='filter:url(#t)'></div><div class=g style='filter:url(#b)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn display_p3_bitmap_masks_take_their_luminance_like_chrome() {
  use base64::Engine;
  let p3 = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../images/p3.png"));
  // Chrome's value: the luminance of pure Display P3 green, 0.7152, shows 28.5% of the white page.
  run_hidden(
    r#"
        await load('page.html');
        const look = async () => (await win.webContents.capturePage({ x: 20, y: 15, width: 1, height: 1 })).toBitmap()[1];
        const gray = await appears(look, value => value < 200, 'the mask');
        if (Math.abs(gray - 73) > 3) fail('masked gray: ' + gray);
        "#,
    &[(
      "page.html",
      &format!(
        "<body style='margin:0;background:#fff'><div style='width:40px;height:30px;background:#000;\
         mask:url(data:image/png;base64,{p3}) 0 0 / 100% 100% luminance'></div></body>"
      ),
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn bitmap_masks_draw_again_at_new_sizes() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async (...xs) => {
            await draw(3);
            const out = [];
            for (const x of xs) {
                const bytes = (await win.webContents.capturePage({ x, y: 5, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
            }
            return out.join(' ');
        };
        const first = await appears(() => look(3, 37), value => value === 'f00 fff', 'the mask');
        if (first !== 'f00 fff') fail('first frame: ' + first);
        await run("document.getElementById('m').style.width = '80px'");
        const wide = await look(5, 15, 75);
        if (wide !== 'f00 f00 fff') fail('after resize: ' + wide);
        await run("document.getElementById('m').style.maskImage = 'none'");
        const plain = await look(5, 75);
        if (plain !== 'f00 f00') fail('without mask: ' + plain);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff'><div id=m style='width:40px;height:10px;background:#f00;\
             mask:url(data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAD0lEQVR4nGNgYGD4D8QMAAUEAQCwBUiSAAAAAElFTkSuQmCC) 0 0 / 100% 100% no-repeat'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn border_images_replace_the_border_and_follow_changes_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const color = async (x, y) => {
            const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            return [bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join('');
        };
        const look = async () => {
            await draw(3);
            return [await color(4, 30), await color(30, 30), await color(84, 4), await color(110, 4), await color(84, 30)].join(' ');
        };
        const first = await appears(look, value => value === 'f00 fff 00f 0f0 f00', 'the border images');
        if (first !== 'f00 fff 00f 0f0 f00') fail('first frame: ' + first);
        await run("document.getElementById('g').style.borderImageSource = 'linear-gradient(#00f, #00f)'; document.getElementById('i').style.borderWidth = '0'");
        const changed = await look();
        if (changed !== '00f fff fff fff fff') fail('after changes: ' + changed);
        await run("document.getElementById('g').style.borderImage = 'none'");
        const plain = await look();
        if (!plain.startsWith('000 ')) fail('normal border: ' + plain);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><div style='display:flex'>\
             <div id=g style='width:40px;height:40px;border:10px solid black;border-image:linear-gradient(red, red) 1'></div>\
             <div id=i style='margin-left:20px;width:40px;height:40px;border:10px solid black;border-image:url(data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAMAAAADCAIAAADZSiLoAAAAFklEQVR4nGNgYPgPhiCa4T8QQFlgBACpdAr2Fc+7cAAAAABJRU5ErkJggg==) 1'></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inset_shadows_stay_out_of_the_scroll_range_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        await run("document.getElementById('p').showPopover(); document.getElementById('s').scrollTop = 100");
        await draw(3);
        const sizes = await run("[...document.querySelectorAll('.c')].map(c => [c.scrollWidth, c.clientWidth, c.scrollHeight, c.clientHeight].join(',')).join(' ')");
        const bytes = (await win.webContents.capturePage({ x: 205, y: 205, width: 1, height: 1 })).toBitmap();
        console.log('SIZES ' + sizes + ' EDGE ' + [bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        "#,
    &[(
      "t.html",
      "<body style='margin:0'><style>.c{width:190px;padding:8px;box-sizing:border-box;overflow:auto;box-shadow:inset 0 1px 3px #000,0 0 0 5px #eee}.c i{display:block;height:30px}</style>\
             <div class=c style='display:grid;gap:1px'>\n <i></i><i></i>\n</div>\
             <div class=c id=p popover=manual style='display:grid;gap:1px;position:fixed;inset:20px auto auto 200px;margin:0;border:0'><i></i><i></i></div>\
             <div class=c id=s style='position:absolute;left:200px;top:200px;width:80px;height:60px;padding:0;background:#fff;box-shadow:inset 0 0 0 8px #f00'><i style='height:300px'></i></div></body>",
    )],
  );
  let line = text
    .lines()
    .find_map(|line| line.strip_prefix("SIZES "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's values: the children fit, so the boxes don't scroll, and the shadow of a scrolled box stays at its edge.
  assert_eq!(line, "190,190,77,77 190,190,77,77 80,80,300,60 EDGE f00");
}

#[test]
#[ignore = "requires the macOS window server"]
fn backgrounds_stay_out_of_the_scroll_range_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        await run("document.getElementById('s').scrollTop = 100");
        await draw(3);
        const sizes = await run("[...document.querySelectorAll('.c')].map(c => [c.scrollWidth, c.clientWidth, c.scrollHeight, c.clientHeight].join(',')).join(' ')");
        const bytes = (await win.webContents.capturePage({ x: 205, y: 205, width: 1, height: 1 })).toBitmap();
        console.log('SIZES ' + sizes + ' EDGE ' + [bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        "#,
    &[(
      "t.html",
      "<body style='margin:0'><style>.c{width:120px;height:60px;padding:14px 16px;box-sizing:border-box;overflow-x:auto}.c i{display:block;height:20px}</style>\
             <div class=c style='background:radial-gradient(#111,#000)'><i></i></div>\
             <div class=c style='background:#000;background-clip:padding-box'><i></i></div>\
             <div class=c id=s style='position:absolute;left:200px;top:200px;padding:0;background:linear-gradient(#f00 0 20px,#fff 0)'><i style='height:300px'></i></div></body>",
    )],
  );
  let line = text
    .lines()
    .find_map(|line| line.strip_prefix("SIZES "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's values: the child fits, so the boxes don't scroll, and the background of a scrolled box stays in place.
  assert_eq!(line, "120,120,60,60 120,120,60,60 120,120,300,60 EDGE f00");
}

#[test]
#[ignore = "requires the macOS window server"]
fn pseudo_element_layers_follow_the_inner_border_corner_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const out = [];
        for (const [x, y] of [[16, 16], [3, 30], [50, 30]]) {
            const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        console.log('COLORS ' + out.join(' '));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>p{margin:0}p::before{content:'';display:block;width:84px;height:44px;\
             border:8px solid red;border-radius:30px;background:linear-gradient(#000,#000)}</style><p></p></body>",
    )],
  );
  let line = text
    .lines()
    .find_map(|line| line.strip_prefix("COLORS "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's colors: inside the inner corner curve, in the left border, and in the middle.
  assert_eq!(line, "000 f00 000");
}

#[test]
#[ignore = "requires the macOS window server"]
fn fading_pseudo_elements_draw_at_their_animated_opacity_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const color = async () => {
            await draw(3);
            const bytes = (await win.webContents.capturePage({ x: 20, y: 20, width: 1, height: 1 })).toBitmap();
            return [bytes[2], bytes[1], bytes[0]].map(value => Math.round(value / 32)).join('.');
        };
        const first = await color();
        await run("document.getElementById('a').classList.add('on')");
        const changed = await color();
        console.log('LOOK ' + first + ' ' + changed + ' ' + await run("getComputedStyle(document.getElementById('a'), '::before').opacity"));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>@keyframes f{from,to{opacity:.5}}@keyframes g{from,to{opacity:.25}}\
             #a::before{content:'';position:absolute;inset:0;background:#f00;animation:f 1s infinite}#a.on::before{animation-name:g}</style>\
             <div id=a style='position:relative;width:60px;height:60px'></div></body>",
    )],
  );
  let look = text
    .lines()
    .find_map(|line| line.strip_prefix("LOOK "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's look: red at half opacity, then at a quarter, and the computed opacity follows the animation.
  assert_eq!(look, "8.4.4 8.6.6 0.25");
}

#[test]
#[ignore = "requires the macOS window server"]
fn transitions_start_in_the_frame_that_a_slow_observer_makes_long() {
  let text = run_hidden(
    r#"
        await load('t.html');
        const green = async () => Math.round((await win.webContents.capturePage({ x: 20, y: 20, width: 1, height: 1 })).toBitmap()[1] / 32);
        await run("new ResizeObserver(() => { const end = performance.now() + 120; while (performance.now() < end); document.getElementById('c').textContent += 'x' }).observe(document.getElementById('b')); 1");
        await draw(3);
        await run("document.getElementById('a').className = 'on'; document.getElementById('b').style.width = '20px'; 1");
        console.log('LOOK ' + await green() + ' ' + await green());
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>#a{width:60px;height:60px;background:#f00;transition:opacity .4s linear}#a.on{opacity:0}</style>\
             <div id=a></div><div id=b style='width:10px;height:10px'></div><div id=c></div></body>",
    )],
  );
  let look = text
    .lines()
    .find_map(|line| line.strip_prefix("LOOK "))
    .unwrap_or_else(|| panic!("{text}"));
  // The observer takes 120 ms of the first frame, which shows the start, and the next frame is 16 ms later.
  assert_eq!(look, "0 0");
}

#[test]
#[ignore = "requires the macOS window server"]
fn faded_leaves_with_overlapping_paints_fade_as_a_group() {
  let text = run_hidden(
    r#"
        await load('t.html');
        await draw(3);
        const red = async (x, y) => (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()[2];
        console.log('LOOK ' + [await red(17, 40), await red(122, 40), await red(140, 140)].map(value => Math.round(value / 32)).join());
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>i{position:absolute;width:60px;height:60px;opacity:.5}</style>\
             <i style='left:20px;top:20px;box-shadow:0 0 0 6px #fff,0 0 0 12px #000'></i>\
             <i style='left:120px;top:20px;background:#000;border:6px solid #fff'></i>\
             <i style='left:120px;top:120px;background:#000'></i></body>",
    )],
  );
  let look = text
    .lines()
    .find_map(|line| line.strip_prefix("LOOK "))
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome's look: the white ring and the border hide what is under them, and a lone background fades alone.
  assert_eq!(look, "8,8,4");
}

#[test]
#[ignore = "requires the macOS window server"]
fn blur_animations_draw_their_animated_blur_like_chrome() {
  let text = run_hidden(
    r#"
        await load('t.html');
        await draw(3);
        const shades = [];
        for (const [x, y] of [[10, 40], [16, 40], [20, 40], [24, 40], [30, 40], [140, 50], [146, 50], [150, 50], [154, 50], [160, 50], [146, 90]]) {
            const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
            shades.push([bytes[2], bytes[1], bytes[0]]);
        }
        console.log('SHADES ' + JSON.stringify(shades));
        "#,
    &[(
      "t.html",
      "<body style='margin:0;background:#fff'><style>@keyframes f{from{filter:blur(0)}to{filter:blur(8px)}}\
             @keyframes g{from{backdrop-filter:blur(0)}to{backdrop-filter:blur(12px)}}\
             #s{position:absolute;left:20px;top:20px;width:40px;height:40px;background:#000;filter:blur(0);animation:f 1000s linear -500s}\
             #p{position:absolute;left:100px;top:0;width:100px;height:100px;background:linear-gradient(90deg,red 50%,blue 50%)}\
             #b{position:absolute;left:100px;top:20px;width:100px;height:60px;backdrop-filter:blur(0);animation:g 1000s linear -500s}</style>\
             <div id=s></div><div id=p></div><div id=b></div></body>",
    )],
  );
  let shades: Vec<[i32; 3]> = text
    .lines()
    .find_map(|line| line.strip_prefix("SHADES "))
    .and_then(|json| serde_json::from_str(json).ok())
    .unwrap_or_else(|| panic!("{text}"));
  // Chrome halfway through: the square blurred by 4px, and the edge of the stripes under the backdrop by 6px.
  let chrome = [
    [253, 253, 253],
    [206, 206, 206],
    [115, 115, 115],
    [33, 33, 33],
    [1, 1, 1],
    [240, 0, 15],
    [184, 0, 71],
    [119, 0, 136],
    [58, 0, 197],
    [10, 0, 245],
    [255, 0, 0],
  ];
  for (shade, chrome) in shades.iter().zip(chrome) {
    assert!(
      shade.iter().zip(chrome).all(|(a, b)| (a - b).abs() <= 16),
      "{shades:?}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn corner_shapes_draw_like_chrome() {
  // Points that Chromium draws black (inside) or white (outside) for these shapes.
  run_hidden(
    r#"
        await load('page.html');
        const shade = async (x, y) => (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()[1];
        const points = [
            ['squircle in', 10, 10, true], ['squircle out', 4, 4, false],
            ['bevel out', 125, 15, false], ['bevel in', 135, 25, true],
            ['scoop out', 245, 25, false], ['scoop in', 255, 35, true], ['scoop side', 222, 50, true],
            ['notch out', 30, 140, false], ['notch in', 45, 120, true], ['notch side', 10, 155, true],
            ['round out', 120, 120, false], ['round in', 125, 125, true],
        ];
        for (const [name, x, y, inside] of points) {
            const value = await shade(x, y);
            if ((value < 128) !== inside) fail(name + ' ' + value);
        }
        const style = await run(`(() => {
            const cs = getComputedStyle(document.querySelector('div'));
            return [cs.cornerShape, cs.cornerTopLeftShape, CSS.supports('corner-shape', 'superellipse(-2.5)'), CSS.supports('corner-shape', 'blob')].join();
        })()`);
        if (style !== 'superellipse(2),superellipse(2),true,false') fail(style);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><style>div{position:absolute;top:0;width:100px;height:100px;\
             background:black;border-radius:40px}</style><div style='left:0;corner-shape:squircle'></div>\
             <div style='left:110px;corner-shape:bevel'></div><div style='left:220px;corner-shape:scoop'></div>\
             <div style='left:0;top:110px;corner-shape:notch'></div><div style='left:110px;top:110px'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn wide_gamut_colors_draw_in_display_p3() {
  // Values of Chromium with `--force-color-profile` srgb and display-p3-d65.
  let page = "<body style='margin:0;background:white'><style>body>*{position:absolute;width:100px;height:100px}</style>\
        <div style='left:0;top:0;background:#f00'></div>\
        <div style='left:100px;top:0;background:rgb(200,100,50)'></div>\
        <div style='left:200px;top:0;background:oklch(0.64 0.31 48)'></div>\
        <div style='left:300px;top:0;background:color(display-p3 0 1 0)'></div>\
        <div style='left:0;top:100px;background:blue'><div style='height:100%;background:rgba(255,0,0,.5)'></div></div>\
        <div style='left:100px;top:100px;background:linear-gradient(90deg,#f00,#00f)'></div>\
        <svg style='left:200px;top:100px'><rect width='100' height='100' fill='#f00'/></svg>\
        <div style='left:300px;top:100px;box-sizing:border-box;border:50px solid oklch(0.64 0.31 48)'></div>\
        <div style='left:0;top:200px;background:blue'><div style='height:100%;background:oklch(0.64 0.31 48 / .5)'></div></div>\
        <div style='left:100px;top:200px;background:linear-gradient(90deg,oklch(0.64 0.31 48),#00f)'></div></body>";
  let main = |expected: &str| {
    format!(
      r#"
        await load('page.html');
        const points = [[50, 50], [150, 50], [250, 50], [350, 50], [50, 150], [150, 150], [250, 150], [350, 150], [50, 250], [150, 250]];
        const expected = {expected};
        const got = [];
        for (const [x, y] of points) got.push([...(await win.webContents.capturePage({{ x, y, width: 1, height: 1 }})).toBitmap()].slice(0, 3).reverse());
        if (got.some((pixel, at) => pixel.some((value, channel) => Math.abs(value - expected[at][channel]) > 2))) fail(JSON.stringify(got));
        "#
    )
  };
  let page = [("page.html", page)];
  run_hidden(
    &main(
      "[[255,0,0],[200,100,50],[255,0,0],[0,255,0],[128,0,127],[126,0,128],[255,0,0],[255,0,0],[128,0,127],[145,90,136]]",
    ),
    &page,
  );
  run_hidden(
    &(main(
      "[[234,51,35],[187,105,62],[249,36,0],[0,255,0],[117,26,140],[115,20,124],[234,51,35],[249,36,0],[124,18,123],[137,92,133]]",
    ) + "// FORCE_P3"),
    &page,
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn scroll_containers_snap_like_chrome() {
  let text = run_hidden(
    r#"
        await load('snap.html');
        console.log('SNAP ' + await run(`(() => {
            const box = document.getElementById('box'), out = [];
            for (const value of [41, 130, 999]) { box.scrollTop = value; out.push(box.scrollTop); }
            box.scrollTop = 80; box.scrollBy(0, 10); out.push(box.scrollTop);
            box.children[0].style.height = '120px'; out.push(box.scrollTop);
            box.style.scrollSnapType = 'none'; box.scrollTop = 50; out.push(box.scrollTop);
            box.style.scrollSnapType = ''; out.push(box.scrollTop);
            return out.join();
        })()`));
        "#,
    &[(
      "snap.html",
      "<body style='margin:0'><style>#box{width:200px;height:100px;overflow:auto;scroll-snap-type:y mandatory}#box>div{height:80px;scroll-snap-align:start}</style>\
             <div id=box><div></div><div></div><div></div><div></div><div></div><div></div><div></div><div></div></div></body>",
    )],
  );
  assert!(text.contains("SNAP 80,160,540,160,200,50,20"), "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn scroll_snaps_fire_events_and_reach_into_shadow_trees() {
  let text = run_hidden(
    r#"
        await load('snap.html');
        const step = async (name, code) => {
            await run(code + ';0');
            for (let i = 0; i < 4; i++) { await draw(); await run('new Promise(done => setTimeout(done, 20))'); }
            console.log('SNAP ' + name + ' ' + await run("log.splice(0).join(' ')"));
        };
        await step('load', '');
        await step('scroll', 'box.scrollTop = 50');
        await step('same', 'box.scrollTop = 90');
        await step('layout', "first.style.height = '100px'");
        await step('hide', "box.style.display = 'none'");
        await step('show', "box.style.display = ''");
        await step('off', "box.style.scrollSnapType = 'none'");
        await step('bars', "box.style.scrollSnapType = ''; bars.scrollTop = 110; log.splice(0); log.push(bars.scrollTop)");
        "#,
    &[(
      "snap.html",
      "<body style='margin:0'><style>.s{width:200px;height:100px;overflow:auto;scroll-snap-type:y mandatory}#bars{overflow:scroll;scroll-snap-type:y proximity}#bars::-webkit-scrollbar{width:20px;height:20px}#bars>div{height:60px;margin-bottom:80px;scroll-snap-align:end}</style>\
             <div class=s id=box><div id=host></div></div><div class=s id=bars><div id=b0></div><div id=b1></div><div id=b2></div></div><script>\
             globalThis.log = []; globalThis.box = document.getElementById('box'); globalThis.bars = document.getElementById('bars');\
             const root = document.getElementById('host').attachShadow({ mode: 'open' });\
             root.innerHTML = '<style>p{margin:0;height:80px;scroll-snap-align:start}</style>' + [0, 1, 2, 3].map(i => '<p id=p' + i + '></p>').join('');\
             globalThis.first = root.getElementById('p0');\
             for (const type of ['scrollsnapchanging', 'scrollsnapchange']) box['on' + type] = event => log.push(type.slice(10) + ':' + event.snapTargetBlock?.id + ',' + event.snapTargetInline + '@' + box.scrollTop);\
             </script></body>",
    )],
  );
  for line in [
    "load change:p0,null@0",
    "scroll changing:p1,null@80 change:p1,null@80",
    "same ",
    "layout ",
    "hide ",
    "show change:p1,null@100",
    "off change:undefined,null@100",
    "bars 120 change:p1,null@100",
  ] {
    assert!(
      text
        .lines()
        .any(|out| out.trim_end() == format!("SNAP {line}").trim_end()),
      "{line}: {text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn scroll_snaps_follow_chrome_in_events_focus_and_bars() {
  let text = run_hidden(
    r#"
        await load('snap.html');
        // `ends` scrolls come to rest in the step, and then its snap events come.
        const step = async (name, code, ends = 0) => {
            await run(code + ';0');
            while (await run("log.filter(event => String(event).endsWith('scrollend')).length") < ends) await draw();
            for (let i = 0; i < 4; i++) { await draw(); await run('new Promise(done => setTimeout(done, 20))'); }
            console.log('SNAP ' + name + ' ' + await run("log.splice(0).join(' ')"));
        };
        // The first snap of each box comes in a frame at rest after the load.
        while (await run("log.filter(event => event.endsWith(':change0')).length") < 2) await draw();
        await step('load', 'log.length = 0; log.push(gap.scrollLeft, gutter.scrollLeft, gutter.clientWidth)');
        await step('order', 'b.scrollTop = 85; a.scrollTop = 85; b.scrollTop = 170', 2);
        await step('anchor', "a.children[0].style.height = '120px'", 1);
        await step('focus', "b.children[1].firstChild.focus({ preventScroll: true }); b.scrollTop = 0; b.scrollTop = 85; log.push(b.scrollTop)", 1);
        await step('page', 'const d = document.documentElement; scrollTo(9999, 0); log.push(d.clientWidth - innerWidth, d.clientHeight - innerHeight, d.scrollWidth, scrollX + d.clientWidth)');
        "#,
    &[(
      "snap.html",
      "<body style='margin:0'><style>.s{width:200px;height:100px;overflow:auto;scroll-snap-type:y mandatory}.s::-webkit-scrollbar{display:none}.s>div{height:80px;scroll-snap-align:start}.s p{margin:0;height:80px;scroll-snap-align:start}\
             .x{width:120px;height:40px;overflow:hidden;scroll-snap-type:x mandatory}.x>div{width:500px;height:40px;padding-left:40px;box-sizing:border-box}.x p{margin:0;width:90px;height:40px;scroll-snap-align:start}\
             #gutter{overflow:auto;scrollbar-gutter:stable both-edges}#gutter>div{padding-left:20px}::-webkit-scrollbar{width:20px;height:14px}</style>\
             <div class=s id=a><div></div><div></div><div></div><div></div></div><div class=s id=b><div><p tabindex=0></p></div><div><p tabindex=0></p></div><div></div><div></div></div>\
             <div class=x id=gap><div><p></p></div></div><div class=x id=gutter><div><p></p></div></div><div style='width:1500px;height:10px'></div><script>\
             globalThis.log = [];for (const id of ['a', 'b', 'gap', 'gutter']) globalThis[id] = document.getElementById(id);\
             for (const box of [a, b]) for (const type of ['scrollsnapchanging', 'scrollsnapchange', 'scrollend']) box.addEventListener(type, event => log.push(box.id + ':' + type.replace('scrollsnap', '') + (event.snapTargetBlock ? [...box.children].indexOf(event.snapTargetBlock) : '')));\
             </script></body>",
    )],
  );
  for line in [
    "load 40 40 80",
    "order b:changing1 b:change1 b:scrollend a:changing1 a:change1 a:scrollend",
    "anchor a:scrollend",
    "focus 80 b:changing0 b:change0 b:scrollend",
    "page -20 -14 1500 1500",
  ] {
    assert!(
      text
        .lines()
        .any(|out| out.trim_end() == format!("SNAP {line}").trim_end()),
      "{line}: {text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn page_bars_follow_chrome() {
  let text = run_hidden(
    r#"
        const step = async (page, name, code) => {
            await load(page);
            await draw(2);
            console.log('BARS ' + name + ' ' + await run(`(() => { const d = document.documentElement, at = id => { const r = document.getElementById(id).getBoundingClientRect(); return [r.x, r.y, r.right, r.bottom].map(Math.round); }; const size = () => [d.clientWidth - innerWidth, d.clientHeight - innerHeight, d.scrollWidth - innerWidth, d.scrollHeight - innerHeight]; return [${code}].flat().join(); })()`));
        };
        // The fixed box stops at the bars, also one that its right and bottom insets place.
        await step('auto.html', 'fixed', "at('all').map((v, i) => i < 2 ? v : v - [innerWidth, innerHeight][i - 2]), at('end')[2] - innerWidth, at('end')[3] - innerHeight");
        await step('scroll.html', 'scroll', "(scrollTo(0, 70), scrollY), (scrollTo(9999, 9999), [scrollX, scrollY].map((v, i) => v - (d[['scrollWidth', 'scrollHeight'][i]] - d[['clientWidth', 'clientHeight'][i]])))");
        await step('hidden.html', 'hidden', "size(), (scrollTo(50, 60), [scrollX, scrollY])");
        await step('both.html', 'both', "size().slice(0, 2), (m.style.height = '10px', d.scrollHeight, size()), (m.style.height = '3000px', d.scrollHeight, size().slice(0, 2))");
        await step('rtl.html', 'rtl', "(scrollTo(-9999, 0), [scrollX + d.scrollWidth - d.clientWidth]), (scrollTo(9999, 0), scrollX)");
        await step('ltr.html', 'ltr', "(scrollTo(50, 0), scrollX), (scrollTo(-50, 0), scrollX)");
        "#,
    &[
      (
        "auto.html",
        "<style>body{margin:0}::-webkit-scrollbar{width:20px;height:14px}</style><body><div id=all style='position:fixed;inset:0'></div><div id=end style='position:fixed;right:0;bottom:0;width:10px;height:10px'></div><div style='width:3000px;height:3000px'></div></body>",
      ),
      (
        "scroll.html",
        "<style>html{overflow-y:scroll}body{margin:0}::-webkit-scrollbar{width:20px;height:14px}</style><body><div style='width:3000px;height:3000px'></div></body>",
      ),
      (
        "hidden.html",
        "<style>html{overflow:hidden}body{margin:0}</style><body><div style='width:3000px;height:3000px'></div><script>document.querySelector('div').style.cssText = `width:${innerWidth + 100}px;height:${innerHeight + 200}px`</script></body>",
      ),
      (
        "both.html",
        "<style>body{margin:0}::-webkit-scrollbar{width:20px;height:14px}</style><body><div id=m></div><script>globalThis.m = document.getElementById('m'); m.style.cssText = `width:${innerWidth - 10}px;height:3000px`</script></body>",
      ),
      (
        "rtl.html",
        "<style>body{margin:0;direction:rtl}::-webkit-scrollbar{width:20px;height:14px}</style><body><div style='width:3000px;height:3000px'></div></body>",
      ),
      (
        "ltr.html",
        "<style>html{direction:rtl}body{margin:0;direction:ltr}</style><body><div style='width:3000px;height:3000px'></div></body>",
      ),
    ],
  );
  for line in [
    "fixed 0,0,-20,-14,-20,-14",
    "scroll 70,0,0",
    "hidden 0,0,100,200,50,60",
    "both -20,-14,0,0,0,0,-20,-14",
    "rtl 0,0",
    "ltr 50,0",
  ] {
    assert!(
      text
        .lines()
        .any(|out| out.trim_end() == format!("BARS {line}")),
      "{line}: {text}"
    );
  }
}

#[test]
#[ignore = "requires the macOS window server"]
fn boxes_in_3d_rendering_contexts_draw_and_hit_by_depth_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        // BGRA to RGB.
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        const look = async (name, x, y, color, id) => {
            const seen = await pixel(x, y), hit = await run(`document.elementFromPoint(${x}, ${y}).id`);
            if (seen !== color || id && hit !== id) fail(name + ': ' + seen + ' on ' + hit);
        };
        const [red, green] = ['255,0,0', '0,128,0'];
        await look('front', 50, 50, red, 'front');
        await run("card.className = 'turned'");
        await look('back', 50, 50, green, 'back');
        // The first box in the tree is nearest to the viewer.
        await look('near', 170, 50, red, 'near');
        await run("near.style.transform = 'translateZ(-30px)'");
        await look('far', 170, 50, green, 'far');
        // Two planes that go through each other.
        await look('left', 270, 50, red);
        await look('right', 330, 50, green);
        // `opacity` flattens the children, which then paint in tree order.
        await run("near.style.transform = 'translateZ(30px)', near.parentNode.style.opacity = 0.99");
        await draw(2);
        const hit = await run('document.elementFromPoint(170, 50).id');
        if (hit !== 'far') fail('flat: ' + hit);
        const rect = JSON.parse(await run("card.className = 'edge', JSON.stringify(back.getBoundingClientRect())"));
        if (Math.abs(rect.x - 50) > 0.1 || rect.width > 0.1) fail('edge: ' + JSON.stringify(rect));
        "#,
    &[(
      "page.html",
      "<style>body{margin:0;background:#fff}.s{position:absolute;top:0;width:100px;height:100px;transform-style:preserve-3d}\
             .s>div{position:absolute;inset:0}.turned{transform:rotateY(180deg)}.edge{transform:rotateY(90deg)}</style>\
             <div class=s style='left:0'><div id=card style='transform-style:preserve-3d'><div id=front style='position:absolute;inset:0;background:#f00;backface-visibility:hidden'></div>\
             <div id=back style='position:absolute;inset:0;background:#008000;backface-visibility:hidden;transform:rotateY(180deg)'></div></div></div>\
             <div class=s style='left:120px'><div id=near style='background:#f00;transform:translateZ(30px)'></div><div id=far style='background:#008000'></div></div>\
             <div class=s style='left:250px'><div id=one style='background:#f00;transform:rotateY(45deg)'></div><div id=two style='background:#008000;transform:rotateY(-45deg)'></div></div>\
             <script>const card = document.getElementById('card'), near = document.getElementById('near'), back = document.getElementById('back')</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn boxes_take_the_pointer_where_3d_transforms_put_them_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const hit = async (name, x, y, id) => {
            const found = await run(`(node => node && (node.id || node.localName))(document.elementFromPoint(${x}, ${y}))`);
            if (found !== id) fail(name + ': ' + found + ' instead of ' + id);
        };
        // A plane behind the viewer takes no pointer, and one that crosses the viewer only the part before it.
        await hit('behind', 50, 50, 'a');
        await hit('behind flat', 150, 50, 'b');
        await hit('crossing', 270, 95, 'near');
        await hit('crossing', 270, 120, 'near');
        await hit('crossing', 270, 30, 'html');
        // A transform without an inverse draws nothing and takes no pointer.
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).join();
        for (const x of [320, 350, 380]) {
            await hit('singular', x, 30, 'html');
            if (await pixel(x, 30) !== '255,255,255') fail('singular at ' + x);
        }
        // A box that becomes inline, and a new node with the number of a removed box, lose the place in 3D.
        await run("turned.parentNode.id = 'line'");
        await hit('turned', 60, 220, 'line');
        await run("turned.style.cssText = ''");
        await draw(2);
        const [x, y] = JSON.parse(await run("(r => JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]))(turned.getBoundingClientRect())"));
        await hit('inline', x, y, 'turned');
        await run("document.querySelectorAll('.s, #boxes').forEach(node => node.remove())");
        await draw(10);
        await run("words.innerHTML = Array.from({ length: 60 }, (_, at) => '<span id=w' + at + '>word</span> ').join('')");
        await draw(2);
        const missed = await run("[...words.children].filter(word => { const r = word.getBoundingClientRect(); return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) !== word }).length");
        if (missed) fail('new words missed: ' + missed);
        "#,
    &[(
      "page.html",
      "<style>body{margin:0;background:#fff}.s{position:absolute;top:0;width:100px;height:100px;perspective:100px;pointer-events:none}\
             .s *{position:absolute;inset:0;pointer-events:auto}.k{background:#f00}#boxes i{position:absolute;display:block;width:30px;height:20px;transform:rotateX(40deg);left:0;top:300px}</style>\
             <div id=a style='position:absolute;inset:0 auto auto 0;width:100px;height:100px'></div><div id=b style='position:absolute;left:100px;top:0;width:100px;height:100px'></div>\
             <div class=s style='left:0'><div id=p style='transform-style:preserve-3d;pointer-events:none'><div id=c style='transform:translateZ(200px)'></div></div></div>\
             <div class=s style='left:100px'><div id=d style='transform:translateZ(200px)'></div></div>\
             <div class=s style='left:220px;height:200px;overflow:hidden'><div id=near class=k style='transform:rotateX(80deg) scaleY(4)'></div></div>\
             <div class=s style='width:30px;left:310px'><div class=k style='transform:scale3d(1,1,0)'></div></div>\
             <div class=s style='width:30px;left:340px;perspective:none;transform-style:preserve-3d'><div class=k style='transform:scaleZ(0)'></div></div>\
             <div class=s style='width:30px;left:370px;perspective:none'><div class=k style='transform:scaleZ(0)'></div></div>\
             <p style='position:absolute;top:200px;margin:0'><a id=turned style='display:inline-block;padding:20px 60px;pointer-events:auto;transform:rotateY(180deg);backface-visibility:hidden'>turned</a></p>\
             <div id=boxes style='transform-style:preserve-3d;pointer-events:none'><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i></div>\
             <div id=words style='position:absolute;top:0;width:400px'></div>\
             <script>const turned = document.getElementById('turned'), words = document.getElementById('words')</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn positioned_boxes_paint_in_their_new_order() {
  run_hidden(
    r#"
        await load('page.html');
        await draw(3);
        await run("const box = document.getElementById('box'); box.append(box.firstChild)");
        await draw();
        const seen = [...(await win.webContents.capturePage({ x: 10, y: 10, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        if (seen !== '255,0,0') fail(seen);
        "#,
    &[(
      "page.html",
      "<style>body{margin:0}#box{position:relative;height:90px}#box>div{position:absolute;inset:0;background:#f00}#box>.b{background:#00f}</style>\
             <div id=box><div>a</div><div class=b>b</div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn turning_3d_contexts_draw_their_last_frame() {
  run_hidden(
    r#"
        await load('page.html');
        // BGRA to RGB.
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        await run("document.body.className = 'on'");
        await draw(30);
        await new Promise(resolve => setTimeout(resolve, 300));
        const seen = await pixel(50, 50);
        if (seen !== '0,128,0') fail(seen);
        "#,
    &[(
      "page.html",
      "<style>body{margin:0;background:#fff}#s{perspective:400px;width:100px}#card{height:100px;transform-style:preserve-3d;transition:transform .2s}\
             .on #card{transform:rotateY(180deg)}#card>div{position:absolute;inset:0;background:#f00;backface-visibility:hidden}\
             #card>.b{background:#008000;transform:rotateY(180deg)}i{display:block;width:9px;height:9px;animation:m .2s infinite}@keyframes m{to{translate:9px}}</style>\
             <div id=s><div id=card><div><i></i></div><div class=b></div></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pseudo_element_borders_draw_their_style_like_boxes() {
  run_hidden(
    r#"
        await load('page.html');
        await draw(3);
        const rect = async (x, y) => (await win.webContents.capturePage({ x, y, width: 80, height: 30 })).toBitmap();
        for (const [name, y] of [['dashed', 0], ['ridge', 40], ['mixed', 80], ['dotted', 120], ['double', 160]]) {
            const [pseudo, box] = [await rect(0, y), await rect(200, y)];
            const off = pseudo.findIndex((value, at) => Math.abs(value - box[at]) > 8);
            if (off >= 0) fail(name + ' differs at ' + (off >> 2) % 80 + ',' + Math.floor((off >> 2) / 80));
        }
        "#,
    &[(
      "page.html",
      "<style>body{margin:0;background:#fff}.a{position:absolute;left:0;width:80px}\
             .a::before,.a>i{content:'';display:block;box-sizing:border-box;width:80px;height:30px}.a>i{position:absolute;left:200px;top:0}\
             .d::before,.d>i{border:2px dashed #a00}.r::before,.r>i{border:6px ridge rgb(200,150,100)}\
             .m::before,.m>i{border:3px solid #00a;border-style:solid dashed}.o::before,.o>i{border:4px dotted #0a0}\
             .w::before,.w>i{border:6px double #a0a}</style>\
             <div class='a d' style=top:0><i></i></div><div class='a r' style=top:40px><i></i></div>\
             <div class='a m' style=top:80px><i></i></div><div class='a o' style=top:120px><i></i></div>\
             <div class='a w' style=top:160px><i></i></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn broken_background_images_load_once() {
  let text = run_hidden(
    r#"
        await load('page.html');
        // A selection change paints the page again without a new box.
        for (let n = 0; n < 6; n++) {
            await run(`getSelection().selectAllChildren(document.getElementById(${n % 2 ? "'a'" : "'b'"}))`);
            await draw();
            await new Promise(resolve => setTimeout(resolve, 30));
        }
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><div style='width:60px;height:60px;background-image:url(data:image/png;base64,AAAA)'></div>\
             <p id=a>a</p><p id=b>b</p></body>",
    )],
  );
  let errors = text.matches("omapp: CSS image").count();
  assert_eq!(errors, 1, "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_boxes_round_their_corners_like_blocks() {
  run_hidden(
    r#"
        await load('page.html');
        const bitmap = async (x, y) => (await win.webContents.capturePage({ x, y, width: 14, height: 14 })).toBitmap();
        for (const radius of ['16px', '16px / 12px', '50%', '9999px', '40% 10px']) {
            // A block of the same size and radius, at a whole pixel offset from the span.
            const at = JSON.parse(await run(`(() => {
                const span = document.getElementById('span'), block = document.getElementById('block');
                span.style.borderRadius = block.style.borderRadius = '${radius}';
                const r = span.getBoundingClientRect();
                Object.assign(block.style, { left: r.x + 'px', top: r.y + 100 + 'px', width: r.width + 'px', height: r.height + 'px' });
                return JSON.stringify([Math.floor(r.x), Math.floor(r.y), Math.floor(r.right) - 14, Math.floor(r.bottom) - 14]);
            })()`));
            for (const [x, y] of [[at[0], at[1]], [at[2], at[1]], [at[0], at[3]], [at[2], at[3]]]) {
                const [inline, block] = [await bitmap(x, y), await bitmap(x, y + 100)];
                const off = inline.findIndex((value, index) => Math.abs(value - block[index]) > 24);
                if (off >= 0) fail(radius + ' at ' + [x, y] + ' byte ' + off + ': ' + inline[off] + ' vs ' + block[off]);
            }
        }
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff;font:40px/60px sans-serif'><p style='margin:0'>\
             <span id=span style='background:#f00;color:transparent;padding:0 30px'>ab</span></p>\
             <div id=block style='position:absolute;box-sizing:border-box;background:#f00'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn legacy_webkit_gradients_draw_like_chrome() {
  run_hidden(
    r#"
        await load('legacy.html');
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        const near = (got, want) => got.every((value, index) => Math.abs(value - want[index]) <= 40);
        for (const [y, kind] of [[5, 'linear'], [25, 'gradient()'], [45, 'angle']]) {
          const [start, end] = [await pixel(2, y), await pixel(197, y)];
          if (!near(start, [255, 0, 0]) || !near(end, [0, 0, 255])) fail(`${kind}: ${start} ${end}`);
        }
        const [center, corner] = [await pixel(100, 80), await pixel(1, 61)];
        if (!near(center, [255, 0, 0]) || !near(corner, [0, 0, 255])) fail(`radial: ${center} ${corner}`);
        if (await run("getComputedStyle(document.getElementById('a')).backgroundImage") !== '-webkit-linear-gradient(left, red, blue)') fail('the computed value keeps the old function');
        "#,
    &[(
      "legacy.html",
      "<body style='margin:0;background:#fff'><style>div{width:200px;height:20px}</style>\
             <div id=a style='background:-webkit-linear-gradient(left, red, blue)'></div>\
             <div style='background:-webkit-gradient(linear, left top, right top, from(red), to(blue))'></div>\
             <div style='background:-webkit-linear-gradient(180deg, blue, red)'></div>\
             <div style='height:40px;background:-webkit-radial-gradient(center, ellipse cover, red, red 10%, blue)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn content_and_list_style_images_draw_like_chrome() {
  let svg = "\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='20' height='10'%3E%3Crect width='20' height='10' fill='red'/%3E%3C/svg%3E\"";
  let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEElEQVR4nGNgYPiPAw2gBADTeS/R6fwvzgAAAABJRU5ErkJggg==";
  let page = format!(
    "<!doctype html><body style='margin:0;font:16px/20px sans-serif;background:white'><style>\
         p{{margin:0;height:40px}} ul{{margin:0;padding-left:40px;height:40px}}\
         #a::before{{content:url({svg})}}\
         #b::before{{content:url({png}) ' x' url({svg}) / 'alt'}}\
         #c::before{{content:linear-gradient(red,red);display:block;width:30px;height:10px}}\
         #d{{list-style-image:url({png})}} #e{{list-style:inside url({svg})}}\
         #f{{list-style:square url(missing.png)}} #g li::marker{{content:url({png})}}\
         #h{{list-style:url({png}) none;position:absolute;left:200px;top:0}}</style>\
         <p id=a>A</p><p id=b>B</p><p id=c>C</p><ul id=d><li>D</ul><ul id=e><li><span id=es>E</span></ul>\
         <ul id=f><li>F</ul><ul id=g><li>G</ul><ul id=h><li>H</ul></body>"
  );
  let text = run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('page.html');
        await appears(() => pixel(10, 10), color => color[0] >= 200, 'the content image');
        for (const [x, y] of [[10, 10], [10, 3], [4, 52], [30, 50], [15, 85], [15, 95], [29, 132], [35, 132], [50, 170], [28, 209], [36, 252], [229, 12]]) {
            console.log(`PIXEL ${x} ${y} ${(await pixel(x, y)).join(' ')}`);
        }
        console.log('SPAN ' + await run("document.getElementById('es').getBoundingClientRect().x"));
        "#,
    &[("page.html", &page)],
  );
  let pixel = |x: u32, y: u32| -> [u8; 3] {
    let line = text
      .lines()
      .find_map(|line| line.strip_prefix(&format!("PIXEL {x} {y} ")))
      .unwrap_or_else(|| panic!("{text}"));
    let parts: Vec<u8> = line.split(' ').map(|v| v.parse().unwrap()).collect();
    [parts[0], parts[1], parts[2]]
  };
  let near = |x: u32, y: u32, expected: [u8; 3], what: &str| {
    let actual = pixel(x, y);
    assert!(
      actual
        .iter()
        .zip(expected)
        .all(|(a, e)| a.abs_diff(e) <= 40),
      "{what}: pixel at {x},{y} is {actual:?}, Chrome paints {expected:?}"
    );
  };
  let [red, blue, white, black] = [[255, 0, 0], [0, 0, 255], [255; 3], [0; 3]];
  near(
    10,
    10,
    red,
    "an SVG in `content` takes its natural size on the baseline",
  );
  near(
    10,
    3,
    white,
    "an SVG in `content` takes its natural size on the baseline",
  );
  near(4, 52, blue, "images and text of `content` share a line");
  near(30, 50, red, "images and text of `content` share a line");
  near(
    15,
    85,
    red,
    "a gradient in `content` takes the size of a block",
  );
  near(
    15,
    95,
    white,
    "a gradient in `content` takes the size of a block",
  );
  near(
    29,
    132,
    blue,
    "an outside image marker ends 7px before the text",
  );
  near(
    35,
    132,
    white,
    "an outside image marker ends 7px before the text",
  );
  near(50, 170, red, "an inside image marker starts the line");
  near(
    28,
    209,
    black,
    "a marker image that doesn't load gives the type",
  );
  near(36, 252, blue, "`::marker` content draws its images");
  near(229, 12, blue, "`list-style: url() none` draws the image");
  assert!(
    text.contains("SPAN 67"),
    "an inside image marker is 7px from the text: {text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn clip_paths_clip_hit_tests_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const hits = await run(`[[5, 5], [50, 50], [95, 95], [110, 10], [190, 90], [205, 5], [215, 50], [203, 15], [305, 50], [350, 50]]
        .map(([x, y]) => { const hit = document.elementFromPoint(x, y); return hit.id || hit.tagName; }).join()`);
      // Chrome's hits: the clip path hides the box and its children from the pointer outside the shape.
      if (hits !== 'BODY,k,BODY,p,BODY,BODY,i,BODY,BODY,b') fail(hits);
    "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex;flex-wrap:wrap'><style>div{width:100px;height:100px;background:#ccc}</style>\
       <div id=c style='clip-path:circle(50%)'><div id=k style='width:100px;height:100px;background:red'></div></div>\
       <div id=p style='clip-path:polygon(0 0,100% 0,0 100%)'></div>\
       <div id=i style='clip-path:inset(10px round 20px)'></div>\
       <div id=b style='clip-path:content-box;padding:20px;width:60px;height:60px;transform:rotate(90deg)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pseudo_element_boxes_take_hits_for_their_element_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const hits = await run(`[[350, 50], [50, 50], [250, 170], [205, 125], [295, 215], [180, 260], [50, 260]]
        .map(([x, y]) => { const hit = document.elementFromPoint(x, y); return hit.id || hit.tagName; }).join()`);
      // Chrome's hits: a box outside its element, the corners that its clip path cuts, and `pointer-events: none`.
      if (hits !== 'a,a,b,BODY,BODY,BODY,c') fail(hits);
    "#,
    &[(
      "page.html",
      "<style>body{margin:0}#a{position:relative;width:100px;height:100px;background:#eee}\
       #a::before{content:'';position:absolute;left:300px;top:0;width:100px;height:100px;background:red}\
       #b{width:100px;height:100px;margin-top:20px;background:#ddd}\
       #b::after{content:'';display:block;width:100px;height:100px;margin-left:200px;background:blue;clip-path:circle(50px at 50px 50px)}\
       #c{position:relative;width:100px;height:40px;background:#ccc;margin-top:20px}\
       #c::before{content:'';position:absolute;left:150px;top:0;width:80px;height:40px;background:green;pointer-events:none}</style>\
       <div id=a></div><div id=b></div><div id=c></div>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn floated_pseudo_elements_take_text_around_them_like_chrome() {
  let text = run_hidden(
    r#"
      await load('page.html');
      console.log('LOOK ' + await run(`JSON.stringify([...document.getElementById('s').getClientRects()]
        .map(b => [b.left, b.top, b.width].map(v => Math.round(v * 100) / 100).join(',')))`));
    "#,
    &[(
      "page.html",
      "<style>body{margin:0;font:16px/20px Helvetica}#f{width:200px}#f::before{content:'';float:left;width:50px;height:50px;background:red}</style>\
       <div id=f><span id=s>text text text text text text text text text text</span></div>",
    )],
  );
  // Chrome's lines: the text wraps beside the float.
  assert!(
    text.contains(r#"LOOK ["50,0.5,146.73","50,20.5,146.73"]"#),
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn url_clip_paths_clip_hit_tests_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const hits = await run(`[[5, 5], [50, 50], [15, 50], [120, 50], [160, 50], [195, 50]]
        .map(([x, y]) => { const hit = document.elementFromPoint(x, y); return hit.id || hit.tagName; }).join()`);
      // Chrome's hits: a `<clipPath>` in user space, and one in the bounding box with a width from a rule.
      if (hits !== 'BODY,k,k,BODY,o,o') fail(hits);
      // Chrome's colors, also of a clip path with a mask.
      await draw(3);
      const out = [];
      for (const [x, y] of [[5, 5], [15, 50], [120, 50], [160, 50], [205, 5], [250, 50]]) {
        const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
        out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 230 ? 'f' : value < 60 ? '0' : 'c').join(''));
      }
      if (out.join() !== 'fff,ccc,fff,ccc,fff,f00') fail('colors: ' + out.join());
    "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex'><style>div{width:100px;height:100px;background:#ccc} #o rect{width:.5px}</style>\
       <svg width=0 height=0 style='position:absolute'><clipPath id=c><circle cx=50 cy=50 r=40 /></clipPath>\
       <clipPath id=o clipPathUnits=objectBoundingBox><rect x=.5 width=1 height=1 /></clipPath></svg>\
       <div id=u style='clip-path:url(#c)'><div id=k></div></div><div id=o style='clip-path:url(#o)'></div>\
       <div style='clip-path:url(#c);mask:linear-gradient(#000,#000);background:red'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn svg_color_matrices_work_in_linear_rgb_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      await draw(3);
      const grays = [];
      for (let index = 0; index < 5; index++) {
        const bytes = (await win.webContents.capturePage({ x: 25 + 50 * index, y: 25, width: 1, height: 1 })).toBitmap();
        grays.push(bytes[1]);
      }
      // Chrome's grays: 127 in linearRGB, the initial value, and 54 in sRGB and for the CSS filter.
      const want = [127, 54, 54, 127, 54];
      if (grays.some((gray, index) => Math.abs(gray - want[index]) > 3)) fail(grays.join());
    "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex'><style>div{width:50px;height:50px;background:red}</style>\
       <svg width=0 height=0 style='position:absolute'><filter id=g><feColorMatrix type=saturate values=0 /></filter>\
       <filter id=s color-interpolation-filters=sRGB><feColorMatrix type=saturate values=0 /></filter>\
       <filter id=t style='color-interpolation-filters:sRGB'><feColorMatrix type=saturate values=0 /></filter>\
       <filter id=p color-interpolation-filters=sRGB><feColorMatrix type=saturate values=0 color-interpolation-filters=linearRGB /></filter></svg>\
       <div style='filter:url(#g)'></div><div style='filter:url(#s)'></div><div style='filter:url(#t)'></div>\
       <div style='filter:url(#p)'></div><div style='filter:grayscale(1)'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn border_images_with_very_many_tiles_draw_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      await draw(3);
      const colors = [];
      for (const [x, y] of [[200, 1], [1, 100], [200, 100]]) {
        const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
        colors.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
      }
      // Chrome's colors: the top and left parts each repeat their thin slice over 17000 times.
      if (colors.join() !== 'f00,f00,fff') fail(colors.join());
    "#,
    &[(
      "page.html",
      "<body style='margin:0;background:#fff'><div style='width:392px;height:292px;border:4px solid transparent;\
       border-image:linear-gradient(#f00,#f00) 49.9% / 4px repeat'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn fixed_backgrounds_of_boxes_take_the_viewport_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const look = async () => {
        await draw(3);
        const out = [];
        for (const y of [60, 90, 120, 160, 210, 240]) {
          const bytes = (await win.webContents.capturePage({ x: 50, y, width: 1, height: 1 })).toBitmap();
          out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        return out.join();
      };
      // Chrome's colors: the first box shows the gradient of the viewport, and the one in a transform its own.
      const first = await look();
      if (first !== 'f00,f00,00f,00f,f00,f00') fail('first: ' + first);
      await run('scrollTo(0, 60)');
      const scrolled = await look();
      if (scrolled !== 'f00,f00,00f,f00,00f,fff') fail('scrolled: ' + scrolled);
    "#,
    &[(
      "page.html",
      "<body style='margin:0;height:2000px'><div style='height:50px'></div>\
       <div style='height:150px;background:linear-gradient(red 100px, blue 100px) fixed'></div>\
       <div style='height:100px;transform:translateX(0);background:linear-gradient(red 50px, blue 50px) fixed'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn fixed_backgrounds_follow_background_clip_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const look = async () => {
        await draw(3);
        const out = [];
        for (const [x, y] of [[10, 50], [30, 50], [50, 50], [50, 30], [25, 165], [30, 190], [50, 230], [50, 265]]) {
          const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
          out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        return out.join();
      };
      // Chrome's colors: the content box, then the rounded padding box, before and after a scroll.
      const first = await look();
      if (first !== 'fff,fff,f00,fff,fff,00f,00f,fff') fail('first: ' + first);
      await run('scrollTo(0, 40)');
      const scrolled = await look();
      if (scrolled !== 'fff,fff,f00,f00,00f,00f,fff,fff') fail('scrolled: ' + scrolled);
    "#,
    &[(
      "page.html",
      "<body style='margin:0;height:2000px'><style>div{width:60px;height:60px;border:20px solid transparent;\
       padding:20px;background:linear-gradient(red 150px,blue 150px) fixed}</style>\
       <div style='background-clip:content-box'></div><div style='background-clip:padding-box;border-radius:50px'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn fixed_backgrounds_take_the_viewport_again_when_a_transform_animation_ends() {
  run_hidden(
    r#"
      await load('page.html');
      const look = async () => {
        const out = [];
        for (const y of [60, 90, 120, 160]) {
          const bytes = (await win.webContents.capturePage({ x: 50, y, width: 1, height: 1 })).toBitmap();
          out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '?').join(''));
        }
        return out.join();
      };
      await draw(4);
      await run('scrollTo(0, 30)');
      await new Promise(resolve => setTimeout(resolve, 400));
      await run('scrollTo(0, 0)');
      await draw(3);
      const first = await look();
      if (first !== 'f00,f00,00f,00f') fail('first: ' + first);
      await run('scrollTo(0, 60)');
      await draw(3);
      const scrolled = await look();
      if (scrolled !== 'f00,f00,00f,fff') fail('scrolled: ' + scrolled);
    "#,
    &[(
      "page.html",
      "<body style='margin:0;height:2000px'><style>@keyframes k{from{transform:translateY(0)}to{transform:none}}</style>\
       <div style='height:50px'></div><div style='animation:k .2s'>\
       <div style='height:150px;background:linear-gradient(red 100px, blue 100px) fixed'></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_backgrounds_and_borders_break_over_lines_like_chrome() {
  let page = "<body style='margin:0;background:white'><style>div{position:absolute;left:0;width:130px;font:20px/40px Menlo;color:transparent}\
    span{background:linear-gradient(to right,#f00 50%,#00f 50%)}</style>\
    <div style='top:0'>xx <span>aaaa bbbb cccc</span></div>\
    <div style='top:120px'>xx <span style='box-decoration-break:clone'>aaaa bbbb cccc</span></div>\
    <div style='top:200px;width:400px'><span style='background:none;border-style:solid dashed dotted double;border-width:6px;border-color:#f00 #0f0 #00f #000'>abcd</span></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const out = [];
            for (const [x, y] of [[45, 20], [80, 20], [10, 60], [25, 60], [40, 60], [100, 60]]) out.push(await pixel(x, y));
            console.log('SLICE ' + out.join(' '));
            out.length = 0;
            for (const [x, y] of [[45, 140], [75, 140], [40, 180], [70, 180]]) out.push(await pixel(x, y));
            console.log('CLONE ' + out.join(' '));
            out.length = 0;
            for (const [x, y] of [[30, 204], [57, 210], [57, 220], [14, 235], [1, 220], [2, 220], [4, 220]]) out.push(await pixel(x, y));
            console.log('SIDES ' + out.join(' '));
            "#
    ),
    &[("page.html", page)],
  );
  // Chrome's pixels, in the BGR order of the bitmap. `slice` lays the gradient over both lines as one.
  let (red, blue, green, black, white) = ("0,0,255", "255,0,0", "0,255,0", "0,0,0", "255,255,255");
  let line = |name: &str, pixels: &[&str]| format!("{name} {}", pixels.join(" "));
  assert!(
    text.contains(&line("SLICE", &[red, red, red, red, blue, blue])),
    "{text}"
  );
  assert!(
    text.contains(&line("CLONE", &[red, blue, red, blue])),
    "{text}"
  );
  // Each side keeps its own color and style.
  assert!(
    text.contains(&line(
      "SIDES",
      &[red, green, white, blue, black, white, black]
    )),
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn grouped_background_tiles_stay_across_frames() {
  const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
  let page = format!(
    "<body style='margin:0;background:white'><div style='width:100px;height:100px;background:url(data:image/png;base64,{RED}) 0 0/4px 4px'></div><p id=p>p</p></body>"
  );
  run_hidden(
    r#"
            await load('page.html');
            await draw(3);
            await new Promise(resolve => setTimeout(resolve, 100));
            await draw(3);
            const rasters = async () => JSON.parse(await MCP('memory', {})).windows[win.id].maps.backgrounds[0];
            const first = await rasters();
            if (!(first >= 2)) fail('the rasters of the box and its tile group: ' + first);
            // Changes elsewhere sweep the caches, and the box doesn't paint again.
            for (const color of ['red', 'blue', 'green']) {
                await run(`p.style.color = '${color}'`);
                await draw(2);
            }
            const after = await rasters();
            if (after !== first) fail('the rasters went: ' + first + ' then ' + after);
            "#,
    &[("page.html", &page)],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn background_rasters_of_cloned_parts_stay_while_the_parts_are_out_of_view() {
  const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
  let page = format!(
    "<body style='margin:0;background:white;height:5000px'><div style='width:130px;font:20px/40px Menlo;color:transparent'>xx \
     <span style='box-decoration-break:clone;background:url(data:image/png;base64,{RED}) 0 0/100% 100%'>aaaa bbbb cccc</span></div></body>"
  );
  run_hidden(
    r#"
            await load('page.html');
            await draw(3);
            await new Promise(resolve => setTimeout(resolve, 100));
            await draw(3);
            const rasters = async () => JSON.parse(await MCP('memory', {})).windows[win.id].maps.backgrounds[0];
            const first = await rasters();
            if (!(first >= 2)) fail('the rasters of the parts: ' + first);
            // A far scroll sweeps the caches, and the parts don't paint out of view.
            await run('scrollTo(0, 2000)');
            await draw(3);
            const after = await rasters();
            if (after !== first) fail('the rasters went: ' + first + ' then ' + after);
            "#,
    &[("page.html", &page)],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn inline_backgrounds_clip_blend_and_shade_over_lines_like_chrome() {
  run_hidden(
    r#"
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap().subarray(0, 3)].reverse();
        await load('page.html');
        const near = (got, want) => got.every((value, at) => Math.abs(value - want[at]) < 8);
        // Chrome's pixels.
        const checks = [
            ['content-box color', 30, 20, [255, 0, 0]],
            ['padding of a content-box color', 30, 35, [255, 255, 255]],
            ['content-box color on the next line', 30, 60, [255, 0, 0]],
            ['blended layers', 220, 20, [255, 199, 255]],
            ['blended layers on the next line', 220, 60, [255, 199, 255]],
            ['past the blended first line', 265, 20, [255, 255, 255]],
            ['outer band of a groove', 15, 120, [121, 0, 0]],
            ['inner band of a groove keeps its color', 18, 120, [204, 0, 0]],
            ['groove on the next line', 18, 160, [204, 0, 0]],
            ['right side of a groove', 72, 120, [204, 0, 0]],
            ['first right-to-left part takes the right of the image', 250, 120, [0, 0, 255]],
            ['next part takes the left', 260, 160, [255, 0, 0]],
        ];
        for (const [name, x, y, want] of checks) {
            const got = await pixel(x, y);
            if (!near(got, want)) fail(name + ': ' + got);
        }
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><style>div{position:absolute;width:130px;font:20px/40px Menlo;color:transparent}</style>\
       <div style='top:0;left:10px'><span style='background:#f00;background-clip:content-box;padding:8px;border:4px solid #00f'>aaaa bbbb</span></div>\
       <div style='top:0;left:200px;width:70px'><span style='background:linear-gradient(#08f,#08f),#f80;background-blend-mode:screen'>aaaa bbbb</span></div>\
       <div style='top:100px;left:20px;width:70px'><span style='outline:6px groove #c00'>aaaa bbbb</span></div>\
       <div style='top:100px;left:200px;width:70px;direction:rtl'><span style='background:linear-gradient(to right,#f00 50%,#00f 50%)'>aaaa bbbb</span></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn resize_grips_size_their_boxes_like_chrome() {
  run_hidden(
    r#"
      await load('page.html');
      const ink = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()][0] < 200;
      // Chrome draws the grip of a box with `overflow: hidden` too.
      if (!(await ink(296, 192)) || (await ink(290, 190))) fail('grip');
      const drag = async (x, y, to_x, to_y) => {
        await MCP('input', {window:win.id, action:'drag', x, y, to_x, to_y});
      };
      const cursor = async (x, y) => {
        await MCP('input', {window:win.id, action:'move', x, y});
        await draw(2);
        const list = JSON.parse(await MCP('windows'));
        return list.find(item => item.id === win.id).state.cursor;
      };
      // An arrow along the axes that the grip sizes.
      const cursors = [await cursor(115, 65), await cursor(290, 50), await cursor(150, 120)].join();
      if (cursors !== 'NwseResize,NsResize,Default') fail('cursors: ' + cursors);
      await drag(115, 65, 145, 95);
      await drag(290, 50, 330, 90);
      await drag(295, 195, 100, 100);
      await drag(105, 185, 125, 195);
      await drag(50, 30, 60, 40);
      // Chrome's sizes: the content box of a content-box box, at least 16px for the border box, only the axes of
      // `resize`, and nothing for a press outside the grip.
      const sizes = await run(`['a', 'v', 'm', 't'].map(id => {
        const style = document.getElementById(id).style;
        return style.width + ' ' + style.height;
      }).join()`);
      if (sizes !== '130px 80px,100px 90px,16px 16px,120px 50px') fail(sizes);
    "#,
    &[(
      "page.html",
      "<body style='margin:0'><div id=a style='position:absolute;left:10px;top:10px;width:100px;height:50px;overflow:auto;resize:both;border:5px solid black;padding:3px'>x</div>\
       <textarea id=t style='position:absolute;left:10px;top:150px;width:100px;height:40px'></textarea>\
       <div id=v style='position:absolute;left:200px;top:10px;width:100px;height:50px;overflow:hidden;resize:vertical;box-sizing:border-box;border:5px solid'></div>\
       <div id=m style='position:absolute;left:200px;top:150px;width:100px;height:50px;overflow:hidden;resize:both'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pseudo_elements_take_clip_path_and_outline_like_chrome() {
  let page = "<!DOCTYPE html><body style='margin:0;background:white'><style>\
    #a::before{content:'';position:absolute;left:20px;top:20px;width:60px;height:60px;background:blue;clip-path:circle(30px at 30px 30px)}\
    #b{position:absolute;left:150px;top:20px}#b::before{content:'';display:block;width:40px;height:40px;background:#0f0;outline:4px solid red;outline-offset:2px}\
    #c::before{content:'';position:absolute;left:250px;top:20px;width:60px;height:60px;background:blue;clip-path:inset(10px)}\
    </style><div id=a></div><div id=b></div><div id=c></div></body>";
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('page.html');
            const out = [];
            for (const [x, y] of [[22, 22], [50, 50], [147, 40], [193, 40], [170, 40], [255, 25], [280, 50]]) out.push(await pixel(x, y));
            console.log('PIXELS ' + out.join(' '));
            "#
    ),
    &[("page.html", page)],
  );
  // Chrome's pixels, in the BGR order of the bitmap: the shape and the inset cut the boxes, and the outline
  // goes around the box.
  assert!(
    text.contains("PIXELS 255,255,255 255,0,0 0,0,255 0,0,255 0,255,0 255,255,255 255,0,0"),
    "{text}"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn selections_of_inputs_have_the_normal_line_height() {
  run_hidden(
    r#"
        await load('page.html');
        // The blue rows of each field in CSS pixels.
        const rows = async id => {
          await run(`document.getElementById('${id}').focus(); document.getElementById('${id}').select()`);
          await draw();
          const bytes = (await win.webContents.capturePage({ x: 2, y: 0, width: 1, height: 180 })).toBitmap();
          let count = 0;
          for (let at = 0; at < bytes.length; at += 4) if (bytes[at] > 200 && bytes[at + 1] < 80 && bytes[at + 2] < 80) count++;
          return count / (bytes.length / 4 / 180);
        };
        const [tall, normal, area] = [await rows('tall'), await rows('normal'), await rows('area')];
        // Like Chrome, only the input leaves out its line height.
        if (Math.abs(tall - normal) > 0.5 || normal > 20 || area !== 40) fail('selection heights: ' + [tall, normal, area]);
        "#,
    &[(
      "page.html",
      "<style>body{margin:0}input,textarea{display:block;box-sizing:border-box;width:200px;height:60px;padding:0;border:0;outline:0;resize:none;color:transparent;font:14px/40px Helvetica}\
             ::selection{background:#00f}</style><input id=tall value=demo><input id=normal value=demo style='line-height:normal'><textarea id=area>demo</textarea>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn border_images_follow_their_slices() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        await appears(() => look([[8, 8]]), value => value === 'f00', 'the border image');
        // Slices of 14px show the blue inside of the image in the inner part of each corner.
        await run("document.getElementById('b').style.borderImageSlice = '14'");
        const sliced = await look([[1, 1], [8, 8], [51, 51]]);
        if (sliced !== 'f00 00f 00f') fail('new slices: ' + sliced);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><style>#b{width:40px;height:40px;border:10px solid;border-image:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='30' height='30'%3E%3Crect width='30' height='30' fill='red'/%3E%3Crect x='5' y='5' width='20' height='20' fill='blue'/%3E%3C/svg%3E\") 5 stretch}</style><div id=b></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn large_border_images_draw_all_their_edges() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        await appears(() => look([[5, 100]]), value => value === 'f00', 'the border image');
        const top = await look([[5, 5], [35, 5], [35, 100], [65, 100]]);
        if (top !== 'f00 f00 fff f00') fail('top: ' + top);
        await run('scrollTo(0, 1e6)');
        const bottom = await look([[5, 263], [35, 263], [65, 263], [35, 200], [65, 200]]);
        if (bottom !== 'f00 f00 f00 fff f00') fail('bottom: ' + bottom);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><style>#b{width:50px;height:3000px;border:10px solid;border-image:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='30' height='30'%3E%3Crect width='30' height='30' fill='red'/%3E%3Crect x='5' y='5' width='20' height='20' fill='blue'/%3E%3C/svg%3E\") 5 stretch}</style><div id=b></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn repeated_pixelated_backgrounds_keep_hard_edges() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        await appears(() => look([[3, 3]]), value => value === 'f00', 'the background');
        // Counts the pixels between red and blue.
        const mixed = async y => {
            const bytes = (await win.webContents.capturePage({ x: 0, y, width: 160, height: 40 })).toBitmap();
            let count = 0;
            for (let at = 0; at < bytes.length; at += 4) if (Math.min(bytes[at], bytes[at + 2]) > 20) count++;
            return count;
        };
        const [hard, smooth] = [await mixed(0), await mixed(40)];
        if (hard || !smooth) fail('mixed pixels: ' + hard + ' pixelated, ' + smooth + ' smooth');
        "#,
    &[(
      "page.html",
      "<body style='margin:0;background:white'><style>div{width:160px;height:40px;background:url(data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAwPCfCUQyMAAAFQcCATPcN/oAAAAASUVORK5CYII=) 0 0/40px 40px}</style><div style='image-rendering:pixelated'></div><div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn masks_take_the_natural_size_of_their_images_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        await appears(() => look([[5, 5]]), value => value === 'f00', 'the masks');
        const seen = [];
        for (const [name, points, want] of [
            ['auto', [[18, 8], [22, 5], [5, 12]], 'f00 fff fff'],
            ['width only', [[8, 3], [8, 7], [12, 3]], 'f00 fff fff'],
            ['contain at the left', [[2, 20], [18, 38], [22, 20]], 'f00 f00 fff'],
            ['cover at the bottom', [[2, 2], [38, 38]], 'f00 f00'],
            ['centered', [[8, 20], [12, 20], [20, 12], [20, 28], [28, 20], [32, 20]], 'fff f00 fff fff f00 fff'],
            ['ratio', [[2, 20], [18, 20], [38, 20]], 'fff f00 fff'],
        ]) {
            const got = await look(points.map(([x, y]) => [x + seen.length * 50, y]));
            seen.push(got === want ? '' : name + ': ' + got + ' instead of ' + want);
        }
        if (seen.join('')) fail(seen.filter(Boolean).join('; '));
        "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex;gap:10px;background:white'><style>i{width:40px;height:40px;background:red;mask:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='20' height='10'%3E%3Crect width='20' height='10' fill='black'/%3E%3C/svg%3E\") no-repeat}.t{mask-image:url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 20'%3E%3Crect width='10' height='20' fill='black'/%3E%3C/svg%3E\")}</style><i></i><i style='mask-size:10px'></i><i class=t style='mask-size:contain'></i><i class=t style='mask-size:cover;mask-position:bottom'></i><i style='mask-position:center'></i><i class=t style='mask-size:100% 100%'></i></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn mask_elements_keep_their_references() {
  run_hidden(
    r#"
        await load('page.html');
        const look = async points => {
            await draw(3);
            const out = [];
            for (const [x, y] of points) {
                const bytes = (await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap();
                out.push([bytes[2], bytes[1], bytes[0]].map(value => value > 200 ? 'f' : value < 60 ? '0' : '8').join(''));
            }
            return out.join(' ');
        };
        // The bar and the stops of the gradient come from other elements of the mask by `href`.
        const seen = await look([[10, 50], [50, 50], [90, 50], [110, 50], [190, 50]]);
        if (seen !== 'f00 f00 fff f00 fff') fail(seen);
        "#,
    &[(
      "page.html",
      "<body style='margin:0;display:flex;background:white'><style>div{width:100px;height:100px;background:red}</style>\
       <svg width=0 height=0 style='position:absolute'><mask id=m><g fill=white><rect id=r width=30 height=100 /><use href='#r' x=30 /></g></mask>\
       <mask id=n><linearGradient id=a><stop offset=.5 stop-color=white /><stop offset=.5 stop-color=black /></linearGradient>\
       <linearGradient id=b href='#a'/><rect width=100 height=100 fill='url(#b)'/></mask></svg>\
       <div style='mask:url(#m)'></div><div style='mask:url(#n)'></div></body>",
    )],
  );
}
