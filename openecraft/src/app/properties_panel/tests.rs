use super::*;

#[test]
fn device_tag_field_applies_a_complete_tag_once() {
    let here = Dt { function: "A1".into(), ..Default::default() };
    // Typed relative to the page: the page structure completes it.
    assert_eq!(tag_edit("-K2", "=A1-K1", &here, false), TagEdit::Move("=A1-K2".into()));
    assert_eq!(tag_edit(" -K2 ", "=A1-K1", &here, false), TagEdit::Move("=A1-K2".into()));
    // The same device, Esc and an empty field change nothing.
    assert_eq!(tag_edit("-K1", "=A1-K1", &here, false), TagEdit::Keep);
    assert_eq!(tag_edit("-K2", "=A1-K1", &here, true), TagEdit::Keep);
    assert_eq!(tag_edit("", "=A1-K1", &here, false), TagEdit::Keep);
    assert_eq!(tag_edit("  ", "", &here, false), TagEdit::Keep);
    // Another structure typed in full is kept.
    assert_eq!(tag_edit("=B2-K1", "=A1-K1", &here, false), TagEdit::Move("=B2-K1".into()));
}

#[test]
fn device_tag_note_warns_of_an_empty_tag() {
    let here = Dt::default();
    let idx = Index::default();
    assert!(tag_note_of("", "-K1", &here, &idx).is_some_and(|(_, error)| error));
    assert!(tag_note_of("-K1", "-K1", &here, &idx).is_none());
    assert!(tag_note_of("-K9", "-K1", &here, &idx).is_some_and(|(_, error)| !error));
}

#[test]
fn connection_point_fields_fit_their_designations() {
    // One connection point (a device connection point): as wide as the other fields,
    // wider for a longer designation.
    assert_eq!(pin_field_width(40.0, true, 60.0), 120.0);
    assert_eq!(pin_field_width(150.0, true, 60.0), 162.0);
    // Several: short pins keep the narrow fields of the rows of four, longer ones
    // grow with their text up to a quarter of the row, never below two characters.
    assert_eq!(pin_field_width(12.0, false, 100.0), 32.0);
    assert_eq!(pin_field_width(45.0, false, 100.0), 57.0);
    assert_eq!(pin_field_width(300.0, false, 100.0), 100.0);
    assert_eq!(pin_field_width(45.0, false, 20.0), 32.0);
}

#[test]
fn a_long_designation_gets_a_field_wide_enough() {
    // `X4.24V` in the editor's body font is wider than the old fixed 32 points.
    let ctx = egui::Context::default();
    let mut width = 0.0;
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        width = ui.painter().layout_no_wrap("X4.24V".into(), font, egui::Color32::WHITE).size().x;
    })
    .drop_without_applying_deltas();
    assert!(width > 20.0, "{width}");
    assert!(pin_field_width(width, false, 100.0) >= width + 12.0 && pin_field_width(width, true, 100.0) >= 120.0);
}
