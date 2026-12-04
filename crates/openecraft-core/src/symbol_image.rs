//! Symbols drawn from a picture: a PNG or JPEG image, or the lines, shapes and texts of
//! an SVG drawing, sized in millimetres, with named connection points over it. The top
//! left corner of the picture is the insertion point; y runs downwards.

use crate::geom::{p, P};
use crate::model::document::Document;
use crate::symbols::{Anchor, Prim};
use crate::symlib::{self, UserPin, UserSymbol};
use openecraft_i18n::{tr, tr_fmt};
use openecraft_parts::{parse_svg, Prim2d};

/// Width of a symbol made from a picture in the symbol editor, in mm.
pub const WIDTH: f32 = 40.0;

/// The largest picture file a symbol is made of (4 MiB): its picture is kept in the
/// project.
pub const MAX_BYTES: usize = 4 << 20;

/// Connection points written as `name:x,y`, separated by semicolons (mm from the top
/// left corner of the picture, y downwards).
pub fn parse_pins(text: &str) -> Result<Vec<UserPin>, String> {
    text.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let bad = || tr_fmt!("Not a connection point: {}", s);
            let (name, at) = s.rsplit_once(':').ok_or_else(bad)?;
            let (x, y) = at.split_once(',').ok_or_else(bad)?;
            let number = |v: &str| v.trim().parse::<f32>().ok().filter(|n| n.is_finite());
            Ok(UserPin { pos: p(number(x).ok_or_else(bad)?, number(y).ok_or_else(bad)?), label: name.trim().to_string(), internal: false })
        })
        .collect()
}

/// A user symbol `name` showing the picture `file` (PNG, JPEG or SVG by its content)
/// `width` mm wide and `height` mm high (by default the picture's aspect ratio), with
/// the connection points `pins`; its key is new among `symbols`.
pub fn symbol(symbols: &[UserSymbol], name: &str, file: &str, bytes: &[u8], width: f32, height: Option<f32>, pins: Vec<UserPin>) -> Result<UserSymbol, String> {
    if !(width > 0.0 && height.is_none_or(|h| h > 0.0)) {
        return Err(tr("Width and height must be greater than 0").into());
    }
    if bytes.len() > MAX_BYTES {
        return Err(tr_fmt!("{} is larger than {} MiB", file, MAX_BYTES >> 20));
    }
    let not_a_picture = || tr_fmt!("{} is not a PNG, JPEG or SVG image", file);
    let prims = match crate::graphics::image_pixels(bytes) {
        Some([w, h]) if w > 0 && h > 0 => {
            let height = height.unwrap_or(width * h as f32 / w as f32);
            let corners = [p(0.0, 0.0), p(width, 0.0), p(width, height), p(0.0, height)];
            vec![Prim::Image { name: file.to_string(), data: Document::new(file, bytes).data, corners }]
        }
        _ => {
            let text = std::str::from_utf8(bytes).map_err(|_| not_a_picture())?;
            let drawing = parse_svg(text.trim_start_matches('\u{feff}')).map_err(|_| not_a_picture())?;
            if drawing.width <= 0.0 || drawing.height <= 0.0 {
                return Err(not_a_picture());
            }
            let sx = width / drawing.width;
            let sy = height.map_or(sx, |h| h / drawing.height);
            let at = |q: [f32; 2]| p(q[0] * sx, q[1] * sy);
            drawing.prims.iter().map(|g| vector(g, at, (sx * sy).sqrt())).collect()
        }
    };
    let name = if name.trim().is_empty() { file } else { name.trim() };
    Ok(UserSymbol { key: symlib::new_key(symbols, name), name: name.to_string(), prims, pins, ..Default::default() })
}

/// An element of an SVG drawing as a symbol element: `at` places its points, `scale`
/// sizes circles and texts.
fn vector(g: &Prim2d, at: impl Fn([f32; 2]) -> P, scale: f32) -> Prim {
    match g {
        Prim2d::Line { a, b } => Prim::Line { a: at(*a), b: at(*b), dashed: false },
        Prim2d::Rect { min, max, fill } => {
            Prim::Poly { pts: [*min, [max[0], min[1]], *max, [min[0], max[1]]].map(&at).to_vec(), closed: true, fill: *fill }
        }
        Prim2d::Circle { c, r, fill } => Prim::Circle { c: at(*c), r: r * scale, fill: *fill, color: None },
        Prim2d::Polyline { pts, closed, fill } => Prim::Poly { pts: pts.iter().map(|q| at(*q)).collect(), closed: *closed, fill: *fill },
        Prim2d::Text { pos, text, size } => Prim::Text { pos: at(*pos), text: text.clone(), size: size * scale, anchor: Anchor::Left, angle: None, color: None },
    }
}

#[cfg(test)]
mod tests;
