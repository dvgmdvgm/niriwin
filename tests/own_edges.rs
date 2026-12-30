//! **Every shell keeps its own edges, drawers and window opacity** (ADR 0022), below the pixels: the
//! tables `[shell.<skin>]`, the one edit door that writes them, and that no shell touches another's.

use niriwin::model::bar_widgets::{Kind, Zone};
use niriwin::model::config::Config;
use niriwin::model::drawers::Kind as Drawer;
use niriwin::model::settings::{edit, save, Value};
use niriwin::model::shell_config::{EdgeState, Side, WidgetEdit, DRAWERS_KINDS, RESET_SHELL, WIDGETS};
use niriwin::model::skin::{Skin, SKINS};

fn wearing(skin: Skin, mut cfg: Config) -> Config {
    cfg.frame.skin = skin;
    cfg
}

fn own() -> impl Iterator<Item = Skin> {
    SKINS.into_iter().filter(|k| k.own())
}

fn put(cfg: &mut Config, op: WidgetEdit) {
    assert!(edit(cfg, WIDGETS, &Value::Widget(op)));
}

#[test]
fn an_edge_added_in_one_shell_is_that_shells_alone() {
    let user = Config::parse("[shell.top]\nwidgets = [ { kind = \"clock\", zone = \"left\" } ]\n[shell.left]\nstate = \"rim\"\n");
    for skin in own() {
        let mut cfg = wearing(skin, user.clone());
        assert!(!cfg.shell_settings().edge(Side::Left).state.is_on(), "{skin:?} begins without the user's rim");
        assert!(edit(&mut cfg, "shell.left.state", &Value::Chosen("band")));
        assert!(edit(&mut cfg, "shell.left.thickness", &Value::Text("64".into())));
        put(&mut cfg, WidgetEdit::Insert { kind: Kind::Sysmon, edge: Side::Left, zone: Zone::Center, position: None });
        let worn = cfg.worn();
        let e = worn.edge(Side::Left);
        assert_eq!((e.state, e.thickness, e.widgets.len()), (EdgeState::Band, Some(64.0), 1), "{skin:?}");
        for other in SKINS.into_iter().filter(|o| *o != skin) {
            let s = wearing(other, cfg.clone()).shell_settings();
            assert_eq!(s, wearing(other, user.clone()).shell_settings(), "{skin:?} touched {other:?}");
        }
    }
}

#[test]
fn a_shells_own_band_takes_widgets_and_can_be_put_away() {
    for skin in own() {
        let (top, bottom) = skin.bands();
        let home = if top > 0.0 { Side::Top } else { Side::Bottom };
        let mut cfg = wearing(skin, Config::default());
        assert!(cfg.shell_settings().edge(home).widgets.is_empty(), "{skin:?} draws its own things itself");
        put(&mut cfg, WidgetEdit::Insert { kind: Kind::Keyboard, edge: home, zone: Zone::Right, position: None });
        let worn = cfg.worn();
        assert_eq!(worn.edge(home).widgets.iter().map(|w| w.kind).collect::<Vec<_>>(), [Kind::Keyboard]);
        assert_eq!(worn.edge(home).thickness, Some(top.max(if top > 0.0 { 0.0 } else { bottom })));
        assert!(worn.placed(Kind::Tray), "{skin:?} still reads what it shows itself");
        // Thinner than what stands on it, it would leave windows under the shell.
        assert!(edit(&mut cfg, &format!("shell.{}.thickness", home.word()), &Value::Text("5".into())));
        assert_eq!(cfg.worn().edge(home).thickness, worn.edge(home).thickness);
        assert!(edit(&mut cfg, &format!("shell.{}.state", home.word()), &Value::Chosen("off")));
        assert!(!cfg.worn().edge(home).state.is_on());
    }
}

