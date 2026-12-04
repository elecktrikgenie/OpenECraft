//! DWG export and import (AutoCAD 2004 binary drawings, read: R12 … 2018) through the
//! DXF code: the drawing is converted with `acadrust`, so pages, NC data and imported
//! drawings look exactly like their DXF counterparts. Pages can also be written as
//! sheets: a paper space layout per page in one DXF or DWG drawing ([`sheets`]).
//! Placed symbols are blocks with attributes or exploded ([`Symbols`]).

use crate::dxf::Symbols;
use crate::dxf_import::{self, DxfImport, DxfOptions};
use crate::model::Project;
use acadrust::entities::{Block, BlockEnd};
use acadrust::io::dxf::code_page;
use acadrust::objects::ObjectType;
use acadrust::types::{DxfVersion, Handle};
use acadrust::{BlockRecord, CadDocument, DwgReadOptions, DwgReader, DwgWriter, DxfError, DxfReader, DxfWriter, EntityType, Layer};
use openecraft_i18n::{tr, tr_fmt};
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

/// A DWG drawing as ASCII DXF.
pub fn to_dxf(dwg: &[u8]) -> Result<String, String> {
    if !is_dwg(dwg) {
        return Err(tr("Not a DWG file").into());
    }
    // Damaged drawings: what the failsafe reader recovers, if anything.
    let doc = match DwgReader::from_stream(Cursor::new(dwg.to_vec())).read() {
        Ok(doc) => doc,
        Err(e) => match DwgReader::from_stream_with_options(Cursor::new(dwg.to_vec()), DwgReadOptions::failsafe()).read() {
            Ok(doc) if doc.entities().next().is_some() => doc,
            _ => return Err(tr_fmt!("Cannot read the DWG file: {}", e)),
        },
    };
    written_dxf(&doc).map_err(|e| tr_fmt!("Cannot read the DWG file: {}", e))
}

/// A drawing as ASCII DXF text. Before AutoCAD 2007 the writer encodes the texts in the
/// drawing's code page (`$DWGCODEPAGE`, characters it lacks as `\U+XXXX`), so they are
/// decoded with it; later versions are UTF-8.
fn written_dxf(doc: &CadDocument) -> Result<String, acadrust::DxfError> {
    let bytes = DxfWriter::new(doc).write_to_vec()?;
    let text = match code_page::encoding_from_code_page(&doc.header.code_page).filter(|_| doc.version < DxfVersion::AC1021) {
        Some(encoding) => encoding.decode(&bytes).0.into_owned(),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    };
    Ok(text.replace("\r\n", "\n"))
}

/// Pages as one DWG drawing, side by side like [`crate::dxf::pages_dxf`].
pub fn pages_dwg(prj: &Project, pages: &[usize]) -> Result<Vec<u8>, String> {
    from_dxf(&crate::dxf::pages_dxf(prj, pages))
}

/// Pages as one DWG drawing, drawn with the host's analysis.
pub fn pages_dwg_with(prj: &Project, an: &crate::analysis::Analysis, pages: &[usize], symbols: Symbols) -> Result<Vec<u8>, String> {
    from_dxf(&crate::dxf::pages_dxf_with(prj, an, pages, symbols))
}

/// Name of a layout: the characters layout names cannot have replaced, unique.
fn layout_name(name: &str, taken: &[String]) -> String {
    let clean: String = name.chars().map(|c| if "<>/\\\":;?*|,=`".contains(c) || c.is_control() { '_' } else { c }).take(200).collect();
    let base = if clean.trim().is_empty() { "Page".to_string() } else { clean.trim().to_string() };
    let mut out = base.clone();
    let mut k = 2;
    while out.eq_ignore_ascii_case("Model") || taken.iter().any(|t| t.eq_ignore_ascii_case(&out)) {
        out = format!("{base} ({k})");
        k += 1;
    }
    out
}

