//! Copper bars placed in their enclosure (`crate::manufacturing::bars` makes them): the
//! profile swept along the straight segments and the bends as a solid, and the checks of
//! the place: collisions with the items and the other bars, the distances of the
//! collision classes (the bars are of class `busbar`), the ventilation clearances and the
//! service space of the devices.

use super::checks::{box_gap, class_title, clearances, device_kinds, item_class, item_name, service_zone, ventilation_zones, CheckKind, Clearances};
use super::{face_frame, face_point, item_box, item_surface, part_by_number, Enclosure, ItemKind, PanelItem};
use crate::issue::Severity;
use crate::model::manufacturing::{BarPlace, BarRules, Bend, CopperBar};
use crate::model::panel::Face;
use crate::model::Project;
use crate::parts::vec3::{add, cross, dot, norm, scale, sub, surfaces_intersect, Tri, V3};
use openecraft_i18n::tr_fmt;

impl Default for BarPlace {
    fn default() -> Self {
        BarPlace { face: Face::Plate, at: [0.0; 3], along: [1.0, 0.0, 0.0], across: [0.0, -1.0, 0.0], pitch: [0.0; 3] }
    }
}

/// Collision class of the copper bars.
pub const CLASS: &str = "busbar";

/// Largest turn between two cross-sections of a bend, degrees.
const STEP: f32 = 15.0;

/// Thickness in the bending plane and inner radius of a bend (the rules' radius where
/// the bend has none).
pub fn bend_shape(bar: &CopperBar, b: &Bend, rules: &BarRules) -> (f32, f32) {
    let s = if b.edgewise { bar.width } else { bar.thickness };
    let r = if b.radius > 0.0 { b.radius } else { rules.radius * s };
    (s, r)
}

/// Setback of a bend: from the virtual sharp to the end of the straight stretch, for
/// inner radius `r`, thickness in the bending plane `s` and angle `deg`.
pub fn setback(r: f32, s: f32, deg: f32) -> f32 {
    (r + s) * (deg.abs().min(179.0).to_radians() / 2.0).tan()
}

/// A cross-section of a bar: its centre and its directions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub at: V3,
    pub along: V3,
    pub across: V3,
    /// The side flat-wise bends of a positive angle turn to.
    pub up: V3,
}

impl Section {
    /// The corners of the section, around it.
    pub fn corners(&self, width: f32, thickness: f32) -> [V3; 4] {
        let (a, u) = (scale(self.across, width / 2.0), scale(self.up, thickness / 2.0));
        [add(add(self.at, a), u), add(sub(self.at, a), u), sub(sub(self.at, a), u), sub(add(self.at, a), u)]
    }
}

/// The cross-sections of a bar from its start, one list per straight stretch and per
/// bend (in steps of at most 15°), in its own coordinates: the start at 0, the first
/// segment along x, across along y and positive flat-wise bends turning towards z.
pub fn sections(bar: &CopperBar, rules: &BarRules) -> Vec<Vec<Section>> {
    let n = bar.bends.len().min(bar.segments.len().saturating_sub(1));
    let shapes: Vec<(f32, f32)> = bar.bends[..n].iter().map(|b| bend_shape(bar, b, rules)).collect();
    let back = |i: usize| if i < n { setback(shapes[i].1, shapes[i].0, bar.bends[i].angle) } else { 0.0 };
    let mut s = Section { at: [0.0; 3], along: [1.0, 0.0, 0.0], across: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };
    let mut out = Vec::new();
    for (i, len) in bar.segments.iter().enumerate() {
        let straight = (len - if i > 0 { back(i - 1) } else { 0.0 } - back(i)).max(0.0);
        let end = Section { at: add(s.at, scale(s.along, straight)), ..s };
        out.push(vec![s, end]);
        s = end;
        let Some(b) = bar.bends.get(i).filter(|b| i < n && b.angle != 0.0) else { continue };
        let (thick, r) = shapes[i];
        let (sign, theta) = (b.angle.signum(), b.angle.abs().min(179.0).to_radians() * b.angle.signum());
        let side = if b.edgewise { s.across } else { s.up };
        // The centre line turns about the bend's centre, at the inner radius and half the
        // thickness in the bending plane.
        let radius = r + thick / 2.0;
        let centre = add(s.at, scale(side, sign * radius));
        let steps = (b.angle.abs() / STEP).ceil().max(1.0) as usize;
        let start = s;
        let bend: Vec<Section> = (0..=steps)
            .map(|k| {
                let (sin, cos) = (theta * k as f32 / steps as f32).sin_cos();
                let along = add(scale(start.along, cos), scale(side, sin));
                let turned = sub(scale(side, cos), scale(start.along, sin));
                let at = sub(centre, scale(turned, sign * radius));
                if b.edgewise {
                    Section { at, along, across: turned, up: start.up }
                } else {
                    Section { at, along, across: start.across, up: turned }
                }
            })
            .collect();
        s = *bend.last().unwrap_or(&start);
        out.push(bend);
    }
    out
}

