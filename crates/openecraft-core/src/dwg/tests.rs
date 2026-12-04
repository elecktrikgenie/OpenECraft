use super::*;
use acadrust::objects::ObjectType;
use crate::panel::Face;
use crate::sample::demo_project;

fn k1_page(prj: &Project) -> usize {
    prj.pages.iter().position(|p| p.symbols.iter().any(|s| s.tag == "-K1")).unwrap()
}

#[test]
fn pages_as_dwg() {
    let demo = demo_project();
    let dwg = pages_dwg(&demo, &[k1_page(&demo)]).unwrap();
    assert!(dwg.starts_with(b"AC1018"));
    assert!(is_dwg(&dwg));
    let dxf = to_dxf(&dwg).unwrap();
    assert!(dxf.contains("\nOEC_WIRES\n") && dxf.contains("\nOEC_FRAME\n"));
}

#[test]
fn exported_pages_come_back() {
    let demo = demo_project();
    let page = k1_page(&demo);
    let mut prj = Project::default();
    let from_dxf = dxf_import::import_page(&mut prj, &crate::dxf::pages_dxf(&demo, &[page]), "x", 0, DxfOptions::default()).unwrap();
    let mut prj = Project::default();
    let r = import_page(&mut prj, &pages_dwg(&demo, &[page]).unwrap(), "Old drawing", 0, DxfOptions::default()).unwrap();
    assert_eq!((r.lines, r.texts), (from_dxf.lines, from_dxf.texts), "{r:?}");
    assert!((r.scale - from_dxf.scale).abs() < 1e-3);
    assert_eq!(prj.pages[r.page].description, "Old drawing");
    assert!(prj.pages[r.page].texts.iter().any(|t| t.text.contains("-K1")));
}

#[test]
fn nc_data_as_dwg() {
    let demo = demo_project();
    let dxf = to_dxf(&nc_dwg(&demo, 0, Face::Plate).unwrap()).unwrap();
    assert!(dxf.contains("\nPLATE\n") && dxf.contains("HOLE_D"));
}

#[test]
fn drawings_are_told_apart_by_content() {
    let demo = demo_project();
    let page = k1_page(&demo);
    let mut prj = Project::default();
    let a = import_drawing(&mut prj, &pages_dwg(&demo, &[page]).unwrap(), "a", 0, DxfOptions::default()).unwrap();
    let b = import_drawing(&mut prj, crate::dxf::pages_dxf(&demo, &[page]).as_bytes(), "b", 0, DxfOptions::default()).unwrap();
    assert_eq!(a.lines, b.lines);
    assert_eq!(prj.pages.len(), 3);
}

#[test]
fn files_that_are_no_dwg_are_refused() {
    assert!(!is_dwg(b"0\nSECTION\n"));
    assert!(!is_dwg(b"AC1"));
    assert!(to_dxf(b"hello").unwrap_err().contains("DWG"));
    assert!(to_dxf(b"AC1018 broken").is_err());
    let mut prj = Project::default();
    assert!(import_page(&mut prj, b"AC1015\0\0\0\0\0", "x", 0, DxfOptions::default()).is_err());
    assert_eq!(prj.pages.len(), 1);
}

/// A DWG drawing with one text, its texts written in the code page `code_page`.
fn dwg_with_text(text: &str, code_page: &str) -> Vec<u8> {
    let dxf = format!("0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\n0\n10\n10\n20\n10\n40\n2.5\n1\n{text}\n0\nENDSEC\n0\nEOF\n");
    let mut doc = DxfReader::from_reader(Cursor::new(dxf.into_bytes())).unwrap().read().unwrap();
    doc.version = VERSION;
    doc.header.code_page = code_page.into();
    DwgWriter::write_to_vec(&doc).unwrap()
}

#[test]
fn texts_of_a_dwg_keep_their_characters() {
    // In the code page, and beyond it (written as \U+03A9).
    let dwg = dwg_with_text(r"Ferrule 0.75 mm\U+00B2, 10 \U+03A9", "ANSI_1252");
    let mut prj = Project::default();
    let r = import_page(&mut prj, &dwg, "x", 0, DxfOptions::default()).unwrap();
    assert!(prj.pages[r.page].texts.iter().any(|t| t.text == "Ferrule 0.75 mm², 10 Ω"), "{:?}", prj.pages[r.page].texts);
    // A drawing of another code page.
    let dwg = dwg_with_text(r"\U+041A\U+043B\U+0435\U+043C\U+043C\U+0430", "ANSI_1251");
    let dxf = to_dxf(&dwg).unwrap();
    assert!(dxf.contains("\nКлемма\n") && !dxf.contains('\u{FFFD}'), "{dxf}");
}

