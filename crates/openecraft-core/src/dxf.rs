//! DXF export (AutoCAD R12, millimetres): lines, polylines, circles and texts on
//! layers by kind (lines, wires, texts, frame, cross references …). Several pages
//! are placed side by side. A placed symbol is a block reference with the texts it
//! shows (tag, function text, connection point designations …) as attributes, or
//! exploded into lines and texts ([`Symbols`]).

use crate::geom::P;
use crate::model::{Project, SymbolInst};
use crate::render::{draw_page, Draw, Ink, Opts, TextStyle, VAnchor};
use crate::analysis::Analysis;
use crate::symbols::Anchor;
use std::collections::HashMap;
use std::fmt::Write;

/// Layers: name and AutoCAD colour index.
const LAYERS: [(&str, u8); 7] = [
    ("OEC_LINES", 7),
    ("OEC_WIRES", 5),
    ("OEC_TEXT", 7),
    ("OEC_FRAME", 8),
    ("OEC_XREF", 4),
    ("OEC_ERROR", 1),
    ("OEC_FILL", 9),
];

fn layer(ink: Ink) -> &'static str {
    match ink {
        Ink::Wire | Ink::Highlight | Ink::Color(_) => "OEC_WIRES",
        Ink::Text => "OEC_TEXT",
        Ink::Frame | Ink::FrameText => "OEC_FRAME",
        Ink::CrossRef => "OEC_XREF",
        Ink::Error => "OEC_ERROR",
        Ink::Plate | Ink::Fill | Ink::Paper => "OEC_FILL",
        _ => "OEC_LINES",
    }
}

/// How placed symbols are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Symbols {
    /// A block per symbol, referenced where the symbol is placed (turned and mirrored
    /// like it), with the texts it shows as attributes.
    #[default]
    Blocks,
    /// Lines and texts of their own.
    Exploded,
}

/// Text for DXF: non-ASCII characters as `\U+XXXX`; the code has four digits, so
/// characters beyond U+FFFF become `?`.
fn dxf_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if (' '..='~').contains(&c) {
            out.push(c);
        } else if (c as u32) <= 0xFFFF {
            let _ = write!(out, "\\U+{:04X}", c as u32);
        } else {
            out.push('?');
        }
    }
    out
}

/// A coordinate with three decimals (no `-0.000`, so equal blocks are written equally).
fn mm(v: f32) -> String {
    let s = format!("{v:.3}");
    if s == "-0.000" { "0.000".into() } else { s }
}

fn xy(out: &mut String, code: u16, (x, y): (f32, f32)) {
    let _ = write!(out, "{}\n{}\n{}\n{}\n{}\n0.0\n", code, mm(x), code + 10, mm(y), code + 20);
}

/// An angle in degrees from 0 to below 360.
fn degrees(a: f32) -> f32 {
    let a = a.rem_euclid(360.0);
    if a > 359.9995 { 0.0 } else { a }
}

/// A text entity: TEXT, or an attribute (ATTRIB) or attribute definition (ATTDEF)
/// with its tag.
#[derive(Clone, Copy)]
enum TextKind<'a> {
    Text,
    Attrib(&'a str),
    Attdef(&'a str),
}

/// Writes a text entity at `at` (DXF coordinates) turned by `angle`; `backward`: written
/// mirrored, so that a mirrored block reference shows it the right way round.
#[allow(clippy::too_many_arguments)]
fn write_text(out: &mut String, kind: TextKind, layer: &str, at: (f32, f32), text: &str, st: &TextStyle, angle: f32, backward: bool) {
    let entity = match kind {
        TextKind::Text => "TEXT",
        TextKind::Attrib(_) => "ATTRIB",
        TextKind::Attdef(_) => "ATTDEF",
    };
    let _ = write!(out, "0\n{entity}\n8\n{layer}\n");
    xy(out, 10, at);
    // Cap height of the SVG / screen text (font size 1.25 × size); `%%u` underlines.
    let shown = match kind {
        TextKind::Attdef(_) => String::new(),
        _ => format!("{}{}", if st.underline { "%%u" } else { "" }, dxf_text(text)),
    };
    let _ = write!(out, "40\n{:.3}\n1\n{}\n", st.size * 0.9, shown);
    match kind {
        TextKind::Text => {}
        TextKind::Attrib(tag) => {
            let _ = write!(out, "2\n{tag}\n70\n0\n");
        }
        TextKind::Attdef(tag) => {
            let _ = write!(out, "3\n{tag}\n2\n{tag}\n70\n0\n");
        }
    }
    if st.width != 1.0 {
        let _ = write!(out, "41\n{:.3}\n", st.width);
    }
    if angle != 0.0 {
        let _ = write!(out, "50\n{angle:.3}\n");
    }
    if st.italic {
        out.push_str("51\n15.0\n");
    }
    if backward {
        out.push_str("71\n2\n");
    }
    let h = match st.h {
        Anchor::Left => 0,
        Anchor::Center => 1,
        Anchor::Right => 2,
    };
    let v = match st.v {
        VAnchor::Top => 3,
        VAnchor::Middle => 2,
        VAnchor::Bottom => 1,
    };
    // Attributes give the vertical alignment as 74 (73 is their field length).
    if let TextKind::Text = kind {
        let _ = write!(out, "72\n{h}\n73\n{v}\n");
        xy(out, 11, at);
    } else {
        let _ = write!(out, "72\n{h}\n");
        xy(out, 11, at);
        let _ = write!(out, "74\n{v}\n");
    }
}

/// Tag of the attribute that shows a field or property ([`Draw::attribute`]): in
/// capitals without `function.`, other characters than letters, digits and `-` as `_`.
fn attribute_tag(name: &str) -> String {
    let name = name.strip_prefix("function.").unwrap_or(name);
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_uppercase() } else { '_' }).collect()
}

