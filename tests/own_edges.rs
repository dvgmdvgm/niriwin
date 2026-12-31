//! **One arrangement under every skin** (ADR 0024), below the pixels: an edge, a widget, an option or a drawer
//! set under one skin is there under every other; only the windows' opacity is a skin's own. What an old file
//! kept for a skin (ADR 0022) is folded in once. And the options of the widget kinds, one table for all.

use niriwin::model::bar_widgets::{self as bw, Ask, Kind, Widget, Zone, KINDS, OPTIONS};
use niriwin::model::config::Config;
use niriwin::model::drawers::Kind as Drawer;
use niriwin::model::settings::{edit, save, Value};
use niriwin::model::shell_config::{EdgeState, Side, WidgetEdit, DRAWERS_KINDS, WIDGETS};
use niriwin::model::skin::{Skin, SKINS};

fn wearing(skin: Skin, mut cfg: Config) -> Config {
    cfg.frame.skin = skin;
    cfg
}

fn put(cfg: &mut Config, op: WidgetEdit) {
    assert!(edit(cfg, WIDGETS, &Value::Widget(op)));
}

#[test]
fn what_is_arranged_under_one_skin_stands_under_every_other() {
    for skin in SKINS {
        let mut cfg = wearing(skin, Config::default());
        assert!(edit(&mut cfg, "shell.left.state", &Value::Chosen("band")));
        assert!(edit(&mut cfg, "shell.left.thickness", &Value::Text("64".into())));
        assert!(edit(&mut cfg, "shell.left.left-middle", &Value::Text("toggle-mute".into())));
        put(&mut cfg, WidgetEdit::Insert { kind: Kind::Sysmon, edge: Side::Left, zone: Zone::Center, position: None });
        put(&mut cfg, WidgetEdit::PlaceDrawer { drawer: Drawer::Dashboard, edge: Side::Left, zone: Zone::Right });
        let made = cfg.shell_settings();
        let e = made.edge(Side::Left);
        assert_eq!((e.state, e.thickness, e.widgets.len()), (EdgeState::Band, Some(64.0), 1), "{skin:?}");
        for other in SKINS {
            assert_eq!(wearing(other, cfg.clone()).shell_settings(), made, "made under {skin:?}, seen under {other:?}");
        }
    }
}

#[test]
fn no_skin_brings_a_widget_or_a_drawer_of_its_own() {
    let bare = Config::parse("[shell.top]\nstate = \"off\"\n");
    for skin in SKINS {
        let worn = wearing(skin, bare.clone()).worn();
        assert!(worn.edges.iter().all(|e| !e.state.is_on()), "{skin:?}");
        assert!(KINDS.iter().all(|k| !worn.placed(*k)), "{skin:?}");
        assert!(worn.drawers.iter().all(|d| !d.on), "{skin:?}");
    }
}

#[test]
fn a_drawer_taken_away_is_off_under_every_skin() {
    let at = DRAWERS_KINDS.iter().position(|d| *d == Drawer::Session).unwrap();
    let mut cfg = wearing(Skin::Stickers, Config::default());
    put(&mut cfg, WidgetEdit::PlaceDrawer { drawer: Drawer::Session, edge: Side::Bottom, zone: Zone::Left });
    assert!(cfg.worn().edge(Side::Bottom).state.is_on(), "it needs an edge to come out of");
    put(&mut cfg, WidgetEdit::RemoveDrawer(Drawer::Session));
    for skin in SKINS {
        assert!(!wearing(skin, cfg.clone()).worn().drawers[at].on, "{skin:?}");
    }
}

/// The file of a version that kept edges for each skin: those of the skin that is on fill what `[shell]` leaves
/// unsaid, nothing is reported as unknown, and a save writes the one form.
#[test]
fn an_old_files_edges_of_a_skin_are_folded_in_once() {
    let text = "[shell]\nskin = \"drops\"\n[shell.top]\nthickness = 40\n[shell.drops]\ninactive-opacity = 80\nlauncher = true\n\
        [shell.drops.top]\nthickness = 50\nwidgets = [ { kind = \"keyboard\", zone = \"left\" } ]\n[shell.drops.right]\nstate = \"rim\"\n[shell.shade.left]\nstate = \"band\"\n";
    let cfg = Config::parse(text);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let s = cfg.shell_settings();
    assert_eq!(s.edge(Side::Top).thickness, Some(40.0), "[shell] had the word");
    assert_eq!(s.edge(Side::Top).widgets.iter().map(|w| w.kind).collect::<Vec<_>>(), [Kind::Keyboard]);
    assert_eq!((s.edge(Side::Right).state, s.edge(Side::Left).state), (EdgeState::Rim, EdgeState::Off), "a skin that is not on is not asked");
    assert!(s.drawers[1].on);
    let out = save(&cfg, text).expect("written");
    let back = Config::parse(&out);
    assert!(back.diagnostics.is_empty(), "{:?}\n{out}", back.diagnostics);
    assert_eq!(back.shell_settings(), s, "{out}");
    assert_eq!(back.opacity().1, 80, "{out}");
    assert!(!out.contains("shell.drops.top") && !out.contains("shell.shade.left"), "{out}");
    assert_eq!(save(&back, &out).as_deref(), Some(&*out), "a second save changes nothing");
}

