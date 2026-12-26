//! Work done away from the interface: files, network, pictures. Each job sends its result back.
use blj_shell_core::agents::Agent;
use blj_shell_core::color::Color;
use blj_shell_core::date::{self, Date};
use blj_shell_core::feeds::{self, Town, Weather};
use blj_shell_core::i18n::tr;
use blj_shell_core::ics::{self, Event};
use blj_shell_core::removal::Remove;
use blj_shell_core::stash::{is_shot, Picture, StashKind};
use blj_shell_core::usage::{self, Plan};
use blj_shell_platform as os;
use blj_shell_platform::image::Pixels;
use blj_shell_platform::util::{data_dir, hwnd, thread, to_local};
use blj_shell_platform::Post;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Everything that arrives from other threads.
pub enum Msg {
    Key(os::keys::Key),
    Track(Option<os::media::Track>),
    Players(Vec<os::media::Player>),
    Levels([f32; os::audio::BANDS]),
    Sound(os::audio::Sound),
    Net(os::net::Net),
    Screens(Vec<os::power::Screen>),
    SystemOsd(os::power::SystemOsdEvent),
    InUse(os::privacy::InUse),
    Notes(os::notify::Event),
    Tray(os::tray::Event),
    Windows(os::wins::Change),
    Stats(os::stats::Stats, Option<Vec<os::stats::Process>>),
    Copied(Copied),
    /// The pointer moves with something dragged out of the stash.
    Dragged,
    /// It has been let go; `true` when somebody took it.
    Taken(bool),
    Icon(String, Option<Pixels>),
    /// The id and the name of an app that is gone, or what went wrong.
    Uninstalled(String, String, Result<(), String>),
    Apps(Vec<os::apps::App>),
    /// Installed apps changed on this computer.
    AppsChanged,
    /// What is pinned to the Windows taskbar.
    Pins(Vec<blj_shell_core::tasks::Shortcut>),
    Name(String, String),
    Recent(Vec<(String, String)>),
    Files(String, Vec<os::files::Hit>),
    Weather(Option<Weather>),
    Towns(Vec<Town>),
    DetectedTown(Option<Town>),
    Events(Vec<Event>),
    Github(Vec<(Date, u8, u32)>),
    Limits(Vec<Plan>, Found),
    Release(crate::update::Answer),
    /// How much of the new version is here, 0–1.
    Fetched(f32),
    /// It is in place, or what went wrong.
    Updated(Result<(), String>),
    /// The threads of T3 Code, if they could be read.
    Agents(Option<Vec<Agent>>),
    /// A small picture of the desktop, its colour, and blurred ones for glass, by screen.
    Wallpaper(Pixels, Option<Color>, Vec<(isize, Pixels)>),
    Wallpapers(Vec<String>),
    ChosenIcon(String, String),
    ChosenFont(String),
    /// Colour under the pointer while picking; `true` when it was clicked.
    Picked(Option<(Color, i32, i32, bool)>),
    ShareFiles(Vec<PathBuf>),
    ShareTargets(os::share::ShareTargets),
}

/// A way back to the interface's thread, which it wakes up.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    host: isize,
    woken: Arc<AtomicBool>,
}
impl Link {
    pub fn new(host: isize) -> (Link, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Link { tx, host, woken: Default::default() }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        // One wake-up is enough for any number of messages.
        if !self.woken.swap(true, SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Call before reading the messages.
    pub fn awake(&self) {
        self.woken.store(false, SeqCst);
    }
    pub fn post<T: 'static>(&self, wrap: fn(T) -> Msg) -> Post<T> {
        let me = Mutex::new(self.clone());
        Arc::new(move |v| me.lock().unwrap().send(wrap(v)))
    }
}

/// Loads pictures. Windows takes some 35 ms for one icon of a store app, hence several threads.
pub struct Loader(Sender<String>);
impl Loader {
    pub fn new(link: &Link) -> Loader {
        let (tx, rx) = channel::<String>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, link) = (rx.clone(), link.clone());
            thread("pictures", move || loop {
                let Ok(key) = rx.lock().unwrap().recv() else { return };
                let p = crate::icons::load(&key);
                link.send(Msg::Icon(key, p));
            });
        }
        Loader(tx)
    }
    pub fn load(&self, key: String) {
        let _ = self.0.send(key);
    }
}