/// A block of a symbol as it is drawn at one or more placements.
struct BlockDef {
    name: String,
    /// Key of the symbol.
    key: String,
    /// Its entities in the coordinates of the symbol.
    content: String,
    /// Its attribute definitions and their tags.
    attdefs: String,
    tags: Vec<String>,
}

/// Name of a new block of the symbol `key`: `OEC_` and the key in the characters of
/// R12 names (letters, digits, `$`, `-`, `_`; at most 31), numbered when taken.
fn block_name(key: &str, blocks: &[BlockDef]) -> String {
    let clean: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '$' { c.to_ascii_uppercase() } else { '_' }).collect();
    let base: String = format!("OEC_{clean}").chars().take(26).collect();
    let mut name = base.clone();
    let mut k = 2;
    while blocks.iter().any(|b| b.name == name) {
        name = format!("{base}_{k}");
        k += 1;
    }
    name
}

/// A text a placed symbol shows as an attribute.
struct Attrib {
    tag: String,
    layer: String,
    /// On the page and in the DXF drawing.
    pos: P,
    at: (f32, f32),
    text: String,
    style: TextStyle,
}

/// A placed symbol being written: its block reference.
struct Insert {
    key: String,
    pos: P,
    /// Insertion point in the DXF drawing.
    at: (f32, f32),
    rot: u8,
    mirror: bool,
    /// Layer of its graphics.
    layer: Option<String>,
    /// Its graphics in the coordinates of the symbol.
    content: String,
    attribs: Vec<Attrib>,
}

impl Insert {
    /// A page point in the coordinates of the symbol (DXF: y up).
    fn local(&self, q: P) -> (f32, f32) {
        let l = (q - self.pos).untransform(self.rot, self.mirror);
        (l.x, -l.y)
    }

    /// Turn of the block reference (degrees counter-clockwise; the quarter turns of
    /// a symbol are clockwise).
    fn angle(&self) -> f32 {
        degrees(-90.0 * f32::from(self.rot))
    }

    /// Angle in the block of a text shown at `angle` on the page, and whether it is
    /// written backward (in a mirrored block reference).
    fn text_angle(&self, angle: f32) -> (f32, bool) {
        if self.mirror { (degrees(self.angle() - angle), true) } else { (degrees(angle - self.angle()), false) }
    }
}

/// The blocks of the placed symbols and the one being written.
#[derive(Default)]
struct Blocks {
    defs: Vec<BlockDef>,
    insert: Option<Insert>,
    /// The graphics of `insert` are being drawn.
    graphics: bool,
    /// Field or property the texts being drawn show.
    attribute: Option<String>,
}

pub struct DxfDraw {
    out: String,
    /// Horizontal offset of the current page.
    dx: f32,
    /// Paper height of the current page (DXF y runs upwards).
    h: f32,
    /// Layer of the project the following elements are on.
    user_layer: Option<String>,
    /// DXF layer of each project layer (unique, see [`user_layers`]).
    user_layers: HashMap<String, String>,
    /// Symbols as blocks; None: exploded.
    blocks: Option<Blocks>,
}

/// DXF layer of a project layer (the default layer has none of its own).
fn user_layer_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_uppercase() } else { '_' }).collect();
    format!("USER_{clean}")
}