/// The layouts of a drawing besides model space with the number of their entities.
fn layouts(doc: &CadDocument) -> Vec<(String, usize, f64, f64)> {
    let mut out: Vec<(i16, String, usize, f64, f64)> = doc
        .objects
        .values()
        .filter_map(|o| match o {
            ObjectType::Layout(l) if l.name != "Model" => {
                let n = doc.block_records.iter().find(|b| b.handle == l.block_record).map_or(0, |b| b.entity_handles.len());
                Some((l.tab_order, l.name.clone(), n, l.paper_width, l.paper_height))
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|l| l.0);
    out.into_iter().map(|(_, name, n, w, h)| (name, n, w, h)).collect()
}

#[test]
fn pages_as_sheets() {
    let demo = demo_project();
    let an = crate::analysis::Analysis::with_builtin(&demo);
    let pages = [0, k1_page(&demo)];
    let doc = sheets(&demo, &an, &pages, Symbols::Blocks).unwrap();
    // A layout per page with its paper and the entities of the page; model space empty.
    let names: Vec<String> = pages.iter().map(|i| layout_name(&crate::structure::page_full_name(&demo.pages[*i]), &[])).collect();
    let got = layouts(&doc);
    assert_eq!(got.iter().map(|l| l.0.clone()).collect::<Vec<_>>(), names);
    let page = |i: usize| DxfReader::from_reader(Cursor::new(crate::dxf::pages_dxf(&demo, &[i]).into_bytes())).unwrap().read().unwrap().model_space_entities().count();
    for (l, i) in got.iter().zip(pages) {
        let (w, h) = crate::frame::of_page(&demo, i).size();
        assert_eq!((l.2, l.3), (f64::from(w), f64::from(h)));
        assert!(l.1 >= page(i) && page(i) > 20, "{l:?}");
    }
    assert_eq!(doc.model_space_entities().count(), 0);
    assert!(doc.layers.contains("OEC_WIRES") && doc.layers.contains("OEC_FRAME"));
    // Written as DXF and DWG of AutoCAD 2004, the layouts come back.
    let dxf = sheets_dxf(&demo, &an, &pages, Symbols::Blocks).unwrap();
    assert!(dxf.contains("AC1018") && dxf.contains("AcDbLayout"));
    let back = DxfReader::from_reader(Cursor::new(dxf.into_bytes())).unwrap().read().unwrap();
    assert_eq!(layouts(&back).iter().map(|l| (l.0.clone(), l.1)).collect::<Vec<_>>(), got.iter().map(|l| (l.0.clone(), l.1)).collect::<Vec<_>>());
    // Millimetres, metric, opened on the first layout.
    assert_eq!((back.header.insertion_units, back.header.measurement, back.header.show_model_space), (4, 1, false));
    let dwg = sheets_dwg(&demo, &an, &pages, Symbols::Blocks).unwrap();
    assert!(dwg.starts_with(b"AC1018"));
    let back = DwgReader::from_stream(Cursor::new(dwg)).read().unwrap();
    assert_eq!(layouts(&back).iter().map(|l| l.0.clone()).collect::<Vec<_>>(), names);
    assert_eq!((back.header.insertion_units, back.header.measurement, back.header.show_model_space), (4, 1, false));
}

#[test]
fn the_exports_write_sheets_on_request() {
    let demo = demo_project();
    let an = crate::analysis::Analysis::with_builtin(&demo);
    let export = |name: &str, sheets: bool| {
        let e = crate::exporters::builtin().into_iter().find(|e| e.name == name).unwrap();
        let args = serde_json::json!({ "sheets": sheets });
        (e.run)(&demo, &an, &crate::params::Args(args.as_object().unwrap())).unwrap()
    };
    let (crate::ext::Export::Text(sheets), crate::ext::Export::Text(side_by_side)) = (export("dxf", true), export("dxf", false)) else { panic!() };
    assert!(sheets.contains("AC1018") && side_by_side.contains("AC1009"));
    assert!(matches!(export("dwg", true), crate::ext::Export::Binary(b) if b.starts_with(b"AC1018")));
}

#[test]
fn layout_names_are_valid_and_unique() {
    assert_eq!(layout_name("=A1+CAB1/3", &[]), "_A1+CAB1_3");
    assert_eq!(layout_name("Model", &[]), "Model (2)");
    assert_eq!(layout_name("1", &["1".to_string()]), "1 (2)");
    assert_eq!(layout_name(" ", &[]), "Page");
}

#[test]
fn sheets_keep_characters_beyond_ascii() {
    let demo = demo_project();
    let an = crate::analysis::Analysis::with_builtin(&demo);
    let page = (0..demo.pages.len()).find(|&i| crate::dxf::pages_dxf(&demo, &[i]).contains(r"mm\U+00B2")).expect("a page with mm²");
    // In the DXF as \U+XXXX, which means the same in any code page.
    let dxf = sheets_dxf(&demo, &an, &[page], Symbols::Blocks).unwrap();
    assert!(dxf.is_ascii() && dxf.contains(r"mm\U+00B2") && !dxf.contains("U+FFFD"));
    // In the DWG in its code page: read back, the characters are there.
    assert!(to_dxf(&sheets_dwg(&demo, &an, &[page], Symbols::Blocks).unwrap()).unwrap().contains("mm²"));
}

/// The block references of a drawing with the tags of their attributes and values.
fn references(doc: &CadDocument) -> Vec<(String, Vec<(String, String)>)> {
    doc.entities()
        .filter_map(|e| match e {
            EntityType::Insert(i) => Some((i.block_name.clone(), i.attributes.iter().map(|a| (a.tag.clone(), a.value.clone())).collect())),
            _ => None,
        })
        .collect()
}

/// Whether a block reference shows the tag `tag`.
fn shows(references: &[(String, Vec<(String, String)>)], tag: &str) -> bool {
    references.iter().any(|(_, attributes)| attributes.iter().any(|(t, v)| t == "TAG" && v.contains(tag)))
}

#[test]
fn symbols_stay_blocks_in_dwg_and_sheets() {
    let demo = demo_project();
    let an = crate::analysis::Analysis::with_builtin(&demo);
    let page = k1_page(&demo);
    // Side by side: the blocks and their references with the attributes.
    let back = DwgReader::from_stream(Cursor::new(pages_dwg(&demo, &[page]).unwrap())).read().unwrap();
    let refs = references(&back);
    assert!(refs.len() > 5 && refs.iter().all(|(b, _)| b.starts_with("OEC_") && back.block_records.contains(b)), "{refs:?}");
    assert!(shows(&refs, "-K1"));
    // Sheets: every block once, its references in the layouts, also in the DWG.
    let doc = sheets(&demo, &an, &[0, page], Symbols::Blocks).unwrap();
    let blocks: Vec<&str> = doc.block_records.iter().map(|b| b.name.as_str()).filter(|n| n.starts_with("OEC_")).collect();
    assert!(!blocks.is_empty());
    assert!(references(&doc).iter().all(|(b, _)| blocks.contains(&b.as_str())) && shows(&references(&doc), "-K1"));
    assert!(doc.block_records.iter().filter(|b| blocks.contains(&b.name.as_str())).all(|b| !b.entity_handles.is_empty()));
    let back = DwgReader::from_stream(Cursor::new(sheets_dwg(&demo, &an, &[0, page], Symbols::Blocks).unwrap())).read().unwrap();
    assert_eq!(references(&back), references(&doc));
    let dxf = sheets_dxf(&demo, &an, &[0, page], Symbols::Blocks).unwrap();
    let back = DxfReader::from_reader(Cursor::new(dxf.into_bytes())).unwrap().read().unwrap();
    assert_eq!(references(&back), references(&doc));
    // Exploded: no blocks.
    assert!(references(&sheets(&demo, &an, &[page], Symbols::Exploded).unwrap()).is_empty());
}

#[test]
fn the_exports_explode_symbols_on_request() {
    let demo = demo_project();
    let an = crate::analysis::Analysis::with_builtin(&demo);
    let page = crate::structure::page_full_name(&demo.pages[k1_page(&demo)]);
    let export = |args: serde_json::Value| {
        let e = crate::exporters::builtin().into_iter().find(|e| e.name == "dxf").unwrap();
        let crate::ext::Export::Text(dxf) = (e.run)(&demo, &an, &crate::params::Args(args.as_object().unwrap())).unwrap() else { panic!() };
        dxf
    };
    for sheets in [false, true] {
        assert!(export(serde_json::json!({ "page": page, "sheets": sheets })).contains("\nINSERT\n"));
        assert!(!export(serde_json::json!({ "page": page, "sheets": sheets, "exploded": true })).contains("\nINSERT\n"));
    }
}
