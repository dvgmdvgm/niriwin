//! **The launcher drawer** (caelestia's `modules/launcher`, the video's bottom drawer): the
//! search field at the bottom, up to seven results above it with the chosen one
//! highlighted, `>` for the action palette. What is listed and how it ranks is
//! `model::launcher`; the programs and their icons are `shell::apps`.

use crate::model::frame::Box2;
use crate::model::launcher::{self as l, ActionId, Item};
use crate::shell::frame::gfx::{self, Align, Face};
use crate::shell::frame::paint::Ctx;
use crate::shell::frame::{Hit, State};

const ITEM_H: f32 = 57.0;
const GAP: f32 = 8.0;
const FIELD_H: f32 = 44.0;
const PAD: f32 = 16.0;
const WIDTH: f32 = 630.0;

/// The rows for the query as it stands.
pub fn rows(st: &State) -> Vec<Item> {
    let apps = crate::shell::apps::apps();
    let counts = crate::shell::apps::counts();
    l::items(&apps, &counts, &st.launcher.query, st.settings.dangerous, st.settings.skin.launcher().0)
}

pub fn count(st: &State) -> usize {
    rows(st).len()
}

pub fn size(st: &State, s: f32) -> (f32, f32) {
    size_of(count(st), s)
}

/// The drawer's size with nothing listed.
pub fn closed_size(s: f32) -> (f32, f32) {
    size_of(0, s)
}

fn size_of(n: usize, s: f32) -> (f32, f32) {
    let n = n.max(1) as f32;
    let list = n * ITEM_H + (n - 1.0) * GAP;
    (WIDTH * s, (PAD + list + 12.0 + FIELD_H + PAD) * s)
}

pub fn paint(ctx: &mut Ctx, st: &mut State, r: Box2) {
    let c = ctx.c;
    let rows = rows(st);
    let apps = crate::shell::apps::apps();
    // The field.
    let field = Box2::new(r.l + ctx.px(PAD), r.b - ctx.px(PAD + FIELD_H), r.r - ctx.px(PAD), r.b - ctx.px(PAD));
    gfx::fill_rrect(ctx.kit, field, field.h() / 2.0, c.surface_container, 1.0);
    ctx.icon("search", field.l + ctx.px(22.0), (field.t + field.b) / 2.0, 13.5, c.on_surface_variant);
    let f = ctx.font(Face::Sans, 12.0, 400);
    let text_box = Box2::new(field.l + ctx.px(44.0), field.t, field.r - ctx.px(44.0), field.b);
    if st.launcher.query.is_empty() {
        ctx.text("Type \">\" for commands", text_box, f, Align::Start, c.on_surface_variant);
    } else {
        ctx.text(&st.launcher.query, text_box, f, Align::Start, c.on_surface);
    }
    // The caret, blinking with the second.
    let (tw, _) = gfx::measure(ctx.kit, &st.launcher.query, f);
    if (ctx.now / 530.0) as i64 % 2 == 0 {
        let x = text_box.l + tw.min(text_box.w()) + ctx.px(1.0);
        gfx::fill_rrect(ctx.kit, Box2::new(x, field.t + ctx.px(12.0), x + ctx.px(1.5), field.b - ctx.px(12.0)), 0.0, c.on_surface, 1.0);
    }
    if !st.launcher.query.is_empty() {
        let cx = field.r - ctx.px(22.0);
        let cb = Box2::new(cx - ctx.px(14.0), field.t + ctx.px(8.0), cx + ctx.px(14.0), field.b - ctx.px(8.0));
        ctx.state_layer(cb, ctx.px(14.0), &Hit::LauncherClear);
        ctx.icon("close", cx, (field.t + field.b) / 2.0, 12.5, c.on_surface_variant);
        ctx.hit(cb, Hit::LauncherClear);
    }
    // The list, growing upward from the field.
    let n = rows.len();
    let item = ctx.px(ITEM_H);
    let gap = ctx.px(GAP);
    let bottom = field.t - ctx.px(12.0);
    let top = bottom - (n.max(1) as f32 * item + (n.max(1) as f32 - 1.0) * gap);
    let pad = ctx.px(PAD);
    let row_box = move |i: usize| Box2::new(r.l + pad, top + (item + gap) * i as f32, r.r - pad, top + (item + gap) * i as f32 + item);
    if n == 0 {
        let b = row_box(0);
        ctx.icon("manage_search", (b.l + b.r) / 2.0 - ctx.px(60.0), (b.t + b.b) / 2.0, 18.0, c.on_surface_variant);
        ctx.text("No results", Box2::new(b.l + ctx.px(40.0), b.t, b.r, b.b), ctx.font(Face::Sans, 13.0, 500), Align::Center, c.on_surface_variant);
        return;
    }
    // The highlight glides to the chosen row.
    let sel = st.launcher.selected.min(n - 1);
    let sy = st.launcher.sel_anim.at(ctx.now).clamp(0.0, (n - 1) as f64) as f32;
    let hb = Box2::new(r.l + ctx.px(PAD), top + (item + gap) * sy, r.r - ctx.px(PAD), top + (item + gap) * sy + item);
    gfx::fill_rrect(ctx.kit, hb, ctx.px(16.0), c.on_surface, 0.08);
    let _ = sel;
    let name_f = ctx.font(Face::Sans, 12.5, 400);
    let desc_f = ctx.font(Face::Sans, 10.5, 400);
    for (i, it) in rows.iter().enumerate() {
        let b = row_box(i);
        ctx.state_layer(b, ctx.px(16.0), &Hit::LauncherItem(i));
        let icon_c = (b.l + ctx.px(32.0), (b.t + b.b) / 2.0);
        let (name, desc) = match it {
            Item::App(k) => {
                let app = &apps[*k];
                let px = (ctx.px(44.0)).round() as u32;
                let size = ctx.px(40.0);
                let d = Box2::new(icon_c.0 - size / 2.0, icon_c.1 - size / 2.0, icon_c.0 + size / 2.0, icon_c.1 + size / 2.0);
                match crate::shell::apps::icon(&app.id, px) {
                    Some((w, h, pxs)) => gfx::image(ctx.kit, &format!("app:{}:{px}", app.id), w, h, &pxs, d, 1.0, None),
                    None => ctx.icon("apps", icon_c.0, icon_c.1, 20.0, c.on_surface_variant),
                }
                (app.name.clone(), app.detail.clone())
            }
            Item::Action(a) => {
                ctx.icon(a.icon(), icon_c.0, icon_c.1, 20.0, c.on_surface);
                (a.name().to_string(), a.description().to_string())
            }
            Item::Calc(res) => {
                ctx.icon("function", icon_c.0, icon_c.1, 20.0, c.on_surface);
                match res {
                    Ok(v) => (l::format(*v), "Enter copies the result".to_string()),
                    Err(e) => (e.clone(), "Not a calculation yet".to_string()),
                }
            }
        };
        let tx = b.l + ctx.px(64.0);
        if desc.is_empty() {
            ctx.text(&name, Box2::new(tx, b.t, b.r - ctx.px(12.0), b.b), name_f, Align::Start, c.on_surface);
        } else {
            ctx.text(&name, Box2::new(tx, b.t + ctx.px(6.0), b.r - ctx.px(12.0), b.t + ctx.px(30.0)), name_f, Align::Start, c.on_surface);
            ctx.text(&desc, Box2::new(tx, b.t + ctx.px(29.0), b.r - ctx.px(12.0), b.t + ctx.px(50.0)), desc_f, Align::Start, c.outline);
        }
        ctx.hit(b, Hit::LauncherItem(i));
    }
}