/// DXF layers of the project layers, added to `layers`: names that become equal (DXF
/// layer names know neither blanks nor case) get a number.
fn user_layers(prj: &Project, layers: &mut Vec<(String, u8)>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for name in crate::graphics::layer_names(prj).into_iter().filter(|n| !n.is_empty()) {
        let base = user_layer_name(&name);
        let mut dxf = base.clone();
        let mut k = 2;
        while layers.iter().any(|(n, _)| n.eq_ignore_ascii_case(&dxf)) {
            dxf = format!("{base}_{k}");
            k += 1;
        }
        layers.push((dxf.clone(), 7));
        out.insert(name, dxf);
    }
    out
}

impl DxfDraw {
    fn new(h: f32, user_layers: HashMap<String, String>, symbols: Symbols) -> DxfDraw {
        let blocks = (symbols == Symbols::Blocks).then(Blocks::default);
        DxfDraw { out: String::new(), dx: 0.0, h, user_layer: None, user_layers, blocks }
    }

    /// The placed symbol whose graphics are being drawn.
    fn graphics(&mut self) -> Option<&mut Insert> {
        self.blocks.as_mut().filter(|b| b.graphics).and_then(|b| b.insert.as_mut())
    }

    /// A page point in the DXF drawing.
    fn world(&self, q: P) -> (f32, f32) {
        (q.x + self.dx, self.h - q.y)
    }

    fn pt(&mut self, code: u16, q: P) {
        let at = self.world(q);
        match self.graphics() {
            Some(i) => {
                let at = i.local(q);
                xy(&mut i.content, code, at);
            }
            None => xy(&mut self.out, code, at),
        }
    }

    /// Where entities are written: into the block of the symbol whose graphics are
    /// being drawn, else onto the page.
    fn target(&mut self) -> &mut String {
        match self.blocks.as_mut() {
            Some(Blocks { graphics: true, insert: Some(i), .. }) => &mut i.content,
            _ => &mut self.out,
        }
    }

    fn layer_name(&self, ink: Ink) -> String {
        match &self.user_layer {
            Some(l) => self.user_layers.get(l).cloned().unwrap_or_else(|| user_layer_name(l)),
            None => layer(ink).to_string(),
        }
    }

    fn entity(&mut self, kind: &str, ink: Ink, dashed: bool) {
        let name = self.layer_name(ink);
        if let Some(i) = self.graphics() {
            i.layer.get_or_insert_with(|| name.clone());
        }
        let out = self.target();
        let _ = write!(out, "0\n{kind}\n8\n{name}\n");
        if dashed {
            out.push_str("6\nDASHED\n");
        }
    }

    /// Writes the placed symbol: a new block unless the symbol has one with the same
    /// graphics, and the block reference with its attributes.
    fn flush(&mut self) {
        let Some(b) = self.blocks.as_mut() else { return };
        let Some(ins) = b.insert.take() else { return };
        b.graphics = false;
        if ins.content.is_empty() && ins.attribs.is_empty() {
            return;
        }
        let k = match b.defs.iter().position(|d| d.key == ins.key && d.content == ins.content) {
            Some(k) => k,
            None => {
                let name = block_name(&ins.key, &b.defs);
                b.defs.push(BlockDef { name, key: ins.key.clone(), content: ins.content.clone(), attdefs: String::new(), tags: Vec::new() });
                b.defs.len() - 1
            }
        };
        let def = &mut b.defs[k];
        for a in &ins.attribs {
            if def.tags.contains(&a.tag) {
                continue;
            }
            let (angle, backward) = ins.text_angle(a.style.angle);
            write_text(&mut def.attdefs, TextKind::Attdef(&a.tag), &a.layer, ins.local(a.pos), "", &a.style, angle, backward);
            def.tags.push(a.tag.clone());
        }
        let layer = ins.layer.as_deref().unwrap_or(LAYERS[0].0);
        let _ = write!(self.out, "0\nINSERT\n8\n{layer}\n");
        if !ins.attribs.is_empty() {
            self.out.push_str("66\n1\n");
        }
        let _ = write!(self.out, "2\n{}\n", def.name);
        xy(&mut self.out, 10, ins.at);
        if ins.mirror {
            self.out.push_str("41\n-1.0\n");
        }
        if ins.angle() != 0.0 {
            let _ = write!(self.out, "50\n{:.3}\n", ins.angle());
        }
        for a in &ins.attribs {
            write_text(&mut self.out, TextKind::Attrib(&a.tag), &a.layer, a.at, &a.text, &a.style, a.style.angle, false);
        }
        if !ins.attribs.is_empty() {
            let _ = write!(self.out, "0\nSEQEND\n8\n{layer}\n");
        }
    }
}