/// The bar's start, its directions along, across and up and the offset of each further
/// bar of the count, in enclosure coordinates.
fn frame(e: &Enclosure, pl: &BarPlace) -> (V3, [V3; 3], V3) {
    let [_, u, w, n] = face_frame(e, pl.face);
    let dir = |v: [f32; 3]| [0, 1, 2].map(|k| v[0] * u[k] + v[1] * w[k] + v[2] * n[k]);
    let along = norm(dir(pl.along));
    let a = dir(pl.across);
    let across = norm(sub(a, scale(along, dot(a, along))));
    // Enclosure coordinates are left-handed (y down): up is along × across of a
    // right-handed space.
    let up = cross(across, along);
    (face_point(e, pl.face, pl.at), [along, across, up], dir(pl.pitch))
}

/// The stretches and bends of each bar of the count ([`sections`]) at their place, in
/// enclosure coordinates; none for a bar without a place.
pub fn placed(e: &Enclosure, bar: &CopperBar, rules: &BarRules) -> Vec<Vec<Vec<Section>>> {
    let Some(pl) = &bar.place else { return Vec::new() };
    let (o, [x, y, z], pitch) = frame(e, pl);
    let to = |v: V3| add(add(scale(x, v[0]), scale(y, v[1])), scale(z, v[2]));
    let local = sections(bar, rules);
    (0..bar.count.max(1))
        .map(|k| {
            let start = add(o, scale(pitch, k as f32));
            local.iter().map(|piece| piece.iter().map(|s| Section { at: add(start, to(s.at)), along: to(s.along), across: to(s.across), up: to(s.up) }).collect()).collect()
        })
        .collect()
}

/// The surface of one bar ([`placed`]: its stretches and bends), wound like a placed
/// model (`super::place_mesh`): inside out in enclosure coordinates.
fn bar_surface(pieces: &[Vec<Section>], width: f32, thickness: f32) -> Vec<Tri> {
    let mut out = Vec::new();
    // Each triangle faces away from the middle of its section (`out`), then turned.
    let mut quad = |q: [V3; 4], out_dir: V3| {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            out.push(if dot(n, out_dir) > 0.0 { [t[0], t[2], t[1]] } else { t });
        }
    };
    for piece in pieces {
        for w in piece.windows(2) {
            let (a, b) = (w[0].corners(width, thickness), w[1].corners(width, thickness));
            for i in 0..4 {
                let j = (i + 1) % 4;
                let mid = scale(add(add(a[i], a[j]), add(b[i], b[j])), 0.25);
                let centre = scale(add(w[0].at, w[1].at), 0.5);
                quad([a[i], a[j], b[j], b[i]], sub(mid, centre));
            }
        }
    }
    if let (Some(first), Some(last)) = (pieces.first().and_then(|p| p.first()), pieces.last().and_then(|p| p.last())) {
        quad(first.corners(width, thickness), scale(first.along, -1.0));
        quad(last.corners(width, thickness), last.along);
    }
    out
}

