use super::*;
use crate::sample::demo_project;

/// (group code, value) pairs of a DXF file.
fn pairs(dxf: &str) -> Vec<(i32, &str)> {
    let lines: Vec<&str> = dxf.lines().collect();
    assert_eq!(lines.len() % 2, 0, "odd number of lines");
    lines.chunks(2).map(|c| (c[0].trim().parse().expect("group code"), c[1])).collect()
}

/// Pages with their symbols exploded.
fn exploded(prj: &Project, pages: &[usize]) -> String {
    pages_dxf_with(prj, &Analysis::with_builtin(prj), pages, Symbols::Exploded)
}

#[test]
fn page_as_dxf() {
    let prj = demo_project();
    let dxf = exploded(&prj, &[1]);
    let p = pairs(&dxf);
    assert_eq!(p.last(), Some(&(0, "EOF")));
    let count = |kind: &str| p.iter().filter(|x| **x == (0, kind)).count();
    assert_eq!(count("SECTION"), 3);
    assert_eq!(count("ENDSEC"), 3);
    assert!(count("LINE") > 50);
    assert!(count("TEXT") > 20);
    assert!(count("CIRCLE") > 0);
    assert_eq!(count("POLYLINE"), count("SEQEND"));
    // Every entity is on one of our layers.
    let layers: Vec<&str> = p.windows(2).filter(|w| w[0].0 == 0 && w[1].0 == 8).map(|w| w[1].1).collect();
    assert!(layers.iter().all(|l| LAYERS.iter().any(|(n, _)| n == l)), "{layers:?}");
    assert!(layers.contains(&"OEC_WIRES") && layers.contains(&"OEC_XREF"));
    // Device tags are texts; y is flipped (page top = PAGE_H).
    assert!(p.contains(&(1, "-Q1")));
    let frame_top = p.windows(2).any(|w| w[0] == (20, "287.000") || w[1] == (20, "287.000"));
    assert!(frame_top);
}

#[test]
fn pages_side_by_side_and_unicode() {
    let prj = demo_project();
    let dxf = pages_dxf(&prj, &[1, 2]);
    let max_x = pairs(&dxf).iter().filter(|(c, _)| *c == 10).filter_map(|(_, v)| v.parse::<f32>().ok()).fold(0.0, f32::max);
    assert!(max_x > 420.0 + 20.0, "{max_x}");
    assert_eq!(dxf_text("1.5 mm²"), "1.5 mm\\U+00B2");
}

#[test]
fn project_layers_and_hidden_ones() {
    use crate::model::*;
    let mut prj = Project::default();
    prj.layers.push(crate::graphics::Layer::new("Notes 1"));
    prj.layers.push(crate::graphics::Layer { print: false, ..crate::graphics::Layer::new("Draft") });
    let pg = &mut prj.pages[0];
    pg.shapes.push(Shape { id: 90, kind: ShapeKind::Circle, a: crate::geom::p(50.0, 50.0), b: crate::geom::p(60.0, 50.0), layer: "Notes 1".into(), ..Default::default() });
    pg.texts.push(TextItem { id: 91, pos: crate::geom::p(50.0, 80.0), text: "only on screen".into(), layer: "Draft".into(), ..Default::default() });
    pg.dimensions.push(Dimension { id: 92, a: crate::geom::p(20.0, 100.0), b: crate::geom::p(60.0, 100.0), ..Default::default() });
    let dxf = pages_dxf(&prj, &[0]);
    let p = pairs(&dxf);
    assert!(p.contains(&(2, "USER_NOTES_1")));
    assert!(p.contains(&(8, "USER_NOTES_1")));
    assert!(p.contains(&(1, "40")), "dimension text");
    assert!(!dxf.contains("only on screen"));
}

#[test]
fn rotated_and_styled_texts() {
    use crate::model::*;
    let mut prj = Project::default();
    prj.pages[0].texts.push(TextItem {
        id: 90,
        pos: crate::geom::p(100.0, 100.0),
        text: "Up".into(),
        angle: 90.0,
        italic: true,
        underline: true,
        align: crate::symbols::Anchor::Center,
        ..Default::default()
    });
    let dxf = pages_dxf(&prj, &[0]);
    let p = pairs(&dxf);
    let at = p.iter().position(|x| *x == (1, "%%uUp")).expect("underlined text");
    let after: Vec<(i32, &str)> = p[at + 1..at + 6].to_vec();
    assert!(after.contains(&(50, "90.000")), "{after:?}");
    assert!(after.contains(&(51, "15.0")), "{after:?}");
    assert!(after.contains(&(72, "1")) && after.contains(&(73, "2")), "{after:?}");
}

