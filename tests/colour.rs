//! **Colour values** (`.scratch/shelf-columns/issues/04`): the parser behind the Colors column.

use niriwin::model::bar::{shelf_card, ShelfGroup};
use niriwin::model::colour::parse;
use niriwin::model::events::LoadItem;

fn near(text: &str, want: [u8; 4], tol: u8) {
    let got = parse(text).unwrap_or_else(|| panic!("{text} should parse"));
    assert!(got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= tol), "{text}: {got:?} vs {want:?}");
}

#[test]
fn hex_in_all_four_lengths_any_case() {
    assert_eq!(parse("#f97316"), Some([249, 115, 22, 255]));
    assert_eq!(parse("#F97316"), Some([249, 115, 22, 255]));
    assert_eq!(parse("#fa0"), Some([255, 170, 0, 255]));
    assert_eq!(parse("#fa08"), Some([255, 170, 0, 136]));
    assert_eq!(parse("#11223344"), Some([17, 34, 51, 68]));
    assert_eq!(parse("  #fff\n"), Some([255, 255, 255, 255]));
}

#[test]
fn rgb_forms_and_alpha() {
    assert_eq!(parse("rgb(10, 20, 30)"), Some([10, 20, 30, 255]));
    assert_eq!(parse("RGB(10 20 30)"), Some([10, 20, 30, 255]));
    assert_eq!(parse("rgba(10,20,30,0.5)"), Some([10, 20, 30, 128]));
    assert_eq!(parse("rgb(10 20 30 / 50%)"), Some([10, 20, 30, 128]));
    assert_eq!(parse("rgb(100% 0% 0%)"), Some([255, 0, 0, 255]));
    assert_eq!(parse("rgb(300, 0, 0)"), Some([255, 0, 0, 255]));
}

#[test]
fn hsl_hwb_and_cmyk() {
    assert_eq!(parse("hsl(173, 80%, 40%)"), Some([20, 184, 165, 255]));
    assert_eq!(parse("HSLA(173deg 80% 40% / 0.5)"), Some([20, 184, 165, 128]));
    assert_eq!(parse("hsl(0.5turn 80% 40%)"), parse("hsl(180 80% 40%)"));
    assert_eq!(parse("hwb(0 0% 0%)"), Some([255, 0, 0, 255]));
    assert_eq!(parse("hwb(0 50% 50%)"), Some([128, 128, 128, 255]));
    assert_eq!(parse("cmyk(0%, 100%, 100%, 0%)"), Some([255, 0, 0, 255]));
    assert_eq!(parse("cmyk(0 0 0 1 / 0.5)"), Some([0, 0, 0, 128]));
}

#[test]
fn lab_lch_oklab_oklch_convert_and_clamp() {
    near("oklch(0.66 0.2118 354.3)", [237, 73, 154, 255], 1);
    near("oklch(1 0 0)", [255, 255, 255, 255], 1);
    near("oklab(0 0 0)", [0, 0, 0, 255], 0);
    near("lab(100% 0 0)", [255, 255, 255, 255], 1);
    near("lab(50% 0 0)", [119, 119, 119, 255], 2);
    near("lab(44.36% 36.05 -59.99)", [118, 84, 205, 255], 3);
    near("lch(50 0 0 / 0.5)", [119, 119, 119, 128], 2);
    assert!(parse("oklch(0.7 0.4 150)").is_some(), "out of gamut clamps, it does not fail");
}

#[test]
fn not_a_whole_valid_colour_is_not_a_colour() {
    for t in ["#ggg", "#ff", "#fffff", "rgb(1,2)", "rgb(1,2,3,4,5)", "rgb(1,2,x)", "make it #fff please", "red", "hsl(1 2% 3%) now", "rgb(1,2,3", "#fff #000", "rgb(nan 0 0)", ""] {
        assert_eq!(parse(t), None, "{t:?}");
    }
}

#[test]
fn a_colour_text_files_under_colors_and_is_still_that_text() {
    let load = LoadItem::Text("  oklch(0.66 0.2118 354.3) ".into());
    let c = shelf_card(1, &load);
    assert_eq!((c.group, c.swatch.is_some()), (ShelfGroup::Colors, true));
    assert_eq!(c.name, "oklch(0.66 0.2118 354.3) ");
    let plain = shelf_card(2, &LoadItem::Text("make it #fff please".into()));
    assert_eq!((plain.group, plain.swatch), (ShelfGroup::Text, None));
}