pub struct Copied {
    pub kind: StashKind,
    pub picture: Option<Picture>,
    /// A small version of a screenshot, to show at once.
    pub small: Option<Pixels>,
}

/// Reads what was copied, when told that something was. Programs may take their time to hand it over,
/// and a big picture takes a while to save.
pub fn clips(link: &Link) -> Sender<()> {
    let (tx, rx) = channel::<()>();
    let link = link.clone();
    thread("clipboard", move || {
        let mut sequence = 0;
        while rx.recv().is_ok() {
            // Of several in a row only the last is still there.
            while rx.try_recv().is_ok() {}
            // What we copied ourselves is already where it belongs.
            if os::clipboard::owner() == link.host {
                continue;
            }
            // Asked first: the program may be gone once its picture has been read.
            let from = os::clipboard::owner_program().unwrap_or_default();
            let plain = |kind| Some(Copied { kind, picture: None, small: None });
            let c = os::clipboard::read_changed(0, &mut sequence).and_then(|c| match c {
                os::clipboard::Clip::Text(t) => plain(StashKind::Text(t)),
                os::clipboard::Clip::Files(f) => plain(StashKind::Files(f)),
                os::clipboard::Clip::Image(p) => keep_picture(&p, None, &from),
                os::clipboard::Clip::Png(b) => keep_picture(&os::image::decode(&b, 0).ok()?, Some(&b), &from),
            });
            if let Some(c) = c {
                link.send(Msg::Copied(c));
            }
        }
    });
    tx
}
/// The longer side of a picture that is looked at closely.
pub const BIG: u32 = 720;
/// Save a picture that was copied. It gets a name that says something wherever it is dragged to, in a
/// folder of its own.
fn keep_picture(p: &Pixels, png: Option<&[u8]>, from: &str) -> Option<Copied> {
    let shot = is_shot(from, os::keys::since_snip());
    let dir = data_dir().join("stash");
    // The same picture gets the same name, so copying it twice keeps it once.
    let sum = p.bgra.as_chunks::<8>().0.iter().fold(p.w as u64 * 31 + p.h as u64, |h, c| (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95));
    let own = dir.join(format!("{sum:016x}"));
    // Versions before 0.4 had no folders.
    let old = own.with_extension("png");
    let there = || std::fs::read_dir(&own).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png"));
    let path = match Some(old).filter(|o| o.exists()).or_else(there) {
        Some(p) => p,
        None => {
            std::fs::create_dir_all(&own).ok()?;
            let what = if shot { tr("Screenshot") } else { tr("Picture") };
            let path = own.join(format!("{what} {}.png", date::stamp(os::util::local_now())));
            match png {
                Some(b) => blj_shell_core::store::write_atomic(&path, b).ok()?,
                None => os::image::save_png(&path, p).ok()?,
            }
            path
        }
    };
    let k = (BIG as f32 / p.w.max(p.h) as f32).min(1.0);
    Some(Copied {
        picture: Some(Picture { w: p.w, h: p.h, bytes: path.metadata().map_or(0, |m| m.len()), shot }),
        small: shot.then(|| p.shrink((p.w as f32 * k) as u32, (p.h as f32 * k) as u32)),
        kind: StashKind::Image(path.to_string_lossy().into_owned()),
    })
}