#[test]
fn layers_that_become_equal_stay_apart() {
    use crate::model::*;
    let mut prj = Project::default();
    for (id, name) in [(90, "Layer A"), (91, "layer_a")] {
        prj.layers.push(crate::graphics::Layer::new(name));
        prj.pages[0].shapes.push(Shape { id, kind: ShapeKind::Circle, a: crate::geom::p(50.0, 50.0), b: crate::geom::p(60.0, 50.0), layer: name.into(), ..Default::default() });
    }
    let dxf = pages_dxf(&prj, &[0]);
    let p = pairs(&dxf);
    let table: Vec<&str> = p.iter().filter(|(c, v)| *c == 2 && v.starts_with("USER_")).map(|(_, v)| *v).collect();
    assert_eq!(table, ["USER_LAYER_A", "USER_LAYER_A_2"]);
    assert!(p.contains(&(8, "USER_LAYER_A")) && p.contains(&(8, "USER_LAYER_A_2")));
}

#[test]
fn characters_beyond_the_basic_plane() {
    assert_eq!(dxf_text("Ω \u{1F600}"), "\\U+03A9 ?");
}

#[test]
fn a_symbol_alone_as_a_drawing() {
    let def = crate::symbols::builtin("no").unwrap();
    let symbol = crate::model::SymbolInst { sym: "no".into(), pos: crate::geom::p(10.0, 10.0), ..Default::default() };
    let dxf = drawing_dxf(30.0, |d| crate::render::draw_symbol(d, def, &symbol, Ink::Line));
    assert!(dxf.starts_with("0\nSECTION\n2\nHEADER\n") && dxf.ends_with("0\nENDSEC\n0\nEOF\n"));
    let p = pairs(&dxf);
    assert!(p.contains(&(0, "LINE")) && p.contains(&(8, "OEC_LINES")));
    assert!(!p.iter().any(|(c, v)| *c == 2 && v.starts_with("USER_")));
}

/// The pairs of a section.
fn section<'a>(p: &'a [(i32, &'a str)], name: &str) -> &'a [(i32, &'a str)] {
    let start = p.windows(2).position(|w| w[0] == (0, "SECTION") && w[1] == (2, name)).unwrap_or_else(|| panic!("no section {name}"));
    let end = start + p[start..].iter().position(|x| *x == (0, "ENDSEC")).unwrap();
    &p[start + 2..end]
}

/// The entities of a section: kind and pairs.
fn entities<'a>(p: &[(i32, &'a str)]) -> Vec<(&'a str, Vec<(i32, &'a str)>)> {
    let mut out: Vec<(&str, Vec<(i32, &str)>)> = Vec::new();
    for x in p {
        match out.last_mut() {
            _ if x.0 == 0 => out.push((x.1, Vec::new())),
            Some(e) => e.1.push(*x),
            None => {}
        }
    }
    out
}

fn get<'a>(e: &[(i32, &'a str)], code: i32) -> Option<&'a str> {
    e.iter().find(|x| x.0 == code).map(|x| x.1)
}

/// A page with symbol `sym` placed at x = 100, 160 and 220 mm: upright, turned once
/// and mirrored, as -K1, -K2 and -K3 with the connection points 13 and 14.
fn three_times(sym: &str) -> Project {
    use crate::model::*;
    let mut prj = Project::default();
    for (id, x, rot, mirror, tag) in [(90, 100.0, 0, false, "-K1"), (91, 160.0, 1, false, "-K2"), (92, 220.0, 0, true, "-K3")] {
        let pins = vec!["13".into(), "14".into()];
        prj.pages[0].symbols.push(SymbolInst { id, sym: sym.into(), pos: crate::geom::p(x, 100.0), rot, mirror, tag: tag.into(), pins, ..Default::default() });
    }
    prj
}

