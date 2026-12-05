//! DWG export and import (AutoCAD 2004 binary drawings, read: R12 … 2018) through the
//! DXF code: the drawing is converted with `acadrust`, so pages, NC data and imported
//! drawings look exactly like their DXF counterparts.

use crate::dxf_import::{self, DxfImport, DxfOptions};
use crate::model::Project;
use acadrust::types::DxfVersion;
use acadrust::io::dxf::code_page::{self, LegacyEncoding};
use acadrust::{CadDocument, DwgReadOptions, DwgReader, DwgWriter, DxfReader, DxfWriter};
use openecraft_i18n::{tr, tr_fmt};
use std::borrow::Cow;
use std::io::Cursor;

/// Version of the written drawings: AutoCAD 2004, read by every current CAD program.
const VERSION: DxfVersion = DxfVersion::AC1018;

/// Whether the bytes are a DWG file (`AC10xx` / `AC1.x` version magic).
pub fn is_dwg(bytes: &[u8]) -> bool {
    bytes.len() > 6 && bytes.starts_with(b"AC1") && bytes[3..6].iter().all(u8::is_ascii_alphanumeric)
}

/// A DXF drawing as DWG.
pub fn from_dxf(dxf: &str) -> Result<Vec<u8>, String> {
    let mut doc = DxfReader::from_reader(Cursor::new(dxf.as_bytes().to_vec())).and_then(|r| r.read()).map_err(|e| tr_fmt!("DWG export failed: {}", e))?;
    doc.version = VERSION;
    DwgWriter::write_to_vec(&doc).map_err(|e| tr_fmt!("DWG export failed: {}", e))
}

/// A DWG drawing as ASCII DXF text.
pub fn to_dxf(dwg: &[u8]) -> Result<String, String> {
    let doc = read_dwg(dwg)?;
    let bytes = DxfWriter::new(&doc).write_to_vec().map_err(|e| tr_fmt!("Cannot read the DWG file: {}", e))?;
    Ok(decode(&bytes, legacy_encoding(doc.version, &doc.header.code_page)).replace("\r\n", "\n"))
}

/// A DWG drawing as an ASCII DXF file. Before AutoCAD 2007 the writer encodes the texts
/// in the drawing's code page (`$DWGCODEPAGE`, characters it lacks as `\U+XXXX`), which
/// the file declares, so a CAD program reads them right; later versions are UTF-8.
pub fn dxf_bytes(dwg: &[u8]) -> Result<Vec<u8>, String> {
    DxfWriter::new(&read_dwg(dwg)?).write_to_vec().map_err(|e| tr_fmt!("Cannot read the DWG file: {}", e))
}

fn read_dwg(dwg: &[u8]) -> Result<CadDocument, String> {
    if !is_dwg(dwg) {
        return Err(tr("Not a DWG file").into());
    }
    // Damaged drawings: what the failsafe reader recovers, if anything.
    match DwgReader::from_stream(Cursor::new(dwg.to_vec())).read() {
        Ok(doc) => Ok(doc),
        Err(e) => match DwgReader::from_stream_with_options(Cursor::new(dwg.to_vec()), DwgReadOptions::failsafe()).read() {
            Ok(doc) if doc.entities().next().is_some() => Ok(doc),
            _ => Err(tr_fmt!("Cannot read the DWG file: {}", e)),
        },
    }
}

/// The text of a DXF file. One that is no UTF-8 and older than AutoCAD 2007 has its
/// texts in the code page its header names (`$ACADVER`, `$DWGCODEPAGE`).
pub fn dxf_text(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => {
            let (version, code_page) = header(bytes);
            decode(bytes, legacy_encoding(version, code_page))
        }
    }
}

/// `$ACADVER` and `$DWGCODEPAGE` of the header of a DXF file.
fn header(bytes: &[u8]) -> (DxfVersion, &str) {
    let mut lines = bytes.split(|&b| b == b'\n').map(|line| std::str::from_utf8(line).unwrap_or("").trim());
    let (mut version, mut code_page) = (DxfVersion::Unknown, "");
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        match (code, value) {
            ("0", "ENDSEC" | "EOF") => break,
            ("9", "$ACADVER") => version = lines.nth(1).map_or(DxfVersion::Unknown, DxfVersion::from_version_string),
            ("9", "$DWGCODEPAGE") => code_page = lines.nth(1).unwrap_or(""),
            _ => {}
        }
    }
    (version, code_page)
}

/// The code page of the texts of a drawing: none (UTF-8) from AutoCAD 2007 on.
fn legacy_encoding(version: DxfVersion, code_page: &str) -> Option<LegacyEncoding> {
    code_page::encoding_from_code_page(code_page).filter(|_| version < DxfVersion::AC1021)
}

fn decode(bytes: &[u8], encoding: Option<LegacyEncoding>) -> Cow<'_, str> {
    match encoding {
        Some(encoding) => encoding.decode(bytes).0,
        None => String::from_utf8_lossy(bytes),
    }
}

/// Pages as one DWG drawing, side by side like [`crate::dxf::pages_dxf`].
pub fn pages_dwg(prj: &Project, pages: &[usize]) -> Result<Vec<u8>, String> {
    from_dxf(&crate::dxf::pages_dxf(prj, pages))
}

/// Pages as one DWG drawing, drawn with the host's analysis.
pub fn pages_dwg_with(prj: &Project, an: &crate::analysis::Analysis, pages: &[usize]) -> Result<Vec<u8>, String> {
    from_dxf(&crate::dxf::pages_dxf_with(prj, an, pages))
}

/// NC data of a sheet of an enclosure (face or leaf of the door) as DWG, like
/// [`crate::production::nc_dxf`].
pub fn nc_dwg(prj: &Project, enc: usize, sheet: impl Into<crate::panel::Sheet>) -> Result<Vec<u8>, String> {
    from_dxf(&crate::production::nc_dxf(prj, enc, sheet))
}

/// Inserts a DWG drawing as a new schematic page after `after` (see
/// [`dxf_import::import_page`]).
pub fn import_page(prj: &mut Project, dwg: &[u8], description: &str, after: usize, opts: DxfOptions) -> Result<DxfImport, String> {
    dxf_import::import_page(prj, &to_dxf(dwg)?, description, after, opts)
}

/// Imports a DXF or DWG drawing, told apart by the content.
pub fn import_drawing(prj: &mut Project, bytes: &[u8], description: &str, after: usize, opts: DxfOptions) -> Result<DxfImport, String> {
    if is_dwg(bytes) {
        import_page(prj, bytes, description, after, opts)
    } else {
        dxf_import::import_page(prj, &dxf_text(bytes), description, after, opts)
    }
}

#[cfg(test)]
mod tests;