impl Draw for DxfDraw {
    fn layer(&mut self, name: Option<&str>) {
        self.user_layer = name.filter(|n| !n.is_empty()).map(String::from);
    }

    fn symbol(&mut self, s: Option<&SymbolInst>) {
        if self.blocks.is_none() {
            return;
        }
        match s {
            Some(s) => {
                self.flush();
                let at = self.world(s.pos);
                // A device box drawn to its size is not mirrored.
                let mirror = s.mirror && s.size.is_none();
                let insert = Insert { key: s.sym.clone(), pos: s.pos, at, rot: s.rot % 4, mirror, layer: None, content: String::new(), attribs: Vec::new() };
                if let Some(b) = self.blocks.as_mut() {
                    (b.insert, b.graphics) = (Some(insert), true);
                }
            }
            None => {
                if let Some(b) = self.blocks.as_mut() {
                    b.graphics = false;
                }
            }
        }
    }

    fn attribute(&mut self, name: Option<&str>) {
        if let Some(b) = self.blocks.as_mut() {
            b.attribute = name.map(String::from);
        }
    }

    fn line(&mut self, a: P, b: P, _width: f32, ink: Ink, dashed: bool) {
        self.entity("LINE", ink, dashed);
        self.pt(10, a);
        self.pt(11, b);
    }

    fn poly(&mut self, pts: &[P], closed: bool, _width: f32, ink: Ink, fill: bool) {
        if fill && (pts.len() == 3 || pts.len() == 4) {
            // SOLID corners are given in the order 1, 2, 4, 3.
            self.entity("SOLID", ink, false);
            let order = if pts.len() == 4 { [0, 1, 3, 2] } else { [0, 1, 2, 2] };
            for (i, k) in order.into_iter().enumerate() {
                self.pt(10 + i as u16, pts[k]);
            }
            return;
        }
        self.entity("POLYLINE", ink, false);
        let _ = write!(self.target(), "66\n1\n70\n{}\n10\n0.0\n20\n0.0\n30\n0.0\n", if closed || fill { 1 } else { 0 });
        for q in pts {
            self.entity("VERTEX", ink, false);
            self.pt(10, *q);
        }
        self.entity("SEQEND", ink, false);
    }

    fn circle(&mut self, c: P, r: f32, _width: f32, ink: Ink, _fill: bool) {
        self.entity("CIRCLE", ink, false);
        self.pt(10, c);
        let _ = write!(self.target(), "40\n{r:.3}\n");
    }

    fn text(&mut self, pos: P, text: &str, size: f32, h: Anchor, v: VAnchor, ink: Ink) {
        self.styled_text(pos, text, &TextStyle::plain(size, h, v), ink);
    }

    fn styled_text(&mut self, pos: P, text: &str, st: &TextStyle, ink: Ink) {
        if text.is_empty() {
            return;
        }
        let layer = self.layer_name(ink);
        let at = self.world(pos);
        if let Some(Blocks { insert: Some(i), attribute: Some(name), .. }) = self.blocks.as_mut() {
            // A text the symbol shows as data: an attribute of its block reference,
            // where the text is on the page.
            let base = attribute_tag(name);
            let mut tag = base.clone();
            let mut k = 2;
            while i.attribs.iter().any(|a| a.tag == tag) {
                tag = format!("{base}_{k}");
                k += 1;
            }
            i.attribs.push(Attrib { tag, layer, pos, at, text: text.to_string(), style: *st });
            return;
        }
        if let Some(i) = self.graphics() {
            // A text of the symbol's graphics: turned in the block so that it reads
            // as on the page.
            i.layer.get_or_insert_with(|| layer.clone());
            let (angle, backward) = i.text_angle(st.angle);
            let at = i.local(pos);
            write_text(&mut i.content, TextKind::Text, &layer, at, text, st, angle, backward);
            return;
        }
        write_text(&mut self.out, TextKind::Text, &layer, at, text, st, st.angle, false);
    }
}

/// DXF header with line types and the given layers (name, AutoCAD colour index).
pub fn header(out: &mut String, layers: &[(String, u8)]) {
    out.push_str("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n");
    out.push_str("0\nSECTION\n2\nTABLES\n");
    out.push_str("0\nTABLE\n2\nLTYPE\n70\n2\n");
    out.push_str("0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0\n");
    out.push_str("0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed\n72\n65\n73\n2\n40\n2.5\n49\n1.5\n49\n-1.0\n");
    out.push_str("0\nENDTAB\n");
    let _ = write!(out, "0\nTABLE\n2\nLAYER\n70\n{}\n", layers.len());
    for (name, color) in layers {
        let _ = write!(out, "0\nLAYER\n2\n{name}\n70\n0\n62\n{color}\n6\nCONTINUOUS\n");
    }
    out.push_str("0\nENDTAB\n0\nENDSEC\n");
}