/// Lines and texts of a DXF drawing as the project's DXF import reads it, sorted.
fn read_back(dxf: &str) -> (Vec<String>, Vec<String>) {
    let mut prj = Project::default();
    let r = crate::dxf_import::import_page(&mut prj, dxf, "", 0, crate::dxf_import::DxfOptions { fit: false }).unwrap();
    let page = &prj.pages[r.page];
    let at = |q: crate::geom::P| format!("{:.2} {:.2}", q.x + 0.0, q.y + 0.0);
    let mut lines: Vec<String> = page.shapes.iter().map(|s| if s.a.key() <= s.b.key() { (s.a, s.b) } else { (s.b, s.a) }).map(|(a, b)| format!("{} {}", at(a), at(b))).collect();
    lines.sort();
    let mut texts: Vec<String> = page.texts.iter().map(|t| format!("{} {} {:.1} {:.2} {:?}", t.text, at(t.pos), t.angle % 360.0, t.size, t.align)).collect();
    texts.sort();
    (lines, texts)
}

/// Lines, circles and texts of a DXF drawing as acadrust reads it, block references
/// exploded and their attributes taken as texts, sorted.
fn read_by_acadrust(dxf: &str) -> Vec<String> {
    use acadrust::EntityType;
    let doc = acadrust::DxfReader::from_reader(std::io::Cursor::new(dxf.as_bytes().to_vec())).unwrap().read().unwrap();
    let xy = |v: acadrust::Vector3| format!("{:.2} {:.2}", v.x, v.y).replace("-0.00", "0.00");
    let text = |value: &str, at: acadrust::Vector3, rotation: f64, height: f64| format!("text {value} {} {} {height:.2}", xy(at), (rotation.to_degrees().round() as i64).rem_euclid(360));
    let mut entities: Vec<EntityType> = Vec::new();
    let mut out = Vec::new();
    for e in doc.model_space_entities() {
        if let EntityType::Insert(i) = e {
            entities.extend(i.explode_from_document(&doc));
            out.extend(i.attributes.iter().map(|a| text(&a.value, a.alignment_point, a.rotation, a.height)));
        } else {
            entities.push(e.clone());
        }
    }
    for e in &entities {
        match e {
            EntityType::Line(l) => {
                let (a, b) = (xy(l.start), xy(l.end));
                out.push(if a < b { format!("line {a} {b}") } else { format!("line {b} {a}") });
            }
            EntityType::Circle(c) => out.push(format!("circle {} {:.2}", xy(c.center), c.radius)),
            EntityType::Ellipse(c) => out.push(format!("circle {} {:.2}", xy(c.center), c.major_axis.length())),
            EntityType::Text(t) => out.push(text(&t.value, t.alignment_point.unwrap_or(t.insertion_point), t.rotation, t.height)),
            _ => {}
        }
    }
    out.sort();
    out
}

#[test]
fn symbols_as_blocks_with_attributes() {
    let prj = three_times("no");
    let dxf = pages_dxf(&prj, &[0]);
    let p = pairs(&dxf);
    assert_eq!(p.last(), Some(&(0, "EOF")));
    // One block for the symbol, its graphics in its own coordinates, its texts defined
    // as attributes.
    let blocks = entities(section(&p, "BLOCKS"));
    let names: Vec<&str> = blocks.iter().filter(|e| e.0 == "BLOCK").filter_map(|e| get(&e.1, 2)).collect();
    assert_eq!(names, ["$MODEL_SPACE", "$PAPER_SPACE", "OEC_NO"]);
    assert!(blocks.iter().any(|e| e.0 == "LINE" && get(&e.1, 8) == Some("OEC_LINES")));
    let tags: Vec<&str> = blocks.iter().filter(|e| e.0 == "ATTDEF").filter_map(|e| get(&e.1, 2)).collect();
    assert_eq!(tags, ["PIN1", "PIN2", "TAG"]);
    // A reference per placement on the layer of the graphics, turned and mirrored like it.
    let h = crate::frame::of_page(&prj, 0).size().1;
    let ents = entities(section(&p, "ENTITIES"));
    let inserts: Vec<&Vec<(i32, &str)>> = ents.iter().filter(|e| e.0 == "INSERT").map(|e| &e.1).collect();
    assert_eq!(inserts.len(), 3);
    for (e, (x, angle, mirrored)) in inserts.iter().zip([("100.000", None, None), ("160.000", Some("270.000"), None), ("220.000", None, Some("-1.0"))]) {
        assert_eq!((get(e, 2), get(e, 8), get(e, 66)), (Some("OEC_NO"), Some("OEC_LINES"), Some("1")));
        assert_eq!((get(e, 10), get(e, 20)), (Some(x), Some(format!("{:.3}", h - 100.0).as_str())));
        assert_eq!((get(e, 50), get(e, 41)), (angle, mirrored));
    }
    // The tags and connection point designations are attributes, not texts.
    let attribs: Vec<(&str, &str)> = ents.iter().filter(|e| e.0 == "ATTRIB").map(|e| (get(&e.1, 2).unwrap(), get(&e.1, 1).unwrap())).collect();
    assert_eq!(attribs.iter().filter(|a| a.0 == "TAG").map(|a| a.1).collect::<Vec<_>>(), ["-K1", "-K2", "-K3"]);
    assert_eq!(attribs.iter().filter(|a| **a == ("PIN1", "13") || **a == ("PIN2", "14")).count(), 6);
    let count = |kind: &str| ents.iter().filter(|e| e.0 == kind).count();
    assert_eq!(count("SEQEND"), count("POLYLINE") + 3);
    assert!(!ents.iter().any(|e| e.0 == "TEXT" && get(&e.1, 1).is_some_and(|t| ["-K1", "13", "14"].contains(&t))));
    // Read back, the drawing is the same as with the symbols exploded.
    let flat = exploded(&prj, &[0]);
    assert_eq!(read_back(&dxf), read_back(&flat));
    assert_eq!(read_by_acadrust(&dxf), read_by_acadrust(&flat));
}