/// Enter, or a click on row `i`: launch the program, run the action, apply the choice.
pub fn choose(i: Option<usize>) {
    let (item, query) = {
        let st = crate::shell::frame::state();
        let rows = rows(&st);
        let i = i.unwrap_or(st.launcher.selected).min(rows.len().saturating_sub(1));
        (rows.get(i).cloned(), st.launcher.query.clone())
    };
    let Some(item) = item else { return };
    match item {
        Item::App(k) => {
            let apps = crate::shell::apps::apps();
            if let Some(a) = apps.get(k) {
                crate::shell::apps::launch(&a.id);
            }
            crate::shell::frame::close_all();
        }
        Item::Action(a) => {
            if let Some(q) = a.rewrite() {
                let mut st = crate::shell::frame::state();
                st.launcher.query = q;
                st.launcher.selected = 0;
                drop(st);
                crate::shell::frame::repaint_all();
                return;
            }
            crate::shell::frame::close_all();
            match a {
                ActionId::Lock => {
                    crate::shell::sources::power(crate::shell::sources::PowerVerb::Lock);
                }
                ActionId::Sleep => {
                    std::thread::spawn(|| crate::shell::sources::power(crate::shell::sources::PowerVerb::Sleep));
                }
                ActionId::Settings => {
                    crate::shell::config_ui::open();
                }
                ActionId::Shutdown => crate::shell::frame::drawers_paint::session_do(1),
                ActionId::Reboot => crate::shell::frame::drawers_paint::session_do(3),
                ActionId::Logout => crate::shell::frame::drawers_paint::session_do(0),
                _ => {}
            }
        }
        Item::Calc(Ok(v)) => {
            crate::shell::config_ui::copy_text(&l::format(v));
            crate::shell::frame::close_all();
        }
        Item::Calc(Err(_)) => {}
    }
    let _ = query;
}