/// The solid of a placed bar, all bars of its count, wound like a placed model.
pub fn mesh(e: &Enclosure, bar: &CopperBar, rules: &BarRules) -> Vec<Tri> {
    placed(e, bar, rules).iter().flat_map(|pieces| bar_surface(pieces, bar.width, bar.thickness)).collect()
}

/// Length at each end of a bar where it is joined to a terminal or another bar: twice
/// the distance of its end holes from the end.
pub fn joint_length(bar: &CopperBar, rules: &BarRules) -> f32 {
    2.0 * rules.end_distance * bar.width
}

/// The bars of the count without their joints at both ends ([`joint_length`]): what
/// must keep clear of everything else.
fn checked(e: &Enclosure, bar: &CopperBar, rules: &BarRules) -> Vec<Vec<Vec<Section>>> {
    let cut = joint_length(bar, rules);
    let trim = |piece: &mut Vec<Section>, from_end: bool| {
        let (a, b) = if from_end { (piece.len() - 1, piece.len() - 2) } else { (0, 1) };
        let (s, t) = (piece[a], piece[b]);
        let d = sub(t.at, s.at);
        let len = dot(d, d).sqrt();
        if len <= cut {
            return false;
        }
        piece[a].at = add(s.at, scale(d, cut / len));
        true
    };
    placed(e, bar, rules)
        .into_iter()
        .map(|mut pieces| {
            let keep_first = pieces.first_mut().is_some_and(|p| trim(p, false));
            if !keep_first && !pieces.is_empty() {
                pieces.remove(0);
            }
            let keep_last = pieces.last_mut().is_some_and(|p| trim(p, true));
            if !keep_last && !pieces.is_empty() {
                pieces.pop();
            }
            pieces
        })
        .collect()
}

/// Boxes between the neighbouring cross-sections of a bar, in enclosure coordinates.
fn boxes(pieces: &[Vec<Section>], width: f32, thickness: f32) -> Vec<(V3, V3)> {
    pieces
        .iter()
        .flat_map(|piece| piece.windows(2))
        .map(|w| {
            let pts: Vec<V3> = w.iter().flat_map(|s| s.corners(width, thickness)).collect();
            let lo = [0, 1, 2].map(|k| pts.iter().fold(f32::INFINITY, |m, q| m.min(q[k])));
            let hi = [0, 1, 2].map(|k| pts.iter().fold(f32::NEG_INFINITY, |m, q| m.max(q[k])));
            (lo, hi)
        })
        .collect()
}

fn overlap(a: &(V3, V3), b: &(V3, V3)) -> bool {
    let eps = 0.01;
    (0..3).all(|k| a.0[k] < b.1[k] - eps && b.0[k] < a.1[k] - eps)
}

/// A placed bar of an enclosure as the checks see it: without its joints.
struct Checked<'a> {
    bar: &'a CopperBar,
    boxes: Vec<(V3, V3)>,
    surface: Vec<Tri>,
}

/// The checks of the copper bars placed in an enclosure: collisions with the items
/// (without cutouts) and with the other bars, the distances of their collision class to
/// the items and to each other, and the ventilation clearances and the service space of
/// the devices. The joints at the ends of a bar ([`joint_length`]) are left out; the
/// equal bars of a count are not checked against each other.
pub fn check(prj: &Project, e: &Enclosure, push: &mut impl FnMut(CheckKind, Severity, Vec<u64>, String)) {
    let rules = &prj.layout.manufacturing.bar_rules;
    let bars: Vec<Checked> = prj
        .layout
        .manufacturing
        .bars
        .iter()
        .filter(|b| b.enclosure == e.name && b.place.is_some())
        .map(|bar| {
            let pieces: Vec<Vec<Section>> = checked(e, bar, rules).into_iter().flatten().collect();
            Checked { bar, boxes: boxes(&pieces, bar.width, bar.thickness), surface: bar_surface(&pieces, bar.width, bar.thickness) }
        })
        .collect();
    if bars.is_empty() {
        return;
    }
    let kinds = device_kinds(prj);
    for c in &bars {
        for it in e.items.iter().filter(|i| i.kind != ItemKind::Cutout) {
            item_checks(prj, e, c, it, &item_class(prj, &kinds, it), push);
        }
    }
    let checks = &prj.layout.checks;
    for (i, a) in bars.iter().enumerate() {
        for b in &bars[i + 1..] {
            let names = (a.bar.name.as_str(), b.bar.name.as_str());
            let rule = checks.rule(CLASS, CLASS);
            if !rule.is_some_and(|r| r.ignore) && a.boxes.iter().any(|x| b.boxes.iter().any(|y| overlap(x, y))) {
                push(CheckKind::Collision, Severity::Warning, vec![a.bar.id, b.bar.id], tr_fmt!("{}: copper bar {} collides with copper bar {}", e.name, names.0, names.1));
                continue;
            }
            if let Some(r) = rule.filter(|r| !r.ignore && r.distance > 0.0) {
                distance(e, (a.bar.id, names.0, CLASS), (b.bar.id, names.1, CLASS), gap(&a.boxes, &b.boxes), r.distance, push);
            }
        }
    }
}