#[test]
fn texts_of_a_turned_symbol_read_as_on_the_page() {
    // The letters of a motor stay upright: the turned one has a block of its own with
    // them turned back, the mirrored one with them written backwards.
    let prj = three_times("motor3");
    let dxf = pages_dxf(&prj, &[0]);
    let p = pairs(&dxf);
    let blocks = entities(section(&p, "BLOCKS"));
    let names: Vec<&str> = blocks.iter().filter(|e| e.0 == "BLOCK").filter_map(|e| get(&e.1, 2)).skip(2).collect();
    assert_eq!(names, ["OEC_MOTOR3", "OEC_MOTOR3_2", "OEC_MOTOR3_3"]);
    let letters: Vec<(Option<&str>, Option<&str>)> = blocks.iter().filter(|e| e.0 == "TEXT" && get(&e.1, 1) == Some("M")).map(|e| (get(&e.1, 50), get(&e.1, 71))).collect();
    assert_eq!(letters, [(None, None), (Some("90.000"), None), (None, Some("2"))]);
    let inserts: Vec<Option<&str>> = entities(section(&p, "ENTITIES")).iter().filter(|e| e.0 == "INSERT").map(|e| get(&e.1, 2)).collect();
    assert_eq!(inserts, [Some("OEC_MOTOR3"), Some("OEC_MOTOR3_2"), Some("OEC_MOTOR3_3")]);
    // Upright and turned, as with the symbols exploded (exploding a block reference,
    // acadrust does not mirror the texts back).
    let mut two = prj.clone();
    two.pages[0].symbols.truncate(2);
    assert_eq!(read_by_acadrust(&pages_dxf(&two, &[0])), read_by_acadrust(&exploded(&two, &[0])));
}

#[test]
fn block_names_are_valid_in_r12_and_unique() {
    let block = |name: &str| BlockDef { name: name.into(), key: String::new(), content: String::new(), attdefs: String::new(), tags: Vec::new() };
    assert_eq!(block_name("user:Relay coil@1.5", &[]), "OEC_USER_RELAY_COIL_1_5");
    assert_eq!(block_name("a.b", &[block("OEC_A_B")]), "OEC_A_B_2");
    assert!(block_name(&"x".repeat(80), &[block(&"OEC_".chars().chain(std::iter::repeat_n('X', 22)).collect::<String>())]).len() <= 31);
    assert_eq!(attribute_tag("function.part_number"), "PART_NUMBER");
    assert_eq!(attribute_tag("plc.address[2]"), "PLC_ADDRESS_2_");
}

#[test]
fn exploded_symbols_have_no_blocks() {
    let dxf = exploded(&three_times("no"), &[0]);
    assert!(!dxf.contains("\nBLOCKS\n") && !dxf.contains("\nINSERT\n") && !dxf.contains("\nATTRIB\n"));
    assert!(pairs(&dxf).contains(&(1, "-K2")));
}