/// The windows' opacity goes with the skin: Amber's is `[window]`, every other has its own until the user says.
#[test]
fn each_skin_has_its_own_window_opacity() {
    let base = Config::parse("[window]\nactive-opacity = 95\ninactive-opacity = 100\n");
    assert_eq!(base.opacity(), (95, 100));
    let glass = wearing(Skin::Glass, base.clone());
    assert_eq!(glass.opacity().0, 100, "text stays readable");
    assert!(glass.opacity().1 < 90, "glass is seen through");
    assert_eq!(wearing(Skin::Stickers, base.clone()).opacity(), (100, 100), "paper is not");
    let mut set = glass;
    assert!(edit(&mut set, "window.inactive-opacity", &Value::Text("70".into())));
    assert_eq!(set.opacity(), (100, 70));
    assert_eq!(wearing(Skin::Amber, set).opacity(), (95, 100), "Amber's is untouched");
}

// ---- the options of a kind ----

/// Every value every option takes, set through the one door, is written, read back the same and shown the same.
#[test]
fn every_option_of_every_kind_goes_to_the_file_and_back() {
    for o in OPTIONS {
        let values: Vec<String> = match o.ask {
            Ask::Choice(w) => w.iter().map(|w| w.to_string()).collect(),
            Ask::Switch => vec!["true".into(), "false".into()],
            Ask::Number(lo, hi, _) => vec![lo.to_string(), hi.to_string()],
        };
        assert_eq!(Widget::new(o.kind, Zone::Left).option(o.key), o.default, "{:?} {}", o.kind, o.key);
        for v in values {
            let mut cfg = Config::parse("[shell.top]\nwidgets = []\n");
            put(&mut cfg, WidgetEdit::Insert { kind: o.kind, edge: Side::Top, zone: Zone::Left, position: None });
            put(&mut cfg, WidgetEdit::SetOption { index: 0, key: o.key, value: v.clone() });
            let text = save(&cfg, "").expect("written");
            let back = Config::parse(&text);
            assert!(back.diagnostics.is_empty(), "{:?} {} = {v}: {:?}\n{text}", o.kind, o.key, back.diagnostics);
            assert_eq!(back.shell_settings().edge(Side::Top).widgets[0].option(o.key), v, "{:?} {}\n{text}", o.kind, o.key);
        }
    }
}

#[test]
fn an_option_takes_no_value_and_no_kind_that_is_not_its_own() {
    let mut w = Widget::new(Kind::Workspaces, Zone::Left);
    let was = w.clone();
    assert!(!w.set_option("names", "some") && !w.set_option("workspaces", "11") && !w.set_option("date", "true") && !w.set_option("nope", "all"));
    assert_eq!(w, was);
    let bad = Config::parse("[shell.top]\nwidgets = [ { kind = \"clock\", zone = \"left\", names = \"all\" }, { kind = \"workspaces\", zone = \"left\", icons = \"few\" } ]\n");
    assert_eq!(bad.diagnostics.len(), 2, "{:?}", bad.diagnostics);
}

/// The names and the icons, each on all workspaces, on the active one, or on none, whatever the skin.
#[test]
fn a_workspaces_widget_says_where_names_and_icons_stand() {
    let of = |text: &str| Config::parse(&format!("[shell.top]\nwidgets = [ {{ kind = \"workspaces\", zone = \"left\"{text} }} ]\n")).shell_settings().edge(Side::Top).widgets[0].clone();
    let plain = of("");
    assert!(["names", "icons"].iter().all(|k| plain.shows_on(k, true) && plain.shows_on(k, false)));
    let w = of(", names = \"active\", icons = \"none\"");
    assert_eq!((w.shows_on("names", true), w.shows_on("names", false)), (true, false));
    assert_eq!((w.shows_on("icons", true), w.shows_on("icons", false)), (false, false));
}

/// Every kind can be found in the builder's library, with a word on what it is.
#[test]
fn every_kind_lies_on_a_shelf_of_the_library() {
    for k in KINDS {
        assert!(k.shelf() < bw::SHELVES.len() && !k.about().is_empty() && !k.title().is_empty(), "{k:?}");
    }
    assert!(!Kind::Tasks.hidden_when().is_empty(), "a widget that may show nothing says so on its card");
}
