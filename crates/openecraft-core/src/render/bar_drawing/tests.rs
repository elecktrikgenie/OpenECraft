use super::*;
use crate::analysis::Analysis;
use crate::manufacturing::bars::{BarHole, Bend};
use crate::model::{PageKind, ReportKind};

/// Records the texts drawn.
#[derive(Default)]
struct Sheet(Vec<String>);

impl Draw for Sheet {
    fn line(&mut self, _: P, _: P, _: f32, _: Ink, _: bool) {}
    fn poly(&mut self, _: &[P], _: bool, _: f32, _: Ink, _: bool) {}
    fn circle(&mut self, _: P, _: f32, _: f32, _: Ink, _: bool) {}
    fn text(&mut self, _: P, text: &str, _: f32, _: Anchor, _: VAnchor, _: Ink) {
        self.0.push(text.into());
    }
}

#[test]
fn copper_bars_are_listed_and_drawn_flat_and_bent() {
    let mut prj = crate::sample::demo_project();
    let e = prj.layout.enclosures[0].name.clone();
    // A joggle of 100 × 10 with a joint of 2 × 2 holes and a slot, and a bar bent edgewise.
    let hole = |segment, at, across| BarHole { segment, at, diameter: 13.5, across, ..Default::default() };
    let joggle = CopperBar {
        id: 1,
        enclosure: e.clone(),
        name: "L1".into(),
        width: 100.0,
        thickness: 10.0,
        count: 3,
        segments: vec![300.0, 80.0, 400.0],
        bends: vec![Bend { angle: 90.0, ..Default::default() }, Bend { angle: -90.0, ..Default::default() }],
        holes: vec![hole(0, 40.0, -25.0), hole(0, 40.0, 25.0), hole(0, 90.0, -25.0), hole(0, 90.0, 25.0), BarHole { segment: 2, at: 200.0, diameter: 11.0, slot: 30.0, ..Default::default() }],
        ..Default::default()
    };
    let edge = CopperBar { id: 2, enclosure: e.clone(), name: "N".into(), width: 50.0, thickness: 10.0, count: 1, segments: vec![200.0, 250.0], bends: vec![Bend { angle: 90.0, edgewise: true, radius: 50.0 }], ..Default::default() };
    let flat = joggle.flat(&prj.layout.manufacturing.bar_rules);
    let (length, first_bend) = (num(flat.length), num(flat.bends[0].at));
    prj.layout.manufacturing.bars = vec![joggle, edge];
    let page = crate::sample::add_page(&mut prj, "90", "Copper bars", PageKind::Report(ReportKind::CopperBars.into()));
    let an = Analysis::with_builtin(&prj);
    // The list: a row per bar.
    let t = an.report(&prj, ReportKind::CopperBars).unwrap();
    assert_eq!(t.rows.len(), 2);
    assert_eq!(t.rows[0][..8], ["L1", e.as_str(), "100 x 10", "3", length.as_str(), "2", "4", "1"]);
    assert!(t.rows[0][8].is_empty(), "{:?}", t.rows[0]);
    // The drawing: both bars on the page with their profile, bends, holes and slots and
    // the dimensions from the start of the bar and from its lower edge.
    let idx = crate::index::Index::build(&prj);
    let mut s = Sheet::default();
    crate::render::draw_page(&mut s, &prj, &idx, &an, page, &crate::render::Opts::default());
    let has = |x: &str| s.0.iter().any(|t| t == x);
    let text = s.0.join("\n");
    assert!(has(&format!("L1 ({e}): Cu 100 x 10 mm, 3 pieces, developed length {length} mm")), "{text}");
    assert!(text.contains("B1: 90° up, R 10 mm, at ") && text.contains("B2: 90° down, R 10 mm, at "), "{text}");
    assert!(text.contains("B1: 90° edgewise to the upper edge, R 50 mm, at "), "{text}");
    assert!(has("Bending order: B1, B2"), "{text}");
    assert!(has("Ø13.5") && has("11 x 30"), "{text}");
    assert!(["0", "40", "90", "25", "75", "100", &length, &first_bend].iter().all(|v| has(v)), "{text}");
    // The bent shape with the outer length of each segment.
    assert!(["300", "80", "400"].iter().all(|v| has(v)), "{text}");
}

/// Records the polygons drawn.
#[derive(Default)]
struct Polys(Vec<(Vec<P>, Ink, bool)>);

impl Draw for Polys {
    fn line(&mut self, _: P, _: P, _: f32, _: Ink, _: bool) {}
    fn poly(&mut self, pts: &[P], _: bool, _: f32, ink: Ink, fill: bool) {
        self.0.push((pts.to_vec(), ink, fill));
    }
    fn circle(&mut self, _: P, _: f32, _: f32, _: Ink, _: bool) {}
    fn text(&mut self, _: P, _: &str, _: f32, _: Anchor, _: VAnchor, _: Ink) {}
}

#[test]
fn placed_bars_are_drawn_on_the_mounting_layout_of_their_face() {
    let mut prj = crate::sample::demo_project();
    let e = prj.layout.enclosures[0].name.clone();
    let place = crate::manufacturing::BarPlace { at: [100.0, 200.0, 2.5], ..Default::default() };
    prj.layout.manufacturing.bars = vec![CopperBar { id: 987_654, enclosure: e, name: "L1".into(), width: 20.0, thickness: 5.0, count: 1, segments: vec![400.0], place: Some(place), ..Default::default() }];
    let draw = |face: Face| {
        let mut d = Polys::default();
        let problems = BTreeSet::from([987_654]);
        crate::render::draw_enclosure(&mut d, &prj.layout.enclosures[0], face, false, p(0.0, 0.0), 1.0, &BTreeSet::new(), &problems, &prj);
        d.0
    };
    let polys = draw(Face::Plate);
    // Filled, its four edges and both ends, marked as a problem.
    let marked: Vec<&Vec<P>> = polys.iter().filter(|(_, ink, fill)| *ink == Ink::Error && !fill).map(|(pts, _, _)| pts).collect();
    assert_eq!(marked.len(), 6);
    let span = |pts: &Vec<P>| pts.iter().map(|q| q.x).fold(f32::MIN, f32::max) - pts.iter().map(|q| q.x).fold(f32::MAX, f32::min);
    assert_eq!(marked.iter().filter(|pts| (span(pts) - 400.0).abs() < 0.01).count(), 4);
    assert!(polys.iter().any(|(_, ink, fill)| *ink == Ink::Fill && *fill));
    assert!(!draw(Face::Door).iter().any(|(_, ink, _)| *ink == Ink::Error));
}