#[test]
fn a_drawer_stands_where_it_was_put_and_goes_back_to_the_shells_own_form() {
    let at = |k| DRAWERS_KINDS.iter().position(|d| *d == k).unwrap();
    for skin in own() {
        let mut cfg = wearing(skin, Config::default());
        let d = cfg.worn().drawers[at(Drawer::Dashboard)];
        assert!(d.on && d.own, "{skin:?}: its own form");
        put(&mut cfg, WidgetEdit::PlaceDrawer { drawer: Drawer::Dashboard, edge: Side::Left, zone: Zone::Center });
        let d = cfg.worn().drawers[at(Drawer::Dashboard)];
        assert_eq!((d.on, d.own, d.edge), (true, false, Side::Left));
        assert!(cfg.worn().edge(Side::Left).state.is_on(), "it needs an edge to come out of");
        put(&mut cfg, WidgetEdit::RemoveDrawer(Drawer::Dashboard));
        assert!(cfg.worn().drawers[at(Drawer::Dashboard)].own);
        put(&mut cfg, WidgetEdit::RemoveDrawer(Drawer::Dashboard));
        assert!(!cfg.worn().drawers[at(Drawer::Dashboard)].on, "and then off");
        // The one it has no form for.
        put(&mut cfg, WidgetEdit::PlaceDrawer { drawer: Drawer::Utilities, edge: Side::Right, zone: Zone::Right });
        assert!(cfg.worn().drawers[at(Drawer::Utilities)].on);
        assert!(!wearing(Skin::Amber, cfg).shell_settings().drawers.iter().any(|d| d.on), "{skin:?} left Amber's alone");
    }
}

#[test]
fn a_save_keeps_every_shells_tables_and_reads_back_the_same() {
    let mut cfg = Config::parse("[window]\ninactive-opacity = 90\n[shell.top]\nthickness = 38\n");
    for skin in own() {
        cfg = wearing(skin, cfg);
        put(&mut cfg, WidgetEdit::Insert { kind: Kind::Clock, edge: Side::Right, zone: Zone::Left, position: None });
        assert!(edit(&mut cfg, "shell.right.state", &Value::Chosen("band")));
        assert!(edit(&mut cfg, "shell.right.left-middle", &Value::Text("toggle-mute".into())));
        put(&mut cfg, WidgetEdit::PlaceDrawer { drawer: Drawer::Osd, edge: Side::Right, zone: Zone::Center });
        assert!(edit(&mut cfg, "window.inactive-opacity", &Value::Text("77".into())));
    }
    let text = save(&cfg, "[shell.top]\nthickness = 38 # mine\n").expect("written");
    let back = Config::parse(&text);
    assert!(back.diagnostics.is_empty(), "{:?}\n{text}", back.diagnostics);
    assert!(text.contains("# mine"), "{text}");
    for skin in SKINS {
        let (a, b) = (wearing(skin, cfg.clone()), wearing(skin, back.clone()));
        assert_eq!(a.shell_settings(), b.shell_settings(), "{skin:?}\n{text}");
        assert_eq!(a.opacity(), b.opacity(), "{skin:?}\n{text}");
    }
    assert_eq!(save(&back, &text).as_deref(), Some(&*text), "a second save changes nothing");
}

#[test]
fn a_reset_puts_back_the_shell_that_is_on_and_no_other() {
    let mut cfg = Config::default();
    for skin in [Skin::Notch, Skin::Shade] {
        cfg = wearing(skin, cfg);
        assert!(edit(&mut cfg, "shell.left.state", &Value::Chosen("band")));
    }
    assert!(edit(&mut cfg, RESET_SHELL, &Value::Pressed));
    assert!(!cfg.shell_settings().edge(Side::Left).state.is_on());
    assert!(wearing(Skin::Notch, cfg).shell_settings().edge(Side::Left).state.is_on());
}

/// The windows' opacity goes with the shell: Amber's is `[window]`, every other shell has its own until
/// the user says.
#[test]
fn each_shell_has_its_own_window_opacity() {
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