/// Pages as one drawing with a paper space layout per page, named after the page
/// (AutoCAD 2004): each layout holds its page at 1:1 in millimetres on its paper, as
/// [`crate::dxf::pages_dxf`] draws it and on the same layers, with the same blocks;
/// model space stays empty.
pub fn sheets(prj: &Project, an: &crate::analysis::Analysis, pages: &[usize], symbols: Symbols) -> Result<CadDocument, String> {
    let failed = |e: acadrust::DxfError| tr_fmt!("DXF export failed: {}", e);
    let mut doc = CadDocument::with_version(VERSION);
    // Millimetres, metric; opened on the first layout.
    (doc.header.insertion_units, doc.header.measurement, doc.header.show_model_space) = (4, 1, false);
    let mut names: Vec<String> = Vec::new();
    for (&i, dxf) in pages.iter().zip(crate::dxf::sheet_dxfs(prj, an, pages, symbols)) {
        let page = DxfReader::from_reader(Cursor::new(dxf.into_bytes())).and_then(|r| r.read()).map_err(failed)?;
        for l in page.layers.iter() {
            if doc.layers.contains(&l.name) {
                continue;
            }
            let mut own = Layer::new(l.name.clone());
            (own.color, own.line_type) = (l.color, l.line_type.clone());
            doc.layers.add_or_replace(own);
        }
        for t in page.line_types.iter() {
            if doc.line_types.contains(&t.name) {
                continue;
            }
            let mut own = t.clone();
            own.handle = Handle::NULL;
            doc.line_types.add_or_replace(own);
        }
        doc.assign_table_entry_handles();
        // The blocks of all pages are named alike, so each is copied once.
        for b in page.block_records.iter().filter(|b| !b.is_model_space() && !b.is_paper_space()) {
            if !doc.block_records.contains(&b.name) {
                copy_block(&mut doc, &page, b).map_err(failed)?;
            }
        }
        let name = layout_name(&crate::structure::page_full_name(&prj.pages[i]), &names);
        if names.is_empty() {
            // The first page takes the layout every drawing has.
            rename_layout(&mut doc, "Layout1", &name);
        } else {
            doc.add_layout(&name).map_err(failed)?;
        }
        let (w, h) = crate::frame::of_page(prj, i).size();
        let (w, h) = (f64::from(w), f64::from(h));
        if let Some(ObjectType::Layout(l)) = doc.objects.values_mut().find(|o| matches!(o, ObjectType::Layout(l) if l.name == name)) {
            (l.paper_width, l.paper_height, l.plot_paper_units) = (w, h, 1);
            (l.min_limits, l.max_limits) = ((0.0, 0.0), (w, h));
            (l.min_extents, l.max_extents) = ((0.0, 0.0, 0.0), (w, h, 0.0));
        }
        for e in page.model_space_entities() {
            doc.add_entity_to_layout(detached(e), &name).map_err(failed)?;
        }
        names.push(name);
    }
    Ok(doc)
}

/// An entity of another drawing without the handles it has there (also those of the
/// attributes of a block reference).
fn detached(e: &EntityType) -> EntityType {
    let mut e = e.clone();
    let c = e.common_mut();
    (c.handle, c.owner_handle, c.layer_handle, c.linetype_handle) = (Handle::NULL, Handle::NULL, None, None);
    if let EntityType::Insert(insert) = &mut e {
        insert.seqend_handle = None;
        for a in &mut insert.attributes {
            let c = &mut a.common;
            (c.handle, c.owner_handle, c.layer_handle, c.linetype_handle) = (Handle::NULL, Handle::NULL, None, None);
        }
    }
    e
}

/// Copies the block `b` of the drawing `from` into `doc`.
fn copy_block(doc: &mut CadDocument, from: &CadDocument, b: &BlockRecord) -> Result<(), DxfError> {
    let mut own = BlockRecord::new(b.name.clone());
    (own.handle, own.block_entity_handle, own.block_end_handle) = (doc.allocate_handle(), doc.allocate_handle(), doc.allocate_handle());
    (own.flags.has_attributes, own.base_point) = (b.flags.has_attributes, b.base_point);
    let (record, start, end) = (own.handle, own.block_entity_handle, own.block_end_handle);
    doc.block_records.add(own).map_err(DxfError::Custom)?;
    let mut block = Block::new(b.name.clone(), b.base_point);
    (block.common.handle, block.common.owner_handle) = (start, record);
    doc.add_entity(EntityType::Block(block))?;
    for e in b.entity_handles.iter().filter_map(|h| from.get_entity(*h)) {
        let mut e = detached(e);
        e.common_mut().owner_handle = record;
        doc.add_entity(e)?;
    }
    let mut block_end = BlockEnd::new();
    (block_end.common.handle, block_end.common.owner_handle) = (end, record);
    doc.add_entity(EntityType::BlockEnd(block_end))?;
    Ok(())
}

fn rename_layout(doc: &mut CadDocument, old: &str, new: &str) {
    for o in doc.objects.values_mut() {
        match o {
            ObjectType::Layout(l) if l.name == old => l.name = new.to_string(),
            ObjectType::Dictionary(d) => {
                for entry in d.entries.iter_mut().filter(|e| e.0 == old) {
                    entry.0 = new.to_string();
                }
            }
            _ => {}
        }
    }
}

/// [`sheets`] as an ASCII DXF drawing: characters beyond ASCII as `\U+XXXX`, so the
/// text means the same in the code page the drawing names.
pub fn sheets_dxf(prj: &Project, an: &crate::analysis::Analysis, pages: &[usize], symbols: Symbols) -> Result<String, String> {
    let dxf = written_dxf(&sheets(prj, an, pages, symbols)?).map_err(|e| tr_fmt!("DXF export failed: {}", e))?;
    let mut out = String::with_capacity(dxf.len());
    for c in dxf.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\U+{unit:04X}"));
            }
        }
    }
    Ok(out)
}

/// [`sheets`] as a DWG drawing.
pub fn sheets_dwg(prj: &Project, an: &crate::analysis::Analysis, pages: &[usize], symbols: Symbols) -> Result<Vec<u8>, String> {
    DwgWriter::write_to_vec(&sheets(prj, an, pages, symbols)?).map_err(|e| tr_fmt!("DWG export failed: {}", e))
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
        dxf_import::import_page(prj, &String::from_utf8_lossy(bytes), description, after, opts)
    }
}

#[cfg(test)]
mod tests;