/// Smallest gap between two sets of boxes.
fn gap(a: &[(V3, V3)], b: &[(V3, V3)]) -> f32 {
    a.iter().flat_map(|x| b.iter().map(move |y| box_gap(x, y))).fold(f32::INFINITY, f32::min)
}

/// A distance of two collision classes that is too short.
fn distance(e: &Enclosure, a: (u64, &str, &str), b: (u64, &str, &str), gap: f32, min: f32, push: &mut impl FnMut(CheckKind, Severity, Vec<u64>, String)) {
    if gap < min - 0.01 {
        let (ca, cb) = (class_title(a.2), class_title(b.2));
        let mm = |v: f32| format!("{v:.0}");
        push(CheckKind::ClassDistance, Severity::Warning, vec![a.0, b.0], tr_fmt!("{}: {} ({}) and {} ({}) are {} mm apart, at least {} mm required", e.name, a.1, ca, b.1, cb, mm(gap), mm(min)));
    }
}

/// The checks of one bar against one item of its enclosure.
fn item_checks(prj: &Project, e: &Enclosure, c: &Checked, it: &PanelItem, class: &str, push: &mut impl FnMut(CheckKind, Severity, Vec<u64>, String)) {
    let name = item_name(e, it.id);
    let rule = prj.layout.checks.rule(CLASS, class);
    let b = item_box(e, it);
    let hit = c.boxes.iter().any(|x| overlap(x, &b));
    let modelled = it.kind == ItemKind::Device && prj.parts.iter().any(|p| p.number == it.part && p.model_3d.is_some());
    if hit && !rule.is_some_and(|r| r.ignore) && (!modelled || surfaces_intersect(&c.surface, &item_surface(e, it, &prj.parts))) {
        push(CheckKind::Collision, Severity::Warning, vec![c.bar.id, it.id], tr_fmt!("{}: copper bar {} collides with {}", e.name, c.bar.name, name));
        return;
    }
    if let Some(r) = rule.filter(|r| !r.ignore && r.distance > 0.0) {
        distance(e, (c.bar.id, &c.bar.name, CLASS), (it.id, &name, class), gap(&c.boxes, &[b]), r.distance, push);
    }
    if !matches!(it.kind, ItemKind::Device | ItemKind::Accessory) {
        return;
    }
    let clear: Clearances = part_by_number(prj, &it.part).map(clearances).unwrap_or_default();
    if ventilation_zones(e, it, &clear).iter().any(|z| c.boxes.iter().any(|x| overlap(x, z))) {
        push(CheckKind::Ventilation, Severity::Warning, vec![it.id, c.bar.id], tr_fmt!("{}: {} is inside the ventilation clearance of {}", e.name, c.bar.name, name));
    }
    if service_zone(&prj.layout.checks, e, it, &clear).is_some_and(|(_, z)| c.boxes.iter().any(|x| overlap(x, &z))) {
        push(CheckKind::Service, Severity::Warning, vec![it.id, c.bar.id], tr_fmt!("{}: {} blocks the service space in front of {}", e.name, c.bar.name, name));
    }
}

#[cfg(test)]
mod tests;