/// Measures the computer when asked: `Some(true)` also lists what takes the most memory, `Some(false)` processor.
pub fn stats(link: &Link) -> Sender<Option<bool>> {
    let (tx, rx) = channel::<Option<bool>>();
    let link = link.clone();
    thread("stats", move || {
        let mut s = os::stats::Sampler::default();
        while let Ok(mut top) = rx.recv() {
            while let Ok(t) = rx.try_recv() {
                top = t;
            }
            let now = s.sample();
            link.send(Msg::Stats(now, top.map(|m| s.top(6, m))));
        }
    });
    tx
}

static APPS: AtomicU64 = AtomicU64::new(0);
pub fn apps(link: &Link) {
    let link = link.clone();
    let turn = APPS.fetch_add(1, SeqCst) + 1;
    thread("apps", move || {
        // Quick to read, so the bar does not wait for the list of apps to have its pins.
        link.send(Msg::Pins(os::apps::taskbar_pins()));
        let mut v = os::apps::installed();
        for g in os::apps::steam() {
            // Steam puts shortcuts of its own into the Start menu.
            if !v.iter().any(|a| a.name == g.name) {
                v.push(g);
            }
        }
        v.sort_by_key(|a| a.name.chars().flat_map(|c| blj_shell_core::search::fold(c).to_lowercase()).collect::<String>());
        // A newer scan has started in the meantime.
        if APPS.load(SeqCst) == turn {
            link.send(Msg::Apps(v));
        }
    });
}
/// Remove an app, and tell when it is gone. An uninstaller asks questions and starts others to do the
/// work, so what counts is the list of Windows. After ten minutes nobody waits any more.
pub fn uninstall(link: &Link, a: os::apps::App) {
    let link = link.clone();
    thread("uninstall", move || {
        let there = || match &a.remove {
            Remove::Entry(e) => os::apps::listed(e),
            Remove::Steam(_) => os::apps::steam().iter().any(|g| g.id == a.id),
            _ => false,
        };
        let done = match os::apps::uninstall(&a.remove) {
            Ok(false) => return,
            Ok(true) => {
                let mut turns = 0;
                while there() {
                    turns += 1;
                    if turns > 300 {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
        link.send(Msg::Uninstalled(a.id, a.name, done));
    });
}
pub fn describe(link: &Link, exe: String) {
    let link = link.clone();
    thread("name", move || {
        let name = os::wins::describe(&exe);
        link.send(Msg::Name(exe, name));
    });
}
pub fn recent(link: &Link) {
    let link = link.clone();
    thread("recent", move || link.send(Msg::Recent(os::apps::recent(6))));
}
pub fn wallpapers(link: &Link) {
    let link = link.clone();
    thread("wallpapers", move || link.send(Msg::Wallpapers(os::wallpaper::choices(60))));
}

static QUERY: AtomicU64 = AtomicU64::new(0);
pub fn files(link: &Link, query: String) {
    let link = link.clone();
    let turn = QUERY.fetch_add(1, SeqCst) + 1;
    thread("files", move || {
        const MAX: usize = 8;
        // Something else may be typed in the meantime.
        let current = || QUERY.load(SeqCst) == turn;
        let mut hits = os::files::search(&query, MAX).unwrap_or_default();
        if current() {
            link.send(Msg::Files(query.clone(), hits.clone()));
        }
        if hits.len() < MAX && current() {
            let more = os::files::elsewhere(&query, MAX - hits.len());
            if !more.is_empty() && current() {
                hits.extend(more);
                link.send(Msg::Files(query, hits));
            }
        }
    });
}

pub fn weather(link: &Link, t: &Town) {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=7",
        t.lat, t.lon
    );
    let link = link.clone();
    thread("weather", move || link.send(Msg::Weather(os::web::get(&url).ok().and_then(|j| feeds::weather(&j)))));
}
pub fn towns(link: &Link, name: &str) {
    let lang = if blj_shell_core::i18n::polish() { "pl" } else { "en" };
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language={lang}&name={}", blj_shell_core::search::encode(name));
    let link = link.clone();
    thread("towns", move || link.send(Msg::Towns(os::web::get(&url).map(|j| feeds::towns(&j)).unwrap_or_default())));
}

fn parse_ip_town(json: &str) -> Option<Town> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v.get("success").and_then(|b| b.as_bool()) == Some(false) {
        return None;
    }
    let city = v.get("city").and_then(|s| s.as_str()).filter(|s| !s.is_empty())?;
    let lat = v.get("latitude").and_then(|n| n.as_f64())?;
    let lon = v.get("longitude").and_then(|n| n.as_f64())?;
    let region = v
        .get("region")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let country = v
        .get("country")
        .or_else(|| v.get("country_name"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let region_str = match (region, country) {
        (Some(r), Some(c)) if r != c => format!("{r}, {c}"),
        (Some(r), _) => r,
        (None, Some(c)) => c,
        (None, None) => String::new(),
    };
    Some(Town {
        name: city.to_string(),
        region: region_str,
        lat,
        lon,
    })
}

/// Auto-detects the user's location via Windows Geolocation API (event-driven, 3km threshold),
/// falling back once to IP geolocation if Windows Location permission is disabled.
pub fn detect_town(link: &Link) {
    let link = link.clone();
    thread("detect-town", move || {
        let geo_town = detect_via_windows_geolocator(&link);
        if geo_town.is_some() {
            link.send(Msg::DetectedTown(geo_town));
            return;
        }
        let ip_town = os::web::get("https://ipwho.is/")
            .ok()
            .and_then(|j| parse_ip_town(&j))
            .or_else(|| {
                os::web::get("https://ipapi.co/json/")
                    .ok()
                    .and_then(|j| parse_ip_town(&j))
            });
        link.send(Msg::DetectedTown(ip_town));
    });
}

fn reverse_geocode_coords(lat: f64, lon: f64) -> Option<Town> {
    let url = format!(
        "https://api.bigdatacloud.net/data/reverse-geocode-client?latitude={lat:.4}&longitude={lon:.4}&localityLanguage=en"
    );
    let json = os::web::get(&url).ok()?;
    let v: serde_json::Value = serde_json::from_str(&json).ok()?;
    let city = v
        .get("city")
        .or_else(|| v.get("locality"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())?;
    let region = v
        .get("principalSubdivision")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let country = v
        .get("countryName")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let region_str = match (region, country) {
        (Some(r), Some(c)) if r != c => format!("{r}, {c}"),
        (Some(r), _) => r,
        (None, Some(c)) => c,
        (None, None) => String::new(),
    };
    Some(Town {
        name: city.to_string(),
        region: region_str,
        lat,
        lon,
    })
}

fn detect_via_windows_geolocator(link: &Link) -> Option<Town> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionChangedEventArgs};
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    static WATCHING: AtomicBool = AtomicBool::new(false);
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let status = Geolocator::RequestAccessAsync().ok()?.join().ok()?;
    if status != GeolocationAccessStatus::Allowed {
        return None;
    }
    let locator = Geolocator::new().ok()?;
    let _ = locator.SetMovementThreshold(3000.0);

    if !WATCHING.swap(true, Ordering::SeqCst) {
        let watch_link = link.clone();
        let handler = TypedEventHandler::<Geolocator, PositionChangedEventArgs>::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(pos) = args.Position() {
                    if let Ok(coord) = pos.Coordinate() {
                        if let Ok(pt) = coord.Point() {
                            if let Ok(p) = pt.Position() {
                                let l = watch_link.clone();
                                let (lat, lon) = (p.Latitude, p.Longitude);
                                thread("geo-rev", move || {
                                    if let Some(town) = reverse_geocode_coords(lat, lon) {
                                        l.send(Msg::DetectedTown(Some(town)));
                                    }
                                });
                            }
                        }
                    }
                }
            }
            Ok(())
        });
        if locator.PositionChanged(&handler).is_ok() {
            std::mem::forget(locator.clone());
        }
    }

    let pos = locator.GetGeopositionAsync().ok()?.join().ok()?;
    let p = pos.Coordinate().ok()?.Point().ok()?.Position().ok()?;
    reverse_geocode_coords(p.Latitude, p.Longitude)
}

