use super::*;

fn tool(scale: f32, small: bool) -> Tool {
    Tool::new(scale, small, (Take::Photo, Shape::Area), "F7".into()).unwrap()
}

fn middle(tool: &Tool, part: Part) -> POINT {
    let place = tool.places.of(part).unwrap();
    POINT { x: (place.left + place.right) / 2, y: (place.top + place.bottom) / 2 }
}

#[test]
fn everything_has_its_place() {
    for (scale, small) in [1.0, 1.25, 1.5, 2.0].into_iter().flat_map(|s| [(s, false), (s, true)]) {
        let tool = tool(scale, small);
        let (parts, (width, height)) = (&tool.places.parts, tool.places.size);
        assert_eq!(parts.len(), 8);
        // With its frame it has room where it says so.
        let needs = Places::needs(small) * scale;
        assert!(outer((width, height), scale).0 as f32 <= needs && height as f32 <= 51.0 * scale, "{width} x {height}, {needs}");
        for (i, (part, a)) in parts.iter().enumerate() {
            assert!(a.left >= 0 && a.right <= width && a.top >= 0 && a.bottom <= height, "{part:?}");
            assert!(parts[..i].iter().all(|(_, b)| super::super::choice::overlap(*a, *b).is_none()), "{part:?}");
            assert_eq!(tool.places.at(middle(&tool, *part)), Some(*part));
        }
        let new = parts[0].1;
        assert_eq!((tool.places.at(POINT { x: 1, y: 1 }), tool.places.at(POINT { x: new.left, y: height - 2 })), (None, None));
        // One line, and what is written in it has room.
        let middles = parts.iter().map(|(_, r)| r.top + r.bottom).collect::<Vec<_>>();
        assert!(middles.iter().all(|m| *m == height), "{middles:?} {height}");
        let wide = |words: &str| tool.canvas.measure(words, &tool.bar.font).0;
        assert!(wide("New") + tool.bar.px(SIGN + BESIDE + 12.0) <= new.right - new.left);
        let last = parts[7].1;
        let longest = if small { wide("10 s") + tool.bar.px(32.0) } else { WAITS.map(|secs| tool.bar.wide(wide(&delay(secs)))).into_iter().max().unwrap() };
        assert!(longest <= last.right - last.left, "at {scale}");
    }
}

#[test]
fn it_fits_on_narrow_screens() {
    let room = |wide: i32| RECT { left: -wide, top: 0, right: 0, bottom: 1880 };
    assert_eq!([fitting(1.5, false, room(1920)), fitting(1.0, false, room(1080)), fitting(2.0, true, room(1080))], [1.5, 1.0, 2.0]);
    // One that stands upright, with large text.
    let scale = fitting(1.5, false, room(1080));
    assert!(scale < 1.5 && outer(tool(scale, false).places.size, 1.5).0 <= 1080);
}

#[test]
fn everything_has_a_name() {
    let mut tool = tool(1.0, true);
    let (delay, text) = (Part::Choice(Button::Delay), Part::Choice(Button::Text));
    assert_eq!((tool.about(Part::New), tool.about(delay), tool.about(text)), ("New screenshot (F7)".into(), "No delay".into(), "Copy text".into()));
    assert!(tool.places.parts.iter().all(|(part, _)| !tool.about(*part).is_empty()));
    tool.pick(Button::Video);
    tool.pick(Button::Screen);
    tool.pick(Button::Delay);
    tool.pick(Button::Delay);
    assert_eq!((tool.take, tool.shape, tool.wait), (Take::Video, Shape::Screen, 5));
    // On another screen nothing of that is lost.
    tool.resize(1.5, true).unwrap();
    assert_eq!((tool.take, tool.shape, tool.wait, tool.scale), (Take::Video, Shape::Screen, 5, 1.5));
    assert_eq!((tool.about(Part::New), tool.about(delay)), ("New recording (F7)".into(), "Delay: 5 seconds".into()));
    // With the names on it there is more to say, and in the other style nothing is lost either.
    tool.resize(1.0, false).unwrap();
    assert_eq!((tool.take, tool.shape, tool.wait, tool.small), (Take::Video, Shape::Screen, 5, false));
    assert_eq!((tool.about(delay), tool.about(text)), ("Delay before capture".into(), "Copies text from your screen".into()));
    assert!(tool.places.parts.iter().all(|(part, _)| !tool.about(*part).is_empty()));
    tool.key.clear();
    tool.pick(Button::Text);
    assert_eq!(tool.about(Part::New), "Copy text from the screen");
}

#[test]
fn the_delay_goes_round() {
    let mut tool = tool(1.0, false);
    let mut next = || {
        tool.pick(Button::Delay);
        tool.wait
    };
    assert_eq!([next(), next(), next(), next(), next()], [3, 5, 10, 0, 3]);
}

/// Opens the real window, far away from every screen.
#[test]
fn it_opens_and_closes() {
    let core = super::super::super::testing::TestCore::new();
    let shared = core.arc();
    // It is as large as it should be on the screen with the pointer, wherever it opens.
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let scale = scale_at(pointer).0;
    let shown = thread::spawn(move || run(&shared, "F7".into(), false).map(|film| film.is_none()));
    let hwnd = loop {
        if let Some(hwnd) = find() {
            break hwnd;
        }
        thread::sleep(Duration::from_millis(5));
    };
    // The style changes in the settings while it is open.
    let size = || {
        let mut place = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut place) }.unwrap();
        (place.right - place.left, place.bottom - place.top)
    };
    assert_eq!(size(), outer(tool(scale, false).places.size, scale));
    // It is as large as things are where it is, which out there may be another screen.
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let small = outer(tool(scale, true).places.size, scale);
    restyle(SnipBar::Small);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while size() != small && std::time::Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(size(), small);
    let there = middle(&tool(scale, true), Part::Choice(Button::Text));
    let at = LPARAM(((there.y << 16) | there.x) as isize);
    for (message, at) in [(WM_MOUSEMOVE, at), (WM_LBUTTONDOWN, at), (WM_LBUTTONUP, at), (WM_CLOSE, LPARAM(0))] {
        unsafe { PostMessageW(hwnd, message, WPARAM(0), at) }.unwrap();
    }
    assert_eq!(shown.join().unwrap(), Ok(true));
    assert_eq!(last::chosen().0, Take::Text);
    last::keep((Take::Photo, Shape::Area));
    assert!(!unsafe { IsWindow(hwnd) }.as_bool());
}

/// Dev aid: how it looks, in `REWARP_DUMP_DIR`.
#[test]
#[ignore = "needs REWARP_DUMP_DIR"]
fn tool_looks() {
    let over = Some(Part::Choice(Button::Window));
    for (name, scale, small, wait, under) in [
        ("tool_1", 1.0, false, 0, None), ("tool_15", 1.5, false, 5, over), ("tool_small_1", 1.0, true, 0, None), ("tool_small_15", 1.5, true, 5, over),
    ] {
        let mut tool = tool(scale, small);
        (tool.wait, tool.under) = (wait, under);
        tool.compose();
        let (width, height) = tool.places.size;
        let bgra = tool.canvas.pixels().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join(format!("{name}.png"));
        rewarp::screenshot::save_png(&to, rewarp::screenshot::RawFrame { width: width as u32, height: height as u32, bgra }).unwrap();
    }
}