/// The BLOCKS section: like AutoCAD R12 the (empty) blocks of model and paper space,
/// then the blocks of the symbols with their attribute definitions.
fn blocks_section(out: &mut String, blocks: &[BlockDef]) {
    let block = |out: &mut String, name: &str, flags: u8, entities: &str| {
        let _ = write!(out, "0\nBLOCK\n8\n0\n2\n{name}\n70\n{flags}\n10\n0.0\n20\n0.0\n30\n0.0\n3\n{name}\n{entities}0\nENDBLK\n8\n0\n");
    };
    out.push_str("0\nSECTION\n2\nBLOCKS\n");
    for name in ["$MODEL_SPACE", "$PAPER_SPACE"] {
        block(out, name, 0, "");
    }
    for b in blocks {
        block(out, &b.name, if b.tags.is_empty() { 0 } else { 2 }, &format!("{}{}", b.content, b.attdefs));
    }
    out.push_str("0\nENDSEC\n");
}

/// A free drawing `h` mm high as a DXF drawing (DXF y runs upwards): a symbol alone,
/// as [`crate::svg::drawing_svg`] draws it as a picture.
pub fn drawing_dxf(h: f32, f: impl FnOnce(&mut DxfDraw)) -> String {
    let layers: Vec<(String, u8)> = LAYERS.iter().map(|(n, c)| (n.to_string(), *c)).collect();
    let mut d = DxfDraw::new(h, HashMap::new(), Symbols::Exploded);
    header(&mut d.out, &layers);
    d.out.push_str("0
SECTION
2
ENTITIES
");
    f(&mut d);
    d.out.push_str("0
ENDSEC
0
EOF
");
    d.out
}

/// The pages drawn by one writer: the layers, the blocks of the symbols and the
/// entities of each page, side by side or each at the origin (`apart`).
fn drawn_pages(prj: &Project, an: &Analysis, pages: &[usize], symbols: Symbols, apart: bool) -> (Vec<(String, u8)>, Vec<BlockDef>, Vec<String>) {
    let mut layers: Vec<(String, u8)> = LAYERS.iter().map(|(n, c)| (n.to_string(), *c)).collect();
    let user_layers = user_layers(prj, &mut layers);
    let mut d = DxfDraw::new(0.0, user_layers, symbols);
    let mut entities = Vec::new();
    for &i in pages {
        let (w, h) = crate::frame::of_page(prj, i).size();
        d.h = h;
        draw_page(&mut d, prj, &an.index, an, i, &Opts::default());
        d.flush();
        entities.push(std::mem::take(&mut d.out));
        if !apart {
            d.dx += w + 20.0;
        }
    }
    (layers, d.blocks.map(|b| b.defs).unwrap_or_default(), entities)
}

/// A DXF drawing of the layers, blocks and entities.
fn drawing(layers: &[(String, u8)], blocks: &[BlockDef], entities: &str) -> String {
    let mut out = String::new();
    header(&mut out, layers);
    if !blocks.is_empty() {
        blocks_section(&mut out, blocks);
    }
    out.push_str("0\nSECTION\n2\nENTITIES\n");
    out.push_str(entities);
    out.push_str("0\nENDSEC\n0\nEOF\n");
    out
}

/// Pages as one DXF drawing, side by side with 20 mm gap, the symbols as blocks.
pub fn pages_dxf(prj: &Project, pages: &[usize]) -> String {
    pages_dxf_with(prj, &Analysis::with_builtin(prj), pages, Symbols::Blocks)
}

/// Pages as one DXF drawing, drawn with the host's analysis.
pub fn pages_dxf_with(prj: &Project, an: &Analysis, pages: &[usize], symbols: Symbols) -> String {
    let (layers, blocks, entities) = drawn_pages(prj, an, pages, symbols, false);
    drawing(&layers, &blocks, &entities.concat())
}

/// Every page as a DXF drawing of its own at the origin, all with the same layers and
/// blocks (sheets: [`crate::dwg::sheets`]).
pub fn sheet_dxfs(prj: &Project, an: &Analysis, pages: &[usize], symbols: Symbols) -> Vec<String> {
    let (layers, blocks, entities) = drawn_pages(prj, an, pages, symbols, true);
    entities.iter().map(|e| drawing(&layers, &blocks, e)).collect()
}

#[cfg(test)]
mod tests;
