use super::*;

/// The start of a PNG file of `w` × `h` pixels (as far as its size is read).
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    v.extend(w.to_be_bytes());
    v.extend(h.to_be_bytes());
    v.extend([8, 6, 0, 0, 0]);
    v
}

#[test]
fn a_picture_becomes_a_symbol_with_named_connection_points() {
    let pins = parse_pins("VIN: 0,8; GND:40,8 ;").unwrap();
    let u = symbol(&[], "Controller board", "board.png", &png(200, 100), 40.0, None, pins).unwrap();
    assert_eq!(u.key, "user:controller_board");
    assert_eq!(u.name, "Controller board");
    // 40 mm wide, high by the aspect ratio of the picture, its top left corner at the origin.
    let Prim::Image { name, data, corners } = &u.prims[0] else { panic!("{:?}", u.prims) };
    assert_eq!((name.as_str(), *corners), ("board.png", [p(0., 0.), p(40., 0.), p(40., 20.), p(0., 20.)]));
    assert_eq!(Document { name: name.clone(), data: data.clone() }.bytes().unwrap(), png(200, 100));
    assert_eq!(u.pins.iter().map(|pin| (pin.label.as_str(), pin.pos)).collect::<Vec<_>>(), [("VIN", p(0., 8.)), ("GND", p(40., 8.))]);
    // A height of its own stretches it; the key stays unique.
    let other = symbol(std::slice::from_ref(&u), "Controller board", "board.png", &png(200, 100), 40.0, Some(30.0), Vec::new()).unwrap();
    assert_ne!(other.key, u.key);
    assert!(matches!(&other.prims[0], Prim::Image { corners, .. } if corners[2] == p(40., 30.)));
}

#[test]
fn an_svg_drawing_becomes_the_elements_of_the_symbol() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10">
        <rect x="0" y="0" width="20" height="10" fill="none" stroke="black"/>
        <circle cx="5" cy="5" r="2" fill="none" stroke="black"/>
        <line x1="10" y1="0" x2="10" y2="10" stroke="black"/>
    </svg>"#;
    let u = symbol(&[], "", "module.svg", svg.as_bytes(), 40.0, None, Vec::new()).unwrap();
    assert_eq!(u.name, "module.svg");
    assert!(u.prims.iter().any(|g| matches!(g, Prim::Poly { closed: true, pts, .. } if pts.contains(&p(0., 0.)) && pts.contains(&p(40., 20.)))), "{:?}", u.prims);
    assert!(u.prims.iter().any(|g| matches!(g, Prim::Circle { c, r, .. } if *c == p(10., 10.) && *r == 4.)), "{:?}", u.prims);
    assert!(u.prims.contains(&Prim::Line { a: p(20., 0.), b: p(20., 20.), dashed: false }), "{:?}", u.prims);
    // A byte order mark before the drawing is no part of it.
    assert_eq!(symbol(&[], "", "module.svg", format!("\u{feff}{svg}").as_bytes(), 40.0, None, Vec::new()).unwrap().prims, u.prims);
}

#[test]
fn other_files_sizes_and_points_are_refused() {
    assert!(symbol(&[], "x", "notes.txt", b"plain text", 40.0, None, Vec::new()).unwrap_err().contains("notes.txt"));
    assert!(symbol(&[], "x", "board.png", &png(2, 1), 0.0, None, Vec::new()).is_err());
    assert!(symbol(&[], "x", "board.png", &png(2, 1), 10.0, Some(-1.0), Vec::new()).is_err());
    let mut big = png(2, 1);
    big.resize(MAX_BYTES + 1, 0);
    assert!(symbol(&[], "x", "board.png", &big, 10.0, None, Vec::new()).unwrap_err().contains("4 MiB"));
    assert!(parse_pins("1:0,4;2:0").is_err());
    assert!(parse_pins("1:x,4").is_err());
    assert!(parse_pins("0,4").is_err());
}
