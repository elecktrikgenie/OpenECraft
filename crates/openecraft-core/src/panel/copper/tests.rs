use super::*;
use crate::model::panel::ClassRule;
use crate::panel::{validate, Finding};

fn bar(id: u64, name: &str, segments: Vec<f32>, bends: Vec<Bend>) -> CopperBar {
    CopperBar { id, enclosure: "+B1".into(), name: name.into(), width: 20.0, thickness: 5.0, count: 1, segments, bends, ..Default::default() }
}

fn up90() -> Vec<Bend> {
    vec![Bend { angle: 90.0, ..Default::default() }]
}

fn close(a: V3, b: V3) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
}

/// Volume of triangles wound like a placed model, after turning y up as the exports do.
fn volume(tris: &[Tri]) -> f32 {
    tris.iter()
        .map(|t| {
            let [a, b, c] = t.map(|q| [q[0], -q[1], q[2]]);
            dot(a, cross(b, c)) / 6.0
        })
        .sum()
}

fn enclosure() -> Enclosure {
    Enclosure { name: "+B1".into(), width: 800.0, height: 1000.0, depth: 400.0, ..Default::default() }
}

#[test]
fn bars_turn_about_their_bends_to_their_outer_dimensions() {
    let rules = BarRules::default();
    // Flat-wise up: inner radius 5 (the thickness), setback 10, centre line at 7.5.
    let s = sections(&bar(1, "L1", vec![100.0, 100.0], up90()), &rules);
    assert_eq!(s.len(), 3);
    assert_eq!(s[1].len(), 7, "90° in steps of 15°");
    assert!(close(s[0][1].at, [90.0, 0.0, 0.0]));
    let end = s[2][1];
    assert!(close(end.at, [97.5, 0.0, 97.5]), "{:?}", end.at);
    assert!(close(end.along, [0.0, 0.0, 1.0]) && close(end.up, [-1.0, 0.0, 0.0]) && close(end.across, [0.0, 1.0, 0.0]));
    // Edgewise to the lower edge with a radius of 20 mm: setback 40, centre line at 30.
    let edge = bar(2, "N", vec![100.0, 100.0], vec![Bend { angle: -90.0, edgewise: true, radius: 20.0 }]);
    let end = *sections(&edge, &rules).last().unwrap().last().unwrap();
    assert!(close(end.at, [90.0, -90.0, 0.0]), "{:?}", end.at);
    assert!(close(end.along, [0.0, -1.0, 0.0]) && close(end.up, [0.0, 0.0, 1.0]));
    // The flat pattern is developed with the same setbacks.
    assert_eq!(crate::manufacturing::bars::bend_allowance(5.0, 5.0, 90.0, 0.0).1, setback(5.0, 5.0, 90.0));
}

#[test]
fn a_placed_bar_is_a_closed_solid_bent_towards_the_door() {
    let (e, rules) = (enclosure(), BarRules::default());
    let mut straight = bar(1, "L1", vec![100.0], Vec::new());
    assert!(mesh(&e, &straight, &rules).is_empty(), "not placed");
    let place = BarPlace { at: [100.0, 200.0, 2.5], ..Default::default() };
    straight.place = Some(place.clone());
    let tris = mesh(&e, &straight, &rules);
    assert_eq!(tris.len(), 12);
    assert!((volume(&tris) - 10_000.0).abs() < 1.0, "{}", volume(&tris));
    // Across upwards on the plate: a bend up turns the bar towards the door.
    let mut l = bar(2, "L2", vec![100.0, 100.0], up90());
    l.place = Some(place);
    let start = face_point(&e, Face::Plate, [100.0, 200.0, 2.5]);
    let end = placed(&e, &l, &rules)[0].last().unwrap().last().unwrap().at;
    assert!(close(end, add(start, [97.5, 0.0, 97.5])), "{end:?}");
    let exact = 100.0 * (180.0 + 7.5 * std::f32::consts::FRAC_PI_2);
    let v = volume(&mesh(&e, &l, &rules));
    assert!(v > 0.99 * exact && v < exact + 1.0, "{v} of {exact}");
    // The bars of a count one pitch apart.
    l.count = 3;
    l.place.as_mut().unwrap().pitch = [0.0, 60.0, 0.0];
    let all = placed(&e, &l, &rules);
    assert_eq!(all.len(), 3);
    assert!(close(all[2][0][0].at, add(start, [0.0, 120.0, 0.0])));
}

