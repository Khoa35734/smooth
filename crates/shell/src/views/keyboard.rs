//! Keyboard layout and input method picker popover.
use crate::state::*;
use crate::ui::*;
use smooth_core::ime::{can_remove, filter_available};
use smooth_core::{rect, Rect};

const PAD: f32 = 18.0;
const W: f32 = 336.0;
const ROW: f32 = 52.0;
const ADD_ROW: f32 = 50.0;
const BADGE_W: f32 = 42.0;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let max = (ctx.h - 90.0).max(200.0);
    if st.adding_input {
        return (W, 430.0f32.min(max));
    }
    let rows = st.inputs.len().clamp(1, 6) as f32;
    (W, (PAD * 2.0 + 34.0 + 6.0 + rows * ROW + 10.0 + 34.0).min(max))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(30.0);
    a.cut_top(6.0);
    let foot = a.cut_bottom(34.0);
    a.cut_bottom(10.0);

    if !st.adding_input {
        let add_label = tr("Add");
        let add_w = ui.p.measure(add_label, 13.0, 600) + 40.0;
        ui.button(head.cut_right(add_w), Some(g::ADD), add_label, Kind::Normal, Act::OpenAddInput(true));
        ui.text(tr("Keyboard"), head, 15.0, 600, c.text);
        ui.button(foot, None, tr("Language settings"), Kind::Normal, Act::Url("ms-settings:regionlanguage".into()));
        let total = st.inputs.len().max(1) as f32 * ROW;
        ui.out.body = Some((a, total));
    } else {
        let back = head.cut_left(30.0);
        ui.icon_button(back, g::BACK, tr("Back"), Act::OpenAddInput(false));
        head.cut_left(6.0);
        ui.text(tr("Add a keyboard"), head, 15.0, 600, c.text);
        let search = a.cut_top(36.0);
        a.cut_top(8.0);
        ui.field(search, Field::Keyboard, tr("Search keyboards"), Some(g::SEARCH), 13.0);
        ui.button(foot, None, tr("Language settings"), Kind::Normal, Act::Url("ms-settings:regionlanguage".into()));
        if st.available_inputs.is_empty() && st.inputs_busy {
            ui.empty(a, g::KEYBOARD, tr("Loading…"), "");
        } else {
            let count = filter_available(&st.available_inputs, &st.inputs, st.draft(Field::Keyboard)).len();
            if count == 0 {
                ui.empty(a, g::KEYBOARD, tr("No keyboards found"), "");
            } else {
                ui.out.body = Some((a, count as f32 * ADD_ROW));
            }
        }
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();

    if !st.adding_input {
        if st.inputs.is_empty() {
            ui.empty(a, g::KEYBOARD, tr("No keyboards found"), "");
            return;
        }
        let removable = can_remove(&st.inputs);
        for im in &st.inputs {
            let r = a.cut_top(ROW).inset(0.0, 3.0);
            ui.p.fill(r, 12.0, if im.active { c.accent.alpha(0.22) } else { c.card });

            let (select_r, remove_r) = if removable {
                let mut inner = r;
                let del = inner.cut_right(38.0).center(30.0, 30.0);
                (inner, Some(del))
            } else {
                (r, None)
            };

            let mut q = select_r.inset(10.0, 0.0);
            badge(ui, q.cut_left(BADGE_W).center(BADGE_W, 26.0), &im.code, im.active);
            q.cut_left(10.0);
            if im.active {
                ui.p.icon(g::CHECK, q.cut_right(20.0), 13.0, c.accent);
            }
            let sub = if im.layout.is_empty() { "" } else { &im.layout };
            if sub.is_empty() {
                ui.text(&im.language, q, 13.0, if im.active { 600 } else { 400 }, c.text);
            } else {
                ui.text(&im.language, rect(q.x, q.y + 6.0, q.w, 18.0), 13.0, if im.active { 600 } else { 400 }, c.text);
                ui.text(sub, rect(q.x, q.y + 24.0, q.w, 16.0), 11.5, 400, c.dim);
            }

            let label = smooth_core::ime::display_label(&im.language, &im.layout);
            ui.spot(select_r, &label, 12.0, Act::SelectInput(im.id.clone())).role = Role::Radio(im.active);

            if let Some(del) = remove_r {
                let del_label = format!("{} {}", tr("Remove"), label);
                let b = ui.icon_button(del, g::DELETE, &del_label, Act::RemoveInput(im.id.clone()));
                b.tip = Some(tr("Remove").into());
            }
        }
    } else {
        let items = filter_available(&st.available_inputs, &st.inputs, st.draft(Field::Keyboard));
        for item in items {
            let r = a.cut_top(ADD_ROW).inset(0.0, 2.0);
            let mut q = r.inset(10.0, 0.0);
            badge(ui, q.cut_left(BADGE_W).center(BADGE_W, 26.0), &item.code, false);
            q.cut_left(10.0);
            ui.p.icon(g::ADD, q.cut_right(20.0), 13.0, c.dim);
            if item.layout.is_empty() {
                ui.text(&item.language, q, 13.0, 400, c.text);
            } else {
                ui.text(&item.language, rect(q.x, q.y + 6.0, q.w, 18.0), 13.0, 500, c.text);
                ui.text(&item.layout, rect(q.x, q.y + 24.0, q.w, 16.0), 11.5, 400, c.dim);
            }
            let label = smooth_core::ime::display_label(&item.language, &item.layout);
            ui.spot(r, &label, 12.0, Act::AddInput(item.id.clone()));
        }
    }
}

fn badge(ui: &mut Ui, r: Rect, code: &str, active: bool) {
    let c = ui.c;
    ui.p.fill(r, 8.0, if active { c.accent.alpha(0.24) } else { c.card });
    ui.center(code, r, 11.5, 700, if active { c.accent } else { c.dim });
}

fn tr(s: &'static str) -> &'static str {
    smooth_core::i18n::tr(s)
}
