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
        BarPlace { face: Face::Plate, at: [0.0; 3], along: [1.0, 0.0, 0.0], across: [0.0, -1.0, 0.0], pitch: [0.0; 3], start_joint: String::new(), end_joint: String::new() }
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

/// The direction across a bar on a face (face coordinates) for which a bend up, a
/// flat-wise bend of a positive angle, turns the bar into the enclosure: upwards for a
/// bar along x on the plate, across x for one along y.
pub fn default_across(e: &Enclosure, face: Face, along: [f32; 3]) -> [f32; 3] {
    let [_, u, w, n] = face_frame(e, face);
    let along = norm([0, 1, 2].map(|k| along[0] * u[k] + along[1] * w[k] + along[2] * n[k]));
    // Up is across × along (see `frame`): n for across = along × n.
    let a = cross(along, n);
    if dot(a, a) < 1e-6 {
        return [0.0, -1.0, 0.0];
    }
    [dot(a, u), dot(a, w), dot(a, n)].map(|c| if c.abs() < 1e-6 { 0.0 } else { c })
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

/// Distance of the centre of the end holes from the ends of a bar.
pub fn end_hole_distance(bar: &CopperBar, rules: &BarRules) -> f32 {
    rules.end_distance.clamp(0.5, 2.0) * bar.width
}

/// How far the joint at the start (`end` 0) or the end (1) of a bar reaches along it: to
/// the far edge of its end holes and of the holes of that end's segment within three
/// widths of the end, at least the bar's width (a joint without holes, clamped).
pub fn joint_length(bar: &CopperBar, rules: &BarRules, end: usize) -> f32 {
    let mut reach = bar.width;
    if bar.end_holes > 0.0 {
        reach = reach.max(end_hole_distance(bar, rules) + bar.end_holes / 2.0);
    }
    let Some(last) = bar.segments.len().checked_sub(1) else { return reach };
    let segment = if end == 0 { 0 } else { last };
    for h in bar.holes.iter().filter(|h| h.segment == segment) {
        let half = h.slot.max(h.diameter) / 2.0;
        let from_end = if end == 0 { h.at } else { bar.segments[last] - h.at };
        if from_end - half <= 3.0 * bar.width {
            reach = reach.max(from_end + half);
        }
    }
    reach
}

/// The cross-sections of one bar from its start to its end ([`placed`]: its stretches
/// and bends in a row).
fn chain(pieces: &[Vec<Section>]) -> Vec<Section> {
    let mut v: Vec<Section> = Vec::new();
    for s in pieces.iter().flatten() {
        if v.last().is_none_or(|l| l.at != s.at) {
            v.push(*s);
        }
    }
    v
}

/// The cross-sections of a bar without `cut` mm of its centre line at its start (on
/// into its bends where the joint is longer than the first stretch).
fn trim_start(chain: &[Section], cut: f32) -> Vec<Section> {
    if cut <= 0.0 {
        return chain.to_vec();
    }
    let mut left = cut;
    for (i, w) in chain.windows(2).enumerate() {
        let d = sub(w[1].at, w[0].at);
        let len = dot(d, d).sqrt();
        if left < len {
            let first = Section { at: add(w[0].at, scale(d, left / len)), ..w[0] };
            return std::iter::once(first).chain(chain[i + 1..].iter().copied()).collect();
        }
        left -= len;
    }
    Vec::new()
}

/// The cross-sections of a bar without `cut[0]` mm at its start and `cut[1]` mm at its
/// end.
fn trim(chain: &[Section], cut: [f32; 2]) -> Vec<Section> {
    let mut v = trim_start(chain, cut[0]);
    v.reverse();
    let mut v = trim_start(&v, cut[1]);
    v.reverse();
    v
}

/// Boxes between the neighbouring cross-sections of a bar, in enclosure coordinates.
fn boxes(chain: &[Section], width: f32, thickness: f32) -> Vec<(V3, V3)> {
    chain
        .windows(2)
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

/// A placed bar of an enclosure as the checks see it.
struct Checked<'a> {
    bar: &'a CopperBar,
    /// Each bar of the count from its start to its end.
    chains: Vec<Vec<Section>>,
    /// What the start and the end are joined to (a device tag or a bar's name; empty:
    /// nothing) and how far the joints reach.
    joints: [&'a str; 2],
    reach: [f32; 2],
}

impl Checked<'_> {
    fn joined(&self, name: &str) -> bool {
        !name.is_empty() && self.joints.contains(&name)
    }

    /// The bars of the count as seen by `name`: without the joints of the ends joined to it.
    fn seen_by(&self, name: &str) -> Vec<Vec<Section>> {
        let cut = [0, 1].map(|k| if !name.is_empty() && self.joints[k] == name { self.reach[k] } else { 0.0 });
        self.chains.iter().map(|c| trim(c, cut)).filter(|c| c.len() > 1).collect()
    }

    fn boxes(&self, name: &str) -> Vec<(V3, V3)> {
        self.seen_by(name).iter().flat_map(|c| boxes(c, self.bar.width, self.bar.thickness)).collect()
    }

    fn surface(&self, name: &str) -> Vec<Tri> {
        self.seen_by(name).iter().flat_map(|c| bar_surface(std::slice::from_ref(c), self.bar.width, self.bar.thickness)).collect()
    }
}

/// The checks of the copper bars placed in an enclosure: collisions with the items
/// (without cutouts) and with the other bars, the distances of their collision class to
/// the items and to each other, and the ventilation clearances and the service space of
/// the devices. An end joined to a device or a bar ([`BarPlace::start_joint`],
/// [`BarPlace::end_joint`]) is not checked against it over its joint
/// ([`joint_length`]), nor is the bar checked against the clearances and the class
/// distances of what it is joined to; the equal bars of a count are not checked against
/// each other.
pub fn check(prj: &Project, e: &Enclosure, push: &mut impl FnMut(CheckKind, Severity, Vec<u64>, String)) {
    let rules = &prj.layout.manufacturing.bar_rules;
    let bars: Vec<Checked> = prj
        .layout
        .manufacturing
        .bars
        .iter()
        .filter_map(|bar| {
            let pl = bar.place.as_ref().filter(|_| bar.enclosure == e.name)?;
            let chains = placed(e, bar, rules).iter().map(|p| chain(p)).collect();
            Some(Checked { bar, chains, joints: [pl.start_joint.trim(), pl.end_joint.trim()], reach: [0, 1].map(|k| joint_length(bar, rules, k)) })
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
    let rule = prj.layout.checks.rule(CLASS, CLASS);
    for (i, a) in bars.iter().enumerate() {
        for b in &bars[i + 1..] {
            let names = (a.bar.name.as_str(), b.bar.name.as_str());
            let (ba, bb) = (a.boxes(names.1), b.boxes(names.0));
            if !rule.is_some_and(|r| r.ignore) && ba.iter().any(|x| bb.iter().any(|y| overlap(x, y))) {
                push(CheckKind::Collision, Severity::Warning, vec![a.bar.id, b.bar.id], tr_fmt!("{}: copper bar {} collides with copper bar {}", e.name, names.0, names.1));
                continue;
            }
            if let Some(r) = rule.filter(|r| !r.ignore && r.distance > 0.0 && !a.joined(names.1) && !b.joined(names.0)) {
                distance(e, (a.bar.id, names.0, CLASS), (b.bar.id, names.1, CLASS), gap(&ba, &bb), r.distance, push);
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
    let seen = c.boxes(it.tag.trim());
    let hit = seen.iter().any(|x| overlap(x, &b));
    let modelled = it.kind == ItemKind::Device && prj.parts.iter().any(|p| p.number == it.part && p.model_3d.is_some());
    if hit && !rule.is_some_and(|r| r.ignore) && (!modelled || surfaces_intersect(&c.surface(it.tag.trim()), &item_surface(e, it, &prj.parts))) {
        push(CheckKind::Collision, Severity::Warning, vec![c.bar.id, it.id], tr_fmt!("{}: copper bar {} collides with {}", e.name, c.bar.name, name));
        return;
    }
    // Joined to it, the bar is as close as its joint.
    if let Some(r) = rule.filter(|r| !r.ignore && r.distance > 0.0 && !c.joined(it.tag.trim())) {
        distance(e, (c.bar.id, &c.bar.name, CLASS), (it.id, &name, class), gap(&seen, &[b]), r.distance, push);
    }
    // The bar joined to a device runs through its clearances to reach it.
    if !matches!(it.kind, ItemKind::Device | ItemKind::Accessory) || c.joined(it.tag.trim()) {
        return;
    }
    let clear: Clearances = part_by_number(prj, &it.part).map(clearances).unwrap_or_default();
    if ventilation_zones(e, it, &clear).iter().any(|z| seen.iter().any(|x| overlap(x, z))) {
        push(CheckKind::Ventilation, Severity::Warning, vec![it.id, c.bar.id], tr_fmt!("{}: {} is inside the ventilation clearance of {}", e.name, c.bar.name, name));
    }
    if service_zone(&prj.layout.checks, e, it, &clear).is_some_and(|(_, z)| seen.iter().any(|x| overlap(x, &z))) {
        push(CheckKind::Service, Severity::Warning, vec![it.id, c.bar.id], tr_fmt!("{}: {} blocks the service space in front of {}", e.name, c.bar.name, name));
    }
}

#[cfg(test)]
mod tests;