fn device(id: u64, tag: &str, x: f32, y: f32, w: f32, h: f32) -> PanelItem {
    PanelItem { id, kind: ItemKind::Device, tag: tag.into(), x, y, w, h, d: 80.0, ..Default::default() }
}

fn findings(prj: &Project, kind: CheckKind) -> Vec<Finding> {
    validate(prj, &prj.layout.enclosures[0]).into_iter().filter(|f| f.kind == kind).collect()
}

#[test]
fn placed_bars_are_checked_against_the_items_and_each_other() {
    let mut prj = Project::default();
    let mut e = enclosure();
    // Crossed by L1, at the joint of L1's end, below L1 needing air above it.
    e.items = vec![device(9001, "-Q1", 300.0, 150.0, 60.0, 100.0), device(9002, "-Q2", 480.0, 170.0, 60.0, 60.0), PanelItem { part: "X.AIR".into(), ..device(9003, "-T1", 380.0, 230.0, 40.0, 40.0) }];
    prj.parts.push(crate::parts::Part { number: "X.AIR".into(), tech_data: "Clearance: 50".into(), ..Default::default() });
    prj.layout.enclosures.push(e);
    let at = |x: f32, y: f32, along: [f32; 3]| Some(BarPlace { at: [x, y, 2.5], along, across: if along[0] != 0.0 { [0.0, -1.0, 0.0] } else { [1.0, 0.0, 0.0] }, ..Default::default() });
    // L1 from x 100 to 500 at y 200; L2 down across it at x 200; L3 not placed.
    let mut l1 = bar(7001, "L1", vec![400.0], Vec::new());
    l1.place = at(100.0, 200.0, [1.0, 0.0, 0.0]);
    let mut l2 = bar(7002, "L2", vec![300.0], Vec::new());
    l2.place = at(200.0, 50.0, [0.0, 1.0, 0.0]);
    // L4 has no segments (a file may hold one).
    let l4 = CopperBar { place: at(300.0, 600.0, [1.0, 0.0, 0.0]), ..bar(7004, "L4", Vec::new(), Vec::new()) };
    prj.layout.manufacturing.bars = vec![l1, l2, bar(7003, "L3", vec![300.0], Vec::new()), l4];
    let hits: Vec<(Vec<u64>, String)> = findings(&prj, CheckKind::Collision).into_iter().map(|f| (f.items, f.message)).collect();
    assert_eq!(hits, [(vec![7001, 9001], "+B1: copper bar L1 collides with -Q1".to_string()), (vec![7001, 7002], "+B1: copper bar L1 collides with copper bar L2".to_string())]);
    let air: Vec<Vec<u64>> = findings(&prj, CheckKind::Ventilation).into_iter().map(|f| f.items).collect();
    assert_eq!(air, [vec![9003, 7001]]);
    // A class rule that lets bars and devices overlap; distances between the bars.
    prj.layout.manufacturing.bars[1].place = at(200.0, 220.0, [0.0, 1.0, 0.0]);
    prj.layout.checks.classes = vec![ClassRule { a: CLASS.into(), b: "control".into(), ignore: true, distance: 0.0 }, ClassRule::distance(CLASS, CLASS, 100.0)];
    assert!(findings(&prj, CheckKind::Collision).is_empty());
    let apart: Vec<String> = findings(&prj, CheckKind::ClassDistance).into_iter().map(|f| f.message).collect();
    assert_eq!(apart, ["+B1: L1 (Busbar system) and L2 (Busbar system) are 50 mm apart, at least 100 mm required"]);
}