/// Calendars from last year to next year; includes synced Windows / Samsung Calendar appointments when enabled.
pub fn calendars(link: &Link, urls: Vec<String>, windows_cal: bool) {
    let link = link.clone();
    thread("calendars", move || {
        let today = Date::of(os::util::local_now());
        let dir = data_dir().join("calendars");
        let _ = std::fs::create_dir_all(&dir);
        let mut all = vec![];
        for u in &urls {
            let copy = dir.join(format!("{:016x}.ics", hash(u)));
            let text = match os::web::get(u) {
                Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                    let _ = blj_shell_core::store::write_atomic(&copy, t.as_bytes());
                    t
                }
                _ => std::fs::read_to_string(&copy).unwrap_or_default(),
            };
            all.extend(ics::events(&text, today.add(-60), today.add(370), &to_local));
        }
        if windows_cal {
            all.extend(read_windows_appointments());
        }
        all.sort_by_key(|e| e.start);
        link.send(Msg::Events(all));
    });
}

fn read_windows_appointments() -> Vec<ics::Event> {
    use windows::ApplicationModel::Appointments::{AppointmentManager, AppointmentStoreAccessType};
    use windows::Foundation::{DateTime, TimeSpan};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let Ok(op) = AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly) else {
        return vec![];
    };
    let Ok(store) = op.join() else {
        return vec![];
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    const WINRT_EPOCH_DIFF: i64 = 11_644_473_600;
    let start_unix = now_unix - 7 * 86_400;
    let start = DateTime {
        UniversalTime: (start_unix + WINRT_EPOCH_DIFF) * 10_000_000,
    };
    let span = TimeSpan {
        Duration: 90 * 86_400 * 10_000_000,
    };
    let Ok(find_op) = store.FindAppointmentsAsync(start, span) else {
        return vec![];
    };
    let Ok(list) = find_op.join() else {
        return vec![];
    };
    let mut out = vec![];
    let count = list.Size().unwrap_or(0);
    for i in 0..count {
        let Ok(appt) = list.GetAt(i) else { continue };
        let title = appt.Subject().map(|s| s.to_string_lossy()).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let place = appt.Location().map(|s| s.to_string_lossy()).unwrap_or_default();
        let all_day = appt.AllDay().unwrap_or(false);
        let Ok(st_dt) = appt.StartTime() else { continue };
        let dur_secs = appt.Duration().map(|d| d.Duration / 10_000_000).unwrap_or(3600);
        let utc_start = (st_dt.UniversalTime / 10_000_000) - WINRT_EPOCH_DIFF;
        let local_start = to_local(utc_start);
        out.push(ics::Event {
            title,
            place,
            start: local_start,
            end: local_start + dur_secs.max(60),
            all_day,
        });
    }
    out
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn github(link: &Link, user: &str) {
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    let url = format!("https://github.com/users/{user}/contributions");
    let link = link.clone();
    thread("github", move || {
        if let Ok(t) = os::web::get(&url) {
            link.send(Msg::Github(feeds::contributions(&t)));
        }
    });
}

/// Where the status line command leaves what Claude Code told it.
pub fn claude_file() -> PathBuf {
    data_dir().join("claude.json")
}
fn age(p: &std::path::Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}
/// What the search for limits came upon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Accounts T3 Code knows; `None` when it is not on this PC.
    pub t3: Option<usize>,
    /// Accounts in each source of one's own.
    pub own: Vec<usize>,
}

