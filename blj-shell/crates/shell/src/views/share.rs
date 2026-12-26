//! Inline AirDrop-style Quick Share panel opened from the bar or Quick Settings.
use crate::state::*;
use crate::ui::*;
use blj_shell_compose::{Align, TextStyle};
use blj_shell_core::i18n::tr;
use blj_shell_core::{rect, Rect};

pub const W: f32 = 384.0;
const PAD: f32 = 16.0;
const HEAD_H: f32 = 36.0;
const HEAD_GAP: f32 = 10.0;
const STATUS_H: f32 = 38.0;
const STATUS_GAP: f32 = 8.0;
const NOTE_H: f32 = 34.0;
const NOTE_GAP: f32 = 8.0;
const SEC_H: f32 = 26.0;
const DROP_H: f32 = 64.0;
const FILE_ROW_H: f32 = 44.0;
const TARGET_H: f32 = 54.0;
const INFO_TARGET_H: f32 = 48.0;

const OS_NOTE: &str = "Windows Nearby Share & Google Quick Share open their native device picker on send due to OS API isolation.";

fn status_msg(st: &State) -> Option<&str> {
    st.share_status.as_ref().map(|(m, _)| m.as_str()).filter(|m| !m.is_empty())
}

fn body_height(st: &State) -> f32 {
    let files_h = if st.shared_files.is_empty() { DROP_H } else { st.shared_files.len() as f32 * FILE_ROW_H };
    let phone_h = if st.share_targets.phone_link.is_some() { TARGET_H } else { INFO_TARGET_H };
    let bt_h = st.share_targets.bluetooth.len() as f32 * TARGET_H;
    let google_h = if st.share_targets.google_quick_share.is_some() { TARGET_H } else { INFO_TARGET_H };
    SEC_H + files_h + 10.0 + SEC_H + phone_h + bt_h + TARGET_H + google_h
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let status = if status_msg(st).is_some() { STATUS_H + STATUS_GAP } else { 0.0 };
    let h = PAD * 2.0 + HEAD_H + HEAD_GAP + status + body_height(st) + NOTE_GAP + NOTE_H;
    (W, h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);

    // Header: Back, Title, Refresh targets, Add files
    let mut h = a.cut_top(HEAD_H);
    a.cut_top(HEAD_GAP);
    ui.icon_button(h.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::Open(What::Quick(Quick::Main)));
    h.cut_left(8.0);
    let add = ui.icon_button(h.cut_right(34.0).center(32.0, 32.0), g::ADD, tr("Add files"), Act::Share(ShareAct::PickFiles));
    add.tip = Some(tr("Add files").into());
    h.cut_right(4.0);
    let refresh = ui.icon_button(h.cut_right(34.0).center(32.0, 32.0), g::RESTART, tr("Refresh targets"), Act::Share(ShareAct::RefreshTargets));
    refresh.tip = Some(tr("Refresh targets").into());
    h.cut_right(6.0);
    ui.text(tr("Quick Share"), h, 15.0, 600, c.text);

    // Status banner
    if let Some(msg) = status_msg(st) {
        let banner = a.cut_top(STATUS_H);
        a.cut_top(STATUS_GAP);
        ui.p.fill(banner, 12.0, c.accent.alpha(0.16));
        ui.p.stroke(banner, 12.0, 1.0, c.accent.alpha(0.35));
        let mut b = banner.inset(10.0, 4.0);
        ui.p.icon(g::INFO, b.cut_left(16.0), 13.0, c.accent);
        b.cut_left(8.0);
        let mh = ui.p.shared().measure(msg, 11.5, 400, Some(b.w)).1.min(b.h);
        ui.p.text(msg, b.center(b.w, mh + 1.0), TextStyle { size: 11.5, weight: 400, align: Align::Left, color: c.text, wrap: true });
    }

    // Bottom OS limitation note
    let note = a.cut_bottom(NOTE_H);
    a.cut_bottom(NOTE_GAP);
    ui.para(tr(OS_NOTE), note.inset(2.0, 0.0), 11.0, c.faint);

    ui.out.body = Some((a, body_height(st)));
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();

    // Queued / Dropped Files Section
    let mut sec = a.cut_top(SEC_H).inset(2.0, 0.0);
    if !st.shared_files.is_empty() {
        let clear = tr("Clear");
        let cw = ui.p.measure(clear, 11.5, 600) + 18.0;
        ui.button(sec.cut_right(cw).center(cw, 22.0), None, clear, Kind::Normal, Act::Share(ShareAct::ClearFiles));
    }
    let heading = if st.shared_files.is_empty() {
        tr("Queued files").to_string()
    } else {
        format!("{} ({})", tr("Queued files"), st.shared_files.len())
    };
    ui.text(&heading, sec, 12.0, 600, c.dim);

    if st.shared_files.is_empty() {
        let drop_r = a.cut_top(DROP_H).inset(0.0, 2.0);
        ui.p.fill(drop_r, 14.0, c.well);
        ui.p.stroke(drop_r, 14.0, 1.0, c.line);
        let msg = tr("Drop files onto the bar or click + to queue files");
        ui.spot(drop_r, msg, 14.0, Act::Share(ShareAct::PickFiles));
        if ui.p.sees(drop_r) {
            let mut d = drop_r.inset(14.0, 8.0);
            ui.p.icon(g::SHARE, d.cut_left(24.0), 17.0, c.accent);
            d.cut_left(10.0);
            let mh = ui.p.shared().measure(msg, 12.0, 400, Some(d.w)).1.min(d.h);
            ui.p.text(msg, d.center(d.w, mh + 1.0), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
        }
    } else {
        for (idx, path) in st.shared_files.iter().enumerate() {
            let row = a.cut_top(FILE_ROW_H).inset(0.0, 2.0);
            let visible = ui.p.sees(row);
            if visible {
                ui.p.fill(row, 12.0, c.card);
            }
            let mut r = row.inset(10.0, 0.0);
            let path_str = path.to_string_lossy();
            ui.picture(&IconRef::File(path_str.as_ref().to_string()), r.cut_left(24.0).center(22.0, 22.0));
            r.cut_left(10.0);
            let rm = ui.icon_button(r.cut_right(28.0).center(26.0, 26.0), g::CLOSE, tr("Remove"), Act::Share(ShareAct::RemoveFile(idx)));
            rm.tip = Some(tr("Remove").into());
            r.cut_right(4.0);
            if visible {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(path_str.as_ref());
                let size_str = std::fs::metadata(path)
                    .ok()
                    .filter(|m| m.is_file())
                    .map(|m| bytes(m.len()))
                    .unwrap_or_else(|| tr("File").to_string());
                ui.text(name, rect(r.x, r.y + 4.0, r.w, 17.0), 12.5, 600, c.text);
                ui.text(&size_str, rect(r.x, r.y + 21.0, r.w, 15.0), 11.0, 400, c.dim);
            }
        }
    }

    // Available Target Devices Section
    a.cut_top(10.0);
    ui.text(tr("Available devices"), a.cut_top(SEC_H).inset(2.0, 0.0), 12.0, 600, c.dim);

    if let Some(phone) = &st.share_targets.phone_link {
        let status = if phone.connected { tr("Connected") } else { tr("Paired") };
        let sub = if phone.battery.is_empty() {
            format!("Phone Link · {status}")
        } else {
            format!("Phone Link · {status} · {}", phone.battery)
        };
        target_card(ui, a.cut_top(TARGET_H).inset(0.0, 2.0), g::CELLPHONE, &phone.name, &sub, phone.connected, Some(tr("Send")), Act::Share(ShareAct::SendPhoneLink));
    } else {
        info_card(ui, a.cut_top(INFO_TARGET_H).inset(0.0, 2.0), g::CELLPHONE, tr("Phone Link (not paired)"), tr("Pair your phone in Windows Phone Link"), None);
    }

    for bt in &st.share_targets.bluetooth {
        let badge = if bt.connected { tr("Connected") } else { tr("Paired") };
        target_card(ui, a.cut_top(TARGET_H).inset(0.0, 2.0), g::BLUETOOTH, &bt.name, "Bluetooth", bt.connected, Some(badge), Act::Share(ShareAct::SendBluetooth(bt.name.clone())));
    }

    target_card(
        ui,
        a.cut_top(TARGET_H).inset(0.0, 2.0),
        g::SHARE,
        tr("Windows Nearby Share"),
        if st.share_targets.windows_nearby { tr("Open native Windows share sheet") } else { tr("Windows share sheet") },
        st.share_targets.windows_nearby,
        Some(tr("Send")),
        Act::Share(ShareAct::SendWindowsNearby),
    );

    if st.share_targets.google_quick_share.is_some() {
        target_card(ui, a.cut_top(TARGET_H).inset(0.0, 2.0), g::CAST, tr("Google Quick Share"), tr("Android & Chromebook"), true, Some(tr("Send")), Act::Share(ShareAct::SendGoogleQuickShare));
    } else {
        info_card(ui, a.cut_top(INFO_TARGET_H).inset(0.0, 2.0), g::CAST, tr("Google Quick Share"), tr("Android & Chromebook"), Some(tr("Not installed")));
    }
}

#[allow(clippy::too_many_arguments)]
fn target_card(ui: &mut Ui, r: Rect, glyph: char, title: &str, sub: &str, lit: bool, badge: Option<&str>, act: Act) {
    let c = ui.c;
    ui.p.fill(r, 14.0, c.card);
    let s = ui.spot(r, &format!("{title}: {sub}"), 14.0, act);
    s.tip = Some(tr("Click to send queued files").into());
    if !ui.p.sees(r) {
        return;
    }

    let mut row = r.inset(11.0, 0.0);
    let icon = row.cut_left(34.0).center(34.0, 34.0);
    ui.p.circle(icon.cx(), icon.cy(), 17.0, if lit { c.accent.alpha(0.24) } else { c.track });
    ui.p.icon(glyph, icon, 15.0, if lit { c.accent } else { c.text });
    row.cut_left(10.0);

    ui.p.icon(g::RIGHT, row.cut_right(16.0), 11.0, c.dim);
    if let Some(b) = badge {
        row.cut_right(6.0);
        let bw = ui.p.measure(b, 10.8, 600) + 14.0;
        let pill = row.cut_right(bw).center(bw, 20.0);
        ui.p.fill(pill, 10.0, if lit { c.accent.alpha(0.22) } else { c.track });
        ui.center(b, pill, 10.8, 600, if lit { c.accent } else { c.dim });
        row.cut_right(8.0);
    }

    ui.text(title, rect(row.x, row.cy() - 17.0, row.w, 18.0), 13.0, 600, c.text);
    ui.text(sub, rect(row.x, row.cy() + 1.0, row.w, 15.0), 11.0, 400, c.dim);
}

fn info_card(ui: &mut Ui, r: Rect, glyph: char, title: &str, sub: &str, hint: Option<&str>) {
    let c = ui.c;
    if !ui.p.sees(r) {
        return;
    }
    ui.p.fill(r, 14.0, c.well);
    let mut row = r.inset(11.0, 0.0);
    let icon = row.cut_left(32.0).center(32.0, 32.0);
    ui.p.circle(icon.cx(), icon.cy(), 16.0, c.track);
    ui.p.icon(glyph, icon, 14.0, c.faint);
    row.cut_left(10.0);
    if let Some(h) = hint {
        let hw = ui.p.measure(h, 11.0, 500) + 12.0;
        let pill = row.cut_right(hw).center(hw, 20.0);
        ui.p.fill(pill, 10.0, c.track);
        ui.center(h, pill, 11.0, 500, c.faint);
        row.cut_right(8.0);
    }
    ui.text(title, rect(row.x, row.cy() - 16.0, row.w, 17.0), 12.5, 500, c.dim);
    ui.text(sub, rect(row.x, row.cy() + 1.0, row.w, 15.0), 11.0, 400, c.faint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn size_grows_with_files_targets_and_status_and_clamps_to_screen() {
        let look = blj_shell_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None };
        let mut st = State::new(Default::default(), look);
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };

        let empty = size(&st, ctx);
        assert_eq!(empty.0, W);

        st.shared_files.push(PathBuf::from("C:\\temp\\a.png"));
        st.shared_files.push(PathBuf::from("C:\\temp\\b.pdf"));
        st.share_status = Some(("Sent 2 files".into(), Instant::now()));
        let populated = size(&st, ctx);
        assert!(populated.1 > empty.1);

        let tiny_ctx = Ctx { apps: 10, monitor: 1, w: 1280.0, h: 320.0 };
        assert!(size(&st, tiny_ctx).1 <= tiny_ctx.h - 24.0);
    }
}
