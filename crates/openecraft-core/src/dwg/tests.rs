use super::*;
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
    // As a DXF file the texts stay in the code page the file declares.
    let file = dxf_bytes(&dwg).unwrap();
    assert!(std::str::from_utf8(&file).is_err());
    assert!(file.windows(9).any(|w| w == b"ANSI_1251") && file.windows(6).any(|w| w == b"\xCA\xEB\xE5\xEC\xEC\xE0"));
    assert!(dxf_text(&file).contains("\nКлемма"));
}

/// A DXF file of the version `version` in the code page `code_page`, with one text.
fn legacy_dxf(version: &str, code_page: &str, text: &[u8]) -> Vec<u8> {
    let mut dxf = format!("0\r\nSECTION\r\n2\r\nHEADER\r\n9\r\n$ACADVER\r\n1\r\n{version}\r\n9\r\n$DWGCODEPAGE\r\n3\r\n{code_page}\r\n0\r\nENDSEC\r\n").into_bytes();
    dxf.extend_from_slice(b"0\r\nSECTION\r\n2\r\nENTITIES\r\n0\r\nTEXT\r\n8\r\n0\r\n10\r\n10\r\n20\r\n10\r\n40\r\n2.5\r\n1\r\n");
    dxf.extend_from_slice(text);
    dxf.extend_from_slice(b"\r\n0\r\nENDSEC\r\n0\r\nEOF\r\n");
    dxf
}

#[test]
fn texts_of_a_dxf_of_a_code_page_keep_their_characters() {
    let mut prj = Project::default();
    let r = import_drawing(&mut prj, &legacy_dxf("AC1018", "ANSI_1252", b"Ferrule 0.75 mm\xB2"), "x", 0, DxfOptions::default()).unwrap();
    assert!(prj.pages[r.page].texts.iter().any(|t| t.text == "Ferrule 0.75 mm²"), "{:?}", prj.pages[r.page].texts);
    assert!(dxf_text(&legacy_dxf("AC1018", "ANSI_1251", b"\xCA\xEB\xE5\xEC\xEC\xE0")).contains("\nКлемма\r\n"));
    // UTF-8 files stay UTF-8 whatever their header says, and so do files of AutoCAD 2007 on.
    assert!(dxf_text(&legacy_dxf("AC1018", "ANSI_1252", "mm²".as_bytes())).contains("\nmm²\r\n"));
    assert!(dxf_text(&legacy_dxf("AC1021", "ANSI_1252", b"mm\xB2")).contains("\nmm\u{FFFD}\r\n"));
}