/// Where T3 Code keeps the state of its providers, one file for each.
fn t3_files() -> Option<Vec<PathBuf>> {
    let dir = std::fs::read_dir(os::agents::root()?.join("caches")).ok()?;
    let mut v: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    v.sort();
    Some(v)
}
pub fn agents(link: &Link) {
    let link = link.clone();
    thread("agents", move || {
        let rows = os::agents::root().and_then(|r| os::agents::read(&r));
        link.send(Msg::Agents(rows.map(|r| blj_shell_core::agents::agents(&r))));
    });
}
/// Reads the limits the tools left on this computer, and whatever else the settings name.
pub fn limits(link: &Link, cfg: &blj_shell_core::config::Ai) {
    let (link, cfg) = (link.clone(), cfg.clone());
    thread("limits", move || {
        let f = claude_file();
        let mut all: Vec<Plan> = std::fs::read_to_string(&f).ok().and_then(|t| usage::claude(&t, age(&f)?)).into_iter().collect();
        if cfg.codex {
            all.extend(codex());
        }
        let files = t3_files();
        let mut t3: Vec<Plan> = files.iter().flatten().filter_map(|f| usage::t3(&std::fs::read_to_string(f).ok()?)).collect();
        // It reads all accounts together, so one that stayed behind was removed there.
        let newest = t3.iter().map(|p| p.seen).max().unwrap_or(0);
        t3.retain(|p| p.seen > newest - 86400);
        let mut found = Found { t3: files.map(|_| t3.len()), own: vec![] };
        if cfg.t3 {
            all.extend(t3);
        }
        for s in &cfg.sources {
            let own = match s.starts_with("https://") {
                true => usage::own(&fetched(s), s, os::util::now()),
                false => std::fs::read_to_string(s).map(|t| usage::own(&t, s, age(s.as_ref()).unwrap_or(0))).unwrap_or_default(),
            };
            found.own.push(own.len());
            all.extend(own);
        }
        all = usage::merge(all);
        // Claude and Codex first, accounts of one service together.
        let maker: Vec<String> = all.iter().map(|p| p.maker.clone()).collect();
        all.sort_by_key(|p| match p.id.as_str() {
            "claude" => 0,
            "codex" => 1,
            _ => 2 + maker.iter().position(|m| *m == p.maker).unwrap_or(0),
        });
        link.send(Msg::Limits(all, found));
    });
}
/// A page, asked for at most every five minutes.
fn fetched(url: &str) -> String {
    static KEPT: Mutex<Vec<(String, Instant, String)>> = Mutex::new(vec![]);
    let mut kept = KEPT.lock().unwrap();
    if let Some(k) = kept.iter().find(|k| k.0 == url && k.1.elapsed().as_secs() < 290) {
        return k.2.clone();
    }
    let text = os::web::get(url).unwrap_or_default();
    kept.retain(|k| k.0 != url);
    kept.push((url.into(), Instant::now(), text.clone()));
    text
}
fn codex() -> Option<Plan> {
    use std::io::{Read, Seek, SeekFrom};
    let root = PathBuf::from(std::env::var_os("USERPROFILE")?).join(r".codex\sessions");
    // Year, month, day: the newest folders are the last ones by name.
    let newest = |p: &PathBuf| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    let days = newest(&root).into_iter().take(2).flat_map(|y| newest(&y).into_iter().take(2)).flat_map(|m| newest(&m).into_iter().take(4));
    let mut files: Vec<_> = days.take(6).flat_map(|d| newest(&d)).filter_map(|f| Some((age(&f)?, f))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.iter().take(5).find_map(|(at, f)| {
        // The limits are repeated all the time, so the end of the file is enough.
        let mut f = std::fs::File::open(f).ok()?;
        let len = f.metadata().ok()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(512 << 10))).ok()?;
        let mut b = vec![];
        f.read_to_end(&mut b).ok()?;
        usage::codex(&String::from_utf8_lossy(&b), *at)
    })
}

