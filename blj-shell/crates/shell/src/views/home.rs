//! The pill's main panel: music, timer, things kept, the day.
use super::bar::{greeting, music_color};
use crate::state::*;
use crate::ui::*;
use blj_shell_compose::Align;
use blj_shell_core::date::{countdown, minutes};
use blj_shell_core::i18n::{capital, long_date, tr};
use blj_shell_core::stash::StashKind;
use blj_shell_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const LIST: f32 = 186.0;
pub(crate) const VIZ_HEIGHT: f32 = 44.0;
const WAVE_MAX_H: f32 = 28.0;
const WAVE_SAMPLES: usize = 28;

fn tabs(st: &State) -> Vec<Tab> {
    let h = &st.cfg.home;
    [(h.stash, Tab::Stash), (h.todo, Tab::Todo), (h.notifications, Tab::Notes)].into_iter().filter(|t| t.0).map(|t| t.1).collect()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    let t = tabs(st);
    t.iter().copied().find(|x| *x == st.tab).or(t.first().copied())
}
fn playlist_rows(st: &State, max_w: f32) -> usize {
    if st.cfg.home.spotify_playlists.is_empty() {
        return 0;
    }
    let mut rows = 1usize;
    let mut x = 0.0f32;
    for (name, _) in &st.cfg.home.spotify_playlists {
        // Approximate pill width matching draw: icon + label + horizontal padding.
        let w = (name.chars().count() as f32 * 6.8 + 34.0).min(max_w);
        if x > 0.0 && x + w > max_w {
            rows += 1;
            x = 0.0;
        }
        x += w + 6.0;
    }
    rows
}
fn recent_count(st: &State) -> usize {
    let Some(t) = &st.track else { return 0 };
    st.recent_tracks
        .iter()
        .filter(|(title, artist, _)| !(title == t.title.trim() && artist == &t.artist))
        .take(4)
        .count()
}
fn drawer_height(st: &State) -> f32 {
    if !st.media_expanded {
        return 0.0;
    }
    let inner_w = W - PAD * 2.0 - 24.0;
    let p_rows = playlist_rows(st, inner_w);
    let playlists_h = 22.0 + if p_rows == 0 { 20.0 } else { p_rows as f32 * 24.0 + (p_rows - 1) as f32 * 6.0 };
    let r_rows = recent_count(st).max(1);
    let recent_h = 22.0 + r_rows as f32 * 22.0;
    // Separator (1 + 10 + 10) + playlists + gap (10) + recent
    21.0 + playlists_h + 10.0 + recent_h
}
fn session_switcher_height(st: &State) -> f32 {
    if st.players.len() > 1 {
        26.0
    } else {
        0.0
    }
}
fn media_height(st: &State) -> f32 {
    186.0 + session_switcher_height(st) + drawer_height(st)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let h = &st.cfg.home;
    let mut y = PAD + 50.0 + 12.0;
    if h.media && st.track.is_some() {
        y += media_height(st) + 10.0;
    }
    if tab(st).is_some() {
        y += 36.0 + 10.0 + LIST + PAD;
    } else {
        y += PAD - 10.0;
    }
    (W, y.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(12.0);
    let set = head.cut_right(36.0);
    ui.icon_button(set.center(34.0, 34.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General)));
    if let Some(r) = st.update.newer() {
        let b = head.cut_right(36.0).center(30.0, 30.0);
        ui.p.fill(b, 15.0, c.accent.alpha(0.18));
        ui.p.icon(g::DOWNLOAD, b, 14.0, c.accent);
        ui.spot(b, &tr("Update to {}").replace("{}", &r.version.to_string()), 15.0, Act::Open(What::Update));
        head.cut_right(8.0);
    }
    let time = st.clock(minutes(st.now));
    let w = ui.p.measure(&time, 30.0, 600) + 6.0;
    ui.right(&time, head.cut_right(w), 30.0, 600, c.text);
    head.cut_right(10.0);
    ui.text(&greeting(st), rect(head.x, head.y + 2.0, head.w, 26.0), 19.0, 600, c.text);
    ui.text(&capital(&long_date(st.today())), rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    if h.media && st.track.is_some() {
        media(ui, a.cut_top(media_height(st)));
        a.cut_top(10.0);
    }
    if let Some(on) = tab(st) {
        let items: Vec<_> = tabs(st)
            .into_iter()
            .map(|t| {
                let (name, n) = match t {
                    Tab::Stash => (tr("Stash"), 0),
                    Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                    Tab::Notes => (tr("Notifications"), st.unread()),
                };
                (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
            })
            .collect();
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
        let mut list = a.cut_top(LIST);
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        }
        let rows = rows(st, on);
        if rows == 0 {
            match on {
                Tab::Stash => ui.empty(list, g::STASH, tr("Nothing here yet"), tr("What you copy waits here for you")),
                Tab::Todo => ui.empty(list, g::TODO, tr("All done"), tr("Write down what you must not forget")),
                Tab::Notes if st.notes_denied => {
                    ui.empty(rect(list.x, list.y, list.w, list.h - 40.0), g::BELL, tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"));
                    let b = rect(list.cx() - 80.0, list.bottom() - 44.0, 160.0, 32.0);
                    ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-notifications".into()));
                }
                Tab::Notes => ui.empty(list, g::BELL, tr("No notifications"), tr("Enjoy the quiet")),
            }
        } else {
            let extra = if on == Tab::Todo { 0.0 } else { 34.0 };
            ui.out.body = Some((list, rows as f32 * row_height(on) + extra));
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = (edge1 - edge0).max(1e-5);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth window taper across `x0..=x1`, easing to `0.0` at both `x0` and `x1`.
fn wave_taper(x: f32, x0: f32, x1: f32) -> f32 {
    let played_w = (x1 - x0).max(0.0);
    if played_w <= 1e-4 {
        return 0.0;
    }
    let u = (x - x0).clamp(0.0, played_w);
    let ramp = (played_w * 0.5).min(14.0);
    smoothstep(0.0, ramp, u) * smoothstep(0.0, ramp, played_w - u)
}

struct WaveLayerSpec {
    max_h: f32,
    quiet_floor: f32,
    freq1: f32,
    freq2: f32,
    drift_ratio: f32,
    offset1: f32,
    offset2: f32,
    alpha: f32,
}

const WAVE_LAYERS: [WaveLayerSpec; 3] = [
    // Layer 1 (Back): Bass — tallest (up to 28 px), widest (2-3 hills), slowest drift
    WaveLayerSpec { max_h: WAVE_MAX_H, quiet_floor: 0.11, freq1: 2.35, freq2: 2.35 * 0.618_034, drift_ratio: -0.73, offset1: 0.0, offset2: 1.1, alpha: 0.46 },
    // Layer 2 (Middle): Mids — medium (~21 px), 3-5 hills, medium drift
    WaveLayerSpec { max_h: 21.0, quiet_floor: 0.12, freq1: 4.10, freq2: 4.10 * 0.618_034, drift_ratio: -0.81, offset1: 0.7, offset2: 2.3, alpha: 0.54 },
    // Layer 3 (Front): Treble — shortest (~15 px), 5-7 ripples, fastest drift
    WaveLayerSpec { max_h: 15.0, quiet_floor: 0.13, freq1: 6.20, freq2: 6.20 * 0.618_034, drift_ratio: -0.67, offset1: 1.9, offset2: 3.4, alpha: 0.62 },
];

/// Sample `WAVE_SAMPLES` stack-allocated `(x, height)` points across `[bar_x, playhead_x]`
/// for layer `layer_idx` (`0..3`), keeping spatial frequencies anchored to `bar_x..bar_x+bar_w`.
fn sample_wave_layer(
    bar_x: f32,
    bar_w: f32,
    playhead_x: f32,
    layer_idx: usize,
    band: f32,
    phase: f32,
    envelope: f32,
) -> [(f32, f32); WAVE_SAMPLES] {
    let spec = &WAVE_LAYERS[layer_idx.min(2)];
    let x0 = bar_x;
    let x1 = playhead_x.clamp(x0, bar_x + bar_w.max(0.0));
    let span = (x1 - x0).max(0.0);
    let w = bar_w.max(1.0);
    let env = envelope.clamp(0.0, 1.0);
    let b = band.clamp(0.0, 1.0);
    let amp = spec.max_h * (spec.quiet_floor + (1.0 - spec.quiet_floor) * b) * env;
    let mut pts = [(x0, 0.0f32); WAVE_SAMPLES];
    let denom = (WAVE_SAMPLES - 1).max(1) as f32;
    for (i, slot) in pts.iter_mut().enumerate() {
        let u_played = i as f32 / denom;
        let x = x0 + span * u_played;
        let x_frac = ((x - bar_x) / w).clamp(0.0, 1.0);
        let w1 = 0.5 + 0.5 * (x_frac * spec.freq1 * std::f32::consts::TAU + phase + spec.offset1).sin();
        let w2 = 0.5 + 0.5 * (x_frac * spec.freq2 * std::f32::consts::TAU + phase * spec.drift_ratio + spec.offset2).sin();
        let shape = (0.60 * w1 + 0.40 * w2).clamp(0.0, 1.0);
        let taper = if i == 0 || i + 1 == WAVE_SAMPLES { 0.0 } else { wave_taper(x, x0, x1) };
        let h = (amp * shape * taper).clamp(0.0, spec.max_h);
        *slot = (x, h);
    }
    pts
}

fn active_player_key(players: &[blj_shell_platform::media::Player], t: &blj_shell_platform::media::Track) -> Option<u64> {
    players
        .iter()
        .find(|p| p.playing == t.playing && p.app.eq_ignore_ascii_case(&t.app))
        .or_else(|| players.iter().find(|p| p.app.eq_ignore_ascii_case(&t.app)))
        .map(|p| p.key)
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    // One UI 9 Now Bar glass card with subtle flowing blue/orange/yellow neon aura
    ui.p.fill_gradient(
        r,
        18.0,
        &[
            (0.0, blj_shell_core::color::rgb(0x38BDF8).alpha(0.18)),
            (0.5, tint.alpha(0.20)),
            (1.0, blj_shell_core::color::rgb(0xFB923C).alpha(0.12)),
        ],
        true,
    );
    let mut card_a = r.inset(12.0, 12.0);

    // 1. Hero Album Artwork with overlaid title, artist & album details
    let hero = card_a.cut_top(74.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, hero, 14.0, 1.0),
        None => {
            ui.p.fill(hero, 14.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), hero.center(40.0, 40.0));
        }
    }
    // Dark glass scrim over artwork bottom so overlaid text is always crisp
    ui.p.fill_gradient(
        hero,
        14.0,
        &[
            (0.0, blj_shell_core::color::Color::BLACK.alpha(0.12)),
            (0.55, blj_shell_core::color::rgb(0x0A0C12).alpha(0.62)),
            (1.0, blj_shell_core::color::rgb(0x0A0C12).alpha(0.88)),
        ],
        true,
    );
    // Flowing neon bottom accent line along artwork edge
    if t.playing {
        let glow_line = rect(hero.x + 12.0, hero.bottom() - 2.0, hero.w - 24.0, 2.0);
        ui.p.fill_gradient(
            glow_line,
            1.0,
            &[
                (0.0, blj_shell_core::color::rgb(0x38BDF8).alpha(0.85)),
                (0.5, blj_shell_core::color::rgb(0xFB923C).alpha(0.85)),
                (1.0, blj_shell_core::color::rgb(0xFACC15).alpha(0.85)),
            ],
            false,
        );
    }

    let mut overlay = hero.inset(12.0, 8.0);
    if t.sources > 1 {
        let b = overlay.cut_right(28.0);
        let cast_r = rect(b.x, b.y, 26.0, 26.0);
        ui.p.circle(cast_r.cx(), cast_r.cy(), 13.0, blj_shell_core::color::Color::BLACK.alpha(0.48));
        ui.icon_button(cast_r, g::CAST, tr("Another player"), Act::Media(blj_shell_platform::media::Cmd::Other));
    }
    let white = blj_shell_core::color::Color::WHITE;
    let soft_white = blj_shell_core::color::Color::WHITE.alpha(0.80);
    let text_bot = rect(overlay.x, overlay.bottom() - 38.0, overlay.w, 38.0);
    ui.text(&t.title, rect(text_bot.x, text_bot.y, text_bot.w, 20.0), 14.5, 600, white);
    let artist = if t.artist.is_empty() { tr("Unknown artist") } else { t.artist.as_str() };
    let subtitle = if t.album.is_empty() { artist.to_string() } else { format!("{artist} · {}", t.album) };
    ui.text(&subtitle, rect(text_bot.x, text_bot.y + 19.0, text_bot.w, 17.0), 12.0, 400, soft_white);

    let colors = st.wave.colors();

    // Optional SMTC Multi-Session Switcher when more than 1 media session is active
    if st.players.len() > 1 {
        card_a.cut_top(4.0);
        let switcher_r = card_a.cut_top(22.0);
        let active_key = active_player_key(&st.players, t);
        let max_pw = ((switcher_r.w - 8.0) * 0.52).max(68.0);
        let greedy_shown = {
            let mut sx = switcher_r.x;
            let mut count = 0usize;
            for p in &st.players {
                let rem = switcher_r.right() - sx;
                if rem < 42.0 {
                    break;
                }
                let name = st.app_name(&p.app);
                let label = if name.is_empty() { p.app.as_str() } else { name.as_str() };
                let weight = if active_key == Some(p.key) { 600 } else { 500 };
                let natural = (ui.p.measure(label, 11.0, weight) + 24.0).clamp(50.0, max_pw);
                sx += natural.min(rem) + 6.0;
                count += 1;
            }
            count
        };
        let overflowed = st.players.len() >= 3 && greedy_shown < st.players.len();
        let limit_x = switcher_r.right() - if overflowed { 48.0 } else { 0.0 };
        let mut sx = switcher_r.x;
        let mut shown = 0usize;
        for p in &st.players {
            let rem = limit_x - sx;
            if rem < 42.0 {
                break;
            }
            let name = st.app_name(&p.app);
            let label = if name.is_empty() { p.app.as_str() } else { name.as_str() };
            let active = active_key == Some(p.key);
            let weight = if active { 600 } else { 500 };
            let natural = (ui.p.measure(label, 11.0, weight) + 24.0).clamp(50.0, max_pw);
            let pw = natural.min(rem);
            let pill = rect(sx, switcher_r.y, pw, switcher_r.h);
            let bg = if active { colors[0].alpha(0.22) } else { c.text.alpha(0.07) };
            ui.p.fill(pill, 11.0, bg);
            if active {
                ui.p.stroke(pill, 11.0, 1.0, colors[0].alpha(0.45));
            }
            let dot_col = if p.playing { c.good } else { c.faint };
            ui.p.circle(pill.x + 10.5, pill.cy(), 2.5, dot_col);
            ui.text(label, rect(pill.x + 17.0, pill.y, (pill.w - 23.0).max(8.0), pill.h), 11.0, weight, if active { c.text } else { c.dim });
            ui.spot(pill, label, 11.0, Act::Media(blj_shell_platform::media::Cmd::Select(p.key))).role = Role::Radio(active);
            sx += pw + 6.0;
            shown += 1;
        }
        if overflowed && shown < st.players.len() {
            let more = st.players.len() - shown;
            let rem = switcher_r.right() - sx;
            if rem >= 32.0 {
                let more_lbl = format!("+{more}");
                let cw = (ui.p.measure(&more_lbl, 11.0, 600) + 26.0).clamp(38.0, rem);
                let pill = rect(sx, switcher_r.y, cw, switcher_r.h);
                ui.p.fill(pill, 11.0, c.text.alpha(0.07));
                ui.p.icon(g::CAST, rect(pill.x + 6.0, pill.y, 14.0, pill.h), 10.5, c.dim);
                ui.text(&more_lbl, rect(pill.x + 21.0, pill.y, (pill.w - 25.0).max(8.0), pill.h), 11.0, 600, c.dim);
                ui.spot(pill, tr("Another player"), 11.0, Act::Media(blj_shell_platform::media::Cmd::Other));
            }
        }
    }

    // 2. Unified One UI 9 Live Audio Waveform Seek Bar
    card_a.cut_top(6.0);
    let viz_row = card_a.cut_top(VIZ_HEIGHT);
    let now = t.now();
    let v = if t.duration > 0.0 { (now / t.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let time_w = 38.0;
    let wave_r = if t.duration > 0.0 { rect(viz_row.x + time_w + 6.0, viz_row.y, (viz_row.w - time_w * 2.0 - 12.0).max(40.0), viz_row.h) } else { viz_row };
    let baseline_y = wave_r.bottom() - 8.0;
    if t.duration > 0.0 {
        let label_y = (baseline_y - 7.5).clamp(viz_row.y, viz_row.bottom() - 15.0);
        ui.text(&countdown(now as i64), rect(viz_row.x, label_y, time_w, 15.0), 11.0, 500, c.dim);
        ui.right(&countdown(t.duration as i64), rect(viz_row.right() - time_w, label_y, time_w, 15.0), 11.0, 500, c.dim);
    }
    let playhead_x = if t.duration > 0.0 { wave_r.x + wave_r.w * v } else { wave_r.right() };
    let track_top = baseline_y - 2.0;

    // Unplayed flat 4 px track (always flat)
    let unplayed_w = (wave_r.right() - playhead_x).max(0.0);
    if unplayed_w > 0.5 {
        ui.p.fill(rect(playhead_x, track_top, unplayed_w, 4.0), 2.0, c.text.alpha(0.24));
    }

    // 3-layer upward-only translucent rounded-hill waveform over 0 .. playhead_x
    let envelope = st.wave.envelope();
    if st.look.animations && envelope > 0.001 && playhead_x > wave_r.x + 2.0 {
        let bands = st.wave.bands();
        let phases = st.wave.phases();
        for layer in 0..3 {
            let pts = sample_wave_layer(wave_r.x, wave_r.w, playhead_x, layer, bands[layer], phases[layer], envelope);
            ui.p.fill_hills(wave_r.x, playhead_x, baseline_y, WAVE_MAX_H, &pts, colors[layer].alpha(WAVE_LAYERS[layer].alpha));
        }
    }

    // Played flat 4 px solid accent baseline
    let played_w = (playhead_x - wave_r.x).max(0.0);
    if played_w > 0.5 {
        ui.p.fill(rect(wave_r.x, track_top, played_w, 4.0), 2.0, colors[0]);
    }

    // Crisp glowing rounded playhead cap/pill
    if t.duration > 0.0 {
        let px = playhead_x.clamp(wave_r.x + 2.0, wave_r.right() - 2.0);
        if st.look.animations && t.playing {
            ui.p.fill(rect(px - 4.5, baseline_y - 6.5, 9.0, 13.0), 4.5, colors[0].alpha(0.30));
        }
        ui.p.fill(rect(px - 2.5, baseline_y - 4.0, 5.0, 8.0), 2.5, colors[0]);
        ui.p.fill(rect(px - 1.25, baseline_y - 2.5, 2.5, 5.0), 1.25, blj_shell_core::color::Color::WHITE.alpha(0.90));
    }

    if t.duration > 0.0 && t.can_seek {
        let s = ui.spot(wave_r, tr("Position"), 0.0, Act::Slide(Slide::Seek));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }

    // 3. Separated Circular Playback Controls with micro-interaction glow
    card_a.cut_top(4.0);
    let keys = card_a.cut_top(34.0);
    use blj_shell_platform::media::Cmd;
    let row = keys.center(256.0_f32.min(keys.w), 34.0);
    let bw = 28.0;
    let gap = ((row.w - 34.0 - 6.0 * bw) / 6.0).max(2.0);
    let mut x = row.x;
    let mut next_btn = |w: f32| {
        let r = rect(x, row.cy() - w / 2.0, w, w);
        x += w + gap;
        r
    };
    let pill_bg = c.text.alpha(0.08);

    // 1. Shuffle
    let shuf_r = next_btn(bw);
    let shuf_on = t.shuffle == Some(true);
    ui.p.circle(shuf_r.cx(), shuf_r.cy(), bw * 0.5, if shuf_on { blj_shell_core::color::rgb(0x38BDF8).alpha(0.22) } else { pill_bg });
    let shuf_col = if shuf_on {
        blj_shell_core::color::rgb(0x38BDF8)
    } else if t.can_shuffle {
        c.dim
    } else {
        c.faint
    };
    ui.p.icon(g::SHUFFLE, shuf_r, 12.5, shuf_col);
    if t.can_shuffle {
        ui.spot(shuf_r, tr("Shuffle"), bw / 2.0, Act::Media(Cmd::ToggleShuffle)).role = Role::Toggle(shuf_on);
    }

    // 2. Previous
    let prev_r = next_btn(bw);
    ui.p.circle(prev_r.cx(), prev_r.cy(), bw * 0.5, pill_bg);
    if t.can_prev {
        ui.icon_button(prev_r, g::PREV, tr("Previous"), Act::Media(Cmd::Prev));
    } else {
        ui.p.icon(g::PREV, prev_r, 13.5, c.faint);
    }

    // 3. Play / Pause (Glowing circular hero button)
    let play_r = next_btn(34.0);
    if t.playing {
        ui.p.circle(play_r.cx(), play_r.cy(), 19.0, blj_shell_core::color::rgb(0xFB923C).alpha(0.22));
    }
    ui.p.circle(play_r.cx(), play_r.cy(), 17.0, c.text);
    let ink = if c.dark { blj_shell_core::color::rgb(0x111114) } else { blj_shell_core::color::Color::WHITE };
    ui.p.icon(if t.playing { g::PAUSE } else { g::PLAY }, play_r, 14.0, ink);
    ui.spot(play_r, if t.playing { tr("Pause") } else { tr("Play") }, 17.0, Act::Media(Cmd::Toggle));

    // 4. Next
    let next_r = next_btn(bw);
    ui.p.circle(next_r.cx(), next_r.cy(), bw * 0.5, pill_bg);
    if t.can_next {
        ui.icon_button(next_r, g::NEXT, tr("Next"), Act::Media(Cmd::Next));
    } else {
        ui.p.icon(g::NEXT, next_r, 13.5, c.faint);
    }

    // 5. Repeat
    let rep_r = next_btn(bw);
    ui.p.circle(rep_r.cx(), rep_r.cy(), bw * 0.5, if t.repeat > 0 { blj_shell_core::color::rgb(0xFACC15).alpha(0.22) } else { pill_bg });
    let rep_glyph = if t.repeat == 2 { g::REPEAT_ONE } else { g::REPEAT_ALL };
    let rep_col = if t.repeat > 0 {
        blj_shell_core::color::rgb(0xFACC15)
    } else if t.can_repeat {
        c.dim
    } else {
        c.faint
    };
    ui.p.icon(rep_glyph, rep_r, 12.5, rep_col);
    if t.can_repeat {
        let rep_label = match t.repeat {
            1 => tr("Repeat all"),
            2 => tr("Repeat track"),
            _ => tr("Repeat off"),
        };
        ui.spot(rep_r, rep_label, bw / 2.0, Act::Media(Cmd::CycleRepeat)).role = Role::Toggle(t.repeat > 0);
    }

    // 6. Open Spotify / App
    let open_r = next_btn(bw);
    ui.p.circle(open_r.cx(), open_r.cy(), bw * 0.5, pill_bg);
    let open_label = if t.is_spotify() { tr("Open Spotify") } else { tr("Open player") };
    ui.icon_button(open_r, g::OPEN_EXTERNAL, open_label, Act::Media(Cmd::OpenPlayer));

    // 7. Playlists & Queue drawer toggle
    let drawer_r = next_btn(bw);
    ui.p.circle(drawer_r.cx(), drawer_r.cy(), bw * 0.5, if st.media_expanded { blj_shell_core::color::rgb(0x38BDF8).alpha(0.24) } else { pill_bg });
    ui.p.icon(g::QUEUE, drawer_r, 13.0, if st.media_expanded { blj_shell_core::color::rgb(0x38BDF8) } else { c.dim });
    ui.spot(drawer_r, tr("Playlists & Queue"), bw / 2.0, Act::MediaDrawer).role = Role::Toggle(st.media_expanded);

    if st.media_expanded {
        card_a.cut_top(10.0);
        ui.p.fill(card_a.cut_top(1.0), 0.5, c.text.alpha(0.10));
        card_a.cut_top(10.0);

        // Section 1: Quick Spotify Playlists
        ui.text(tr("Spotify Playlists"), card_a.cut_top(18.0), 11.5, 600, c.dim);
        card_a.cut_top(4.0);
        if st.cfg.home.spotify_playlists.is_empty() {
            ui.text(tr("No playlists configured"), card_a.cut_top(20.0), 11.5, 400, c.faint);
        } else {
            let p_rows = playlist_rows(st, card_a.w);
            let p_h = p_rows as f32 * 24.0 + (p_rows - 1) as f32 * 6.0;
            let p_area = card_a.cut_top(p_h);
            let mut px = p_area.x;
            let mut py = p_area.y;
            for (name, uri) in &st.cfg.home.spotify_playlists {
                let pw = (ui.p.measure(name, 11.5, 600) + 28.0).min(p_area.w);
                if px > p_area.x && px + pw > p_area.right() {
                    px = p_area.x;
                    py += 24.0 + 6.0;
                }
                if py + 24.0 > p_area.bottom() + 1.0 {
                    break;
                }
                let pill = rect(px, py, pw, 24.0);
                ui.p.fill(pill, 12.0, c.track);
                let mut pr = pill.inset(8.0, 0.0);
                ui.p.icon(g::MUSIC_NOTE, pr.cut_left(14.0), 11.0, c.accent);
                pr.cut_left(4.0);
                ui.text(name, pr, 11.5, 600, c.text);
                ui.spot(pill, name, 12.0, Act::SpotifyUri(uri.clone()));
                px += pw + 6.0;
            }
        }

        card_a.cut_top(10.0);

        // Section 2: Recently Played
        ui.text(tr("Recently played"), card_a.cut_top(18.0), 11.5, 600, c.dim);
        card_a.cut_top(4.0);
        let recent: Vec<_> = st
            .recent_tracks
            .iter()
            .filter(|(title, artist, _)| !(title == t.title.trim() && artist == &t.artist))
            .take(4)
            .collect();
        if recent.is_empty() {
            ui.text(tr("No recent tracks yet"), card_a.cut_top(22.0), 11.5, 400, c.faint);
        } else {
            for (title, artist, _app) in recent {
                let mut row_r = card_a.cut_top(22.0);
                ui.p.icon(g::MUSIC_NOTE, row_r.cut_left(18.0), 11.0, c.dim);
                row_r.cut_left(4.0);
                if !artist.is_empty() {
                    let aw = ui.p.measure(artist, 11.5, 400).min(row_r.w * 0.42);
                    ui.right(artist, row_r.cut_right(aw + 4.0), 11.5, 400, c.dim);
                    row_r.cut_right(8.0);
                }
                ui.text(title, row_r, 12.0, 500, c.text);
            }
        }
    }
}

pub(super) fn transport_keys(
    ui: &mut Ui,
    keys: Rect,
    playing: bool,
    prev: Option<blj_shell_platform::media::Cmd>,
    toggle: Option<blj_shell_platform::media::Cmd>,
    next: Option<blj_shell_platform::media::Cmd>,
) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| rect(m.x + x, m.y, 32.0, 32.0));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { blj_shell_core::color::rgb(0x111114) } else { blj_shell_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn rows(st: &State, t: Tab) -> usize {
    match t {
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Notes => st.notes.len(),
    }
}
fn row_height(t: Tab) -> f32 {
    match t {
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => 62.0,
    }
}
pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} min", s / 60),
        3600..=86399 => format!("{} h", s / 3600),
        _ => blj_shell_core::i18n::plural((s / 86400) as u64, "day", "days", ["dzień", "dni", "dni"]),
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = tab(st) else { return };
    let mut a = ui.p.area();
    let h = row_height(t);
    match t {
        Tab::Stash => {
            for i in &st.stash.items {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let title = super::clips::title(i);
                let sub = if matches!(i.kind, StashKind::Code { .. }) { super::clips::about(i) } else { String::new() };
                let s = ui.spot(hit, &format!("{}: {title}", tr("Copy")), 12.0, Act::StashCopy(i.id));
                s.alt = Act::Open(What::Menu(Menu::Stash(i.id)));
                s.take = Some(i.id);
                r.cut_left(6.0);
                super::clips::tile(ui, i, r.cut_left(34.0).center(34.0, 34.0), 9.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::StashDelete(i.id));
                if i.pinned {
                    ui.p.icon(g::PIN, r.cut_right(20.0), 12.0, c.accent);
                }
                ui.right(&ago(st, i.at), r.cut_right(58.0), 11.5, 400, c.faint);
                r.cut_right(8.0);
                if sub.is_empty() {
                    ui.text(&title, r, 13.0, 400, c.text);
                } else {
                    ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text);
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
            let [more, clear] = a.center(a.w.min(340.0), 28.0).columns(2, 8.0)[..] else { return };
            ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
            ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
        }
        Tab::Todo => {
            for (i, t) in st.todos.iter().enumerate() {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let s = ui.spot(hit, &t.text, 10.0, Act::TodoDone(i));
                s.role = Role::Toggle(t.done);
                r.cut_left(8.0);
                let b = r.cut_left(20.0).center(18.0, 18.0);
                if t.done {
                    ui.p.fill(b, 6.0, c.accent);
                    ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(b, 6.0, 1.6, c.faint);
                }
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::TodoDelete(i));
                ui.text(&t.text, r, 13.0, 400, if t.done { c.faint } else { c.text });
            }
        }
        Tab::Notes => {
            for n in &st.notes {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                ui.spot(hit, &format!("{}: {}. {}", n.app, n.title, n.body), 12.0, Act::NoteOpen(n.id));
                r.cut_left(8.0);
                ui.sender(n, r.cut_left(34.0).center(32.0, 32.0));
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
                ui.right(&ago(st, n.at), rect(r.right() - 60.0, r.y + 8.0, 56.0, 16.0), 11.5, 400, c.faint);
                ui.text(&n.title, rect(r.x, r.y + 6.0, r.w - 64.0, 20.0), 13.0, 600, c.text);
                let body = if n.body.is_empty() { n.app.clone() } else { n.body.replace('\n', " ") };
                ui.p.text(&body, rect(r.x, r.y + 25.0, r.w, 32.0), blj_shell_compose::TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
            }
            ui.button(a.center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blj_shell_core::config::Config;
    use blj_shell_platform::media::Player;
    use blj_shell_platform::util::system_look;

    fn test_state() -> State {
        State::new(Config::default(), system_look())
    }

    #[test]
    fn media_height_matches_44px_waveform_seek_bar_and_session_switcher() {
        let mut st = test_state();
        st.media_expanded = false;
        assert_eq!(VIZ_HEIGHT, 44.0);
        assert_eq!(media_height(&st), 186.0);
        st.players.push(Player { key: 1, app: "Spotify.exe".into(), playing: true, can_play_pause: true, can_prev: true, can_next: true });
        assert_eq!(media_height(&st), 186.0);
        st.players.push(Player { key: 2, app: "PotPlayerMini64.exe".into(), playing: false, can_play_pause: true, can_prev: true, can_next: true });
        assert_eq!(media_height(&st), 212.0);
        st.media_expanded = true;
        assert!(media_height(&st) > 212.0);
    }

    #[test]
    fn waveform_samples_are_upward_only_and_taper_to_zero_at_both_ends() {
        for layer in 0..3 {
            let pts = sample_wave_layer(50.0, 320.0, 230.0, layer, 0.85, 1.2, 1.0);
            assert_eq!(pts.len(), WAVE_SAMPLES);
            assert!((pts[0].0 - 50.0).abs() < 1e-4);
            assert!((pts[WAVE_SAMPLES - 1].0 - 230.0).abs() < 1e-4);
            assert_eq!(pts[0].1, 0.0, "start height must be 0.0 for layer {layer}");
            assert_eq!(pts[WAVE_SAMPLES - 1].1, 0.0, "playhead height must be 0.0 for layer {layer}");
            let mut max_seen = 0.0f32;
            for (i, &(x, h)) in pts.iter().enumerate() {
                assert!(x >= 50.0 && x <= 230.0, "sample {i} x out of bounds: {x}");
                assert!(h >= 0.0 && h <= WAVE_MAX_H, "sample {i} height out of bounds: {h}");
                max_seen = max_seen.max(h);
            }
            assert!(max_seen > 1.0, "layer {layer} should rise above baseline when active");
        }
    }

    #[test]
    fn quiet_envelope_and_paused_envelope_behave_cleanly() {
        let quiet = sample_wave_layer(0.0, 300.0, 200.0, 0, 0.0, 0.5, 1.0);
        let peak_quiet = quiet.iter().map(|p| p.1).fold(0.0f32, f32::max);
        assert!(peak_quiet > 0.0 && peak_quiet <= 4.0, "quiet breathing should stay subtle: {peak_quiet}");

        let paused = sample_wave_layer(0.0, 300.0, 200.0, 0, 1.0, 0.5, 0.0);
        assert!(paused.iter().all(|p| p.1 == 0.0), "zero envelope must produce flat baseline");
    }

    #[test]
    fn active_player_key_matches_case_insensitively_and_prefers_playing_state() {
        use blj_shell_platform::media::Track;
        use std::time::Instant;

        let players = vec![
            Player { key: 1, app: "spotify.exe".into(), playing: false, can_play_pause: true, can_prev: true, can_next: true },
            Player { key: 2, app: "SPOTIFY.EXE".into(), playing: true, can_play_pause: true, can_prev: true, can_next: true },
            Player { key: 3, app: "PotPlayerMini64.exe".into(), playing: false, can_play_pause: true, can_prev: true, can_next: true },
        ];
        let track = Track {
            app: "Spotify.exe".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: String::new(),
            cover: None,
            playing: true,
            position: 0.0,
            duration: 120.0,
            at: Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            shuffle: None,
            repeat: 0,
            can_shuffle: false,
            can_repeat: false,
            sources: 3,
        };
        assert_eq!(active_player_key(&players, &track), Some(2));
        let mut fallback_track = track.clone();
        fallback_track.app = "POTPLAYERMINI64.EXE".into();
        fallback_track.playing = true;
        assert_eq!(active_player_key(&players, &fallback_track), Some(3));
    }
}