/// `screens`: the ones that need a blurred picture, as id, x, y, width, height.
pub fn wallpaper(link: &Link, main: (i32, i32), screens: Vec<(isize, i32, i32, i32, i32)>) {
    let link = link.clone();
    thread("wallpaper", move || {
        let small = os::wallpaper::pixels(&os::wallpaper::current(main.0, main.1), 320, 180);
        let accent = blj_shell_core::color::accent(&small.rgba());
        let blurred = screens
            .into_iter()
            .map(|(id, x, y, w, h)| {
                let mut p = os::wallpaper::pixels(&os::wallpaper::current(x + w / 2, y + h / 2), (w / 8).max(1) as u32, (h / 8).max(1) as u32);
                p.blur(9);
                (id, p)
            })
            .collect();
        link.send(Msg::Wallpaper(small, accent, blurred));
    });
}

/// Let the user choose a picture for an app.
pub fn choose_icon(link: &Link, id: String) {
    let link = link.clone();
    thread("icon", move || {
        if let Some(p) = crate::pick::file() {
            link.send(Msg::ChosenIcon(id, p));
        }
    });
}

/// Let the user choose a custom `.ttf` / `.otf` font for the entire shell.
pub fn choose_font(link: &Link) {
    let link = link.clone();
    thread("font", move || {
        if let Some(p) = crate::pick::font_file() {
            link.send(Msg::ChosenFont(p));
        }
    });
}

/// Discover available Quick Share targets off the UI thread.
pub fn discover_share_targets(link: &Link) {
    let link = link.clone();
    thread("share-targets", move || {
        link.send(Msg::ShareTargets(os::share::discover_targets()));
    });
}

/// Open a native Win32 multi-file picker (`GetOpenFileNameW`) on a background thread.
pub fn pick_share_files(link: &Link) {
    let link = link.clone();
    thread("share-pick", move || {
        let picked = open_multi_files();
        if !picked.is_empty() {
            link.send(Msg::ShareFiles(os::share::validate_files(&picked)));
        }
    });
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut core::ffi::c_void,
    h_instance: *mut core::ffi::c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const core::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut core::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

fn parse_multi_open_buf(buf: &[u16]) -> Vec<PathBuf> {
    let mut segments: Vec<String> = Vec::new();
    let mut start = 0;
    while start < buf.len() {
        let len = buf[start..].iter().position(|&c| c == 0).unwrap_or(buf.len() - start);
        if len == 0 {
            break;
        }
        segments.push(String::from_utf16_lossy(&buf[start..start + len]));
        start += len + 1;
    }
    match segments.as_slice() {
        [] => Vec::new(),
        [single] => vec![PathBuf::from(single)],
        [dir, rest @ ..] => {
            let base = PathBuf::from(dir);
            rest.iter().map(|name| base.join(name)).collect()
        }
    }
}

fn open_multi_files() -> Vec<PathBuf> {
    const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let filter: Vec<u16> = "All Files (*.*)\0*.*\0\0".encode_utf16().collect();
    let title: Vec<u16> = format!("{}\0", tr("Quick Share")).encode_utf16().collect();
    let mut buf = vec![0u16; 32768];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: std::ptr::null_mut(),
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: buf.as_mut_ptr(),
        n_max_file: buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return Vec::new();
    }
    parse_multi_open_buf(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_multi_open_handles_single_and_multiple_files() {
        let single: Vec<u16> = "C:\\Docs\\a.pdf\0\0".encode_utf16().collect();
        assert_eq!(parse_multi_open_buf(&single), vec![PathBuf::from("C:\\Docs\\a.pdf")]);

        let multi: Vec<u16> = "C:\\Docs\0a.pdf\0b.png\0\0".encode_utf16().collect();
        assert_eq!(
            parse_multi_open_buf(&multi),
            vec![PathBuf::from("C:\\Docs\\a.pdf"), PathBuf::from("C:\\Docs\\b.png")]
        );

        let empty: Vec<u16> = vec![0, 0];
        assert!(parse_multi_open_buf(&empty).is_empty());
    }
}
