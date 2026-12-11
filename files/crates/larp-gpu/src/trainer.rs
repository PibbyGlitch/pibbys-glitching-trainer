//! The trainer (`LARP_TRAINER_MENU=1`; off, nothing of it runs). F4 opens and closes it while the
//! game's window has the focus; Up and Down pick a line, Enter does it, Backspace goes back a page
//! (closes it on the first). While it is open the game gets no input ([`open`]).
//!
//! The toggles left on are kept in `trainer-toggles.txt` in `LARP_DATA_DIR` (else `%LOCALAPPDATA%\larp`)
//! and turned on again at the next start.
//!
//! A long list (the vehicles) opens as a list of its own: Up and Down move one, Left, Right, Page Up and
//! Page Down move ten, Home and End go to either end, letters and digits narrow it, Backspace takes the
//! last letter back (closes the list when there is none), and Enter spawns the one picked.
//!
//! Painted on the CPU when it changes and shown at the overlay's upper left, clear of the middle. The actions are the
//! game's own, done on its thread at its next update ([`provide`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_END, VK_F4, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// What the menu asks the game to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Heal,
    ClearWanted,
    SetWanted(i32),
    NeverWanted(bool),
    Invulnerable(bool),
    InfiniteAmmo(bool),
    InfiniteStamina(bool),
    InfiniteFocus(bool),
    /// The locked cars near the player unlocked while on.
    KeyCloner(bool),
    /// A vehicle model by its place in the game's list.
    Model(u32),
    RandomVehicle,
    VehicleInvulnerable(bool),
    RepairVehicle,
    SetTime(i32, i32),
    ClockPaused(bool),
    /// A weather by its place in [`Status::weathers`].
    Weather(usize),
    WeatherFreeze,
    WeatherFree,
    TeleportMap,
    /// One of the six places of the No Paws Clause event.
    TeleportSpot(usize),
    /// Whether a changed gravity pulls on the player too.
    GravityOnPlayer(bool),
    /// Traffic driving its fastest while on.
    MadDrivers(bool),
    /// Cars kept sliding sideways while on.
    SlipperyCars(bool),
    /// The two full peds nearest the player made to fight each other.
    Brawl,
    /// Everything the menu knows of the game written to `trainer-report.txt`.
    Report,
    /// The world's gravity, in tenths of a metre a second squared, any size; below 0 it pulls up (98 is the
    /// game's own).
    Gravity(i32),
    /// Every bullet of the player's sets off an explosion of this type where it lands; below 0, none.
    ExplosiveRounds(i32),
    /// The player's cash on hand made this many dollars.
    SetCash(u64),
    /// The bank balance made this many dollars.
    SetBank(u64),
    /// The gun at this place in [`Status::guns`] given now, bought from nowhere.
    GiveGun(u32),
    /// A change of clothes (a Trainer addon): 0 strip, 1 wear the item of [`Status::outfits`] given, 2 the
    /// clothes from before; 3 to 5 the same for the peds nearby, 6 animal suits for them, 7 a report.
    Clothes(u32, u32),
}

/// What the game shows the menu, as last read on its thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub position: Option<[f32; 3]>,
    pub clock: Option<(i32, i32)>,
    pub weather: Option<String>,
    pub wanted: Option<i32>,
    /// The player's cash on hand and the bank balance, in dollars.
    pub cash: Option<u64>,
    pub bank: Option<u64>,
    /// The game's vehicles by name, empty where it has none; [`Ask::Model`] counts in this order.
    pub vehicles: Vec<String>,
    pub last_vehicle: Option<usize>,
    /// The place in [`VEHICLE_GROUPS`] of each of [`Status::vehicles`], 255 for none.
    pub vehicle_groups: Vec<u8>,
    pub weathers: Vec<String>,
    /// The game's weapons by name, empty where it has none.
    pub weapons: Vec<String>,
    /// The guns by name; [`Ask::GiveGun`] counts in this order.
    pub guns: Vec<String>,
    /// What the game side reads for whoever works on the menu, a line each.
    pub details: Vec<String>,
    /// The suits and outfits there are to wear; [`Ask::Clothes`] counts in this order.
    pub outfits: Vec<String>,
}

/// What the engine lends the menu: a function that queues an [`Ask`] for the game's thread, one that
/// says what the last one did, and one that gives what the game shows.
#[derive(Clone, Copy)]
pub struct Actions {
    pub ask: fn(Ask),
    pub last: fn() -> String,
    pub status: fn() -> Status,
}

static ACTIONS: OnceLock<Actions> = OnceLock::new();

/// The engine lends the menu its actions (once, at start, when the game's code was found).
pub fn provide(actions: Actions) {
    let _ = ACTIONS.set(actions);
}

/// `LARP_TRAINER_MENU=1`.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_TRAINER_MENU").is_some_and(|v| v == "1"))
}

/// The box's sizes at a 1080-line picture, in pixels; `scale` is thousandths of that.
const WIDTH: u32 = 400;
const HEADER: u32 = 74;
const ROW: u32 = 36;
const ROWS: u32 = 10;
const FOOTER: u32 = 44;
const PAD: u32 = 18;

const fn size(scale: u32) -> (u32, u32) {
    (WIDTH * scale / 1000, (HEADER + 10 + ROWS * ROW + FOOTER) * scale / 1000)
}

/// The menu's colours, as RGB.
const ROSE: [u8; 3] = [0xF0, 0x4A, 0x7E];
const VIOLET: [u8; 3] = [0x74, 0x4C, 0xF0];
const BODY_TOP: [u8; 3] = [0x18, 0x12, 0x22];
const BODY_LOW: [u8; 3] = [0x0E, 0x0B, 0x14];
const TEXT: [u8; 3] = [0xF4, 0xF0, 0xF8];
const DIM: [u8; 3] = [0x9C, 0x92, 0xAE];
const ON: [u8; 3] = [0x4E, 0xD8, 0x8C];
const OFF: [u8; 3] = [0x4A, 0x42, 0x58];

/// A switch the menu keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    NeverWanted,
    Invulnerable,
    InfiniteAmmo,
    InfiniteStamina,
    KeyCloner,
    VehicleInvulnerable,
    ClockPaused,
    /// The player's bullets explode where they land, as the explosion slider's type.
    ExplosiveRounds,
    /// A changed gravity pulls on the player too.
    GravityOnPlayer,
    MadDrivers,
    SlipperyCars,
}

/// A number the menu keeps and Left / Right change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slider {
    Wanted,
    Hour,
    Weather,
    Gravity,
    /// The type of explosion explosive rounds set off.
    Explosion,
    /// Money as the game has it: a number typed is set as it is typed.
    Cash,
    Bank,
}

/// A list the menu opens to pick from: every item, scrolled, and narrowed by what is typed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Vehicles,
    /// The vehicles of one of [`VEHICLE_GROUPS`].
    VehicleGroup(u8),
    /// A gun given now.
    GiveNow,
    Details,
    /// Something for the player to wear.
    Outfit,
}

/// An open list: what it lists, what was typed, and the item picked among those shown.
struct Picking {
    what: Pick,
    search: String,
    at: usize,
}

/// Something of the game shown live.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Readout {
    Position,
    Clock,
    Weather,
    Wanted,
    LastVehicle,
}

/// One line of a page.
#[derive(Clone, Copy)]
enum Line {
    /// Opens a page.
    Page(&'static str, usize),
    /// Does an action.
    Do(&'static str, Ask),
    Toggle(&'static str, Flag),
    Slider(&'static str, Slider),
    Show(&'static str, Readout),
    /// Opens a list to pick from.
    Pick(&'static str, Pick),
}

impl Line {
    #[cfg(test)]
    fn label(&self) -> &'static str {
        match *self {
            Line::Page(l, _) | Line::Do(l, _) | Line::Toggle(l, _) | Line::Slider(l, _) | Line::Show(l, _) | Line::Pick(l, _) => l,
        }
    }
}

/// The pages by their place in [`PAGES`].
const PLAYER: usize = 1;
const WEAPONS: usize = 2;
const POLICE: usize = 3;
const VEHICLES: usize = 4;
const TELEPORT: usize = 5;
const WORLD: usize = 6;
const CHAOS: usize = 7;
const INFO: usize = 8;
const CLOTHING: usize = 9;
const VEHICLE_TYPES: usize = 10;

/// The groups the vehicles are listed in, as the game's type and class of each sorts them.
const VEHICLE_GROUPS: [&str; 10] = [
    "Cars",
    "Pickups and off-road",
    "Vans and campers",
    "Trucks and machinery",
    "Service and military",
    "Bikes and quads",
    "Boats",
    "Aircraft",
    "Trains",
    "Trailers",
];

/// How many explosion types the slider goes through before it wraps; the game gives a type past its own
/// list a default one of its own.
const EXPLOSION_TYPES: i32 = 128;

/// The game's own gravity, in tenths of a metre a second squared: where the gravity number starts.
const GRAVITY_NORMAL: i32 = 98;
/// The keys that type a gravity number: digits on the row and the pad, minus and the decimal point.
const NUMBER_KEYS: [u16; 24] = [
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0xBD, 0x6D, 0xBE, 0x6E,
];

/// The character a [`NUMBER_KEYS`] key types.
fn number_char(vk: u16) -> Option<char> {
    match vk {
        0x30..=0x39 => Some(char::from(vk as u8)),
        0x60..=0x69 => Some(char::from((vk - 0x60) as u8 + b'0')),
        0xBD | 0x6D => Some('-'),
        0xBE | 0x6E => Some('.'),
        _ => None,
    }
}

/// Dollars as the game writes them: `$1,234,567`.
fn dollars(amount: u64) -> String {
    let digits = amount.to_string();
    let mut out = String::from("$");
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A typed gravity number (metres a second squared) in tenths: `None` when it is not a number.
fn gravity_typed(typed: &str) -> Option<i32> {
    let value: f64 = typed.parse().ok()?;
    value.is_finite().then(|| (value * 10.0).round().clamp(f64::from(i32::MIN + 1), f64::from(i32::MAX)) as i32)
}

/// The toggles kept on from one start to the next, as the toggles file names them.
const KEPT: [(&str, Flag); 5] = [
    ("invulnerable", Flag::Invulnerable),
    ("never wanted", Flag::NeverWanted),
    ("indestructible vehicle", Flag::VehicleInvulnerable),
    ("infinite ammo", Flag::InfiniteAmmo),
    ("infinite stamina", Flag::InfiniteStamina),
];
const TOGGLES_FILE: &str = "trainer-toggles.txt";
const HINTS: &str = "\u{2191}\u{2193} pick   \u{2190}\u{2192} change   Enter do   Bksp back";

/// Where the menu keeps its files: `LARP_DATA_DIR`, else `%LOCALAPPDATA%\larp`.
fn home() -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    set("LARP_DATA_DIR").or_else(|| set("LOCALAPPDATA").map(|base| base.join("larp")))
}

fn read_file(name: &str) -> String {
    home().and_then(|h| std::fs::read_to_string(h.join(name)).ok()).unwrap_or_default()
}

fn write_file(name: &str, text: &str) {
    let Some(home) = home() else { return };
    let _ = std::fs::create_dir_all(&home);
    if let Err(e) = std::fs::write(home.join(name), text) {
        tracing::warn!(error = %e, "Trainer: {name} not saved");
    }
}

/// Whether `name` holds every word of `search`, in any case.
fn holds_words(name: &str, search: &str) -> bool {
    let name = name.to_lowercase();
    search.split_whitespace().all(|word| name.contains(&word.to_lowercase()))
}

/// The places in `items` of those that match `search`.
fn shown(items: &[String], search: &str) -> Vec<usize> {
    (0..items.len()).filter(|&i| holds_words(&items[i], search)).collect()
}

/// The items an open list shows: those the search holds, and of a group of vehicles only that group's.
fn listed(status: &Status, what: Pick, items: &[String], search: &str) -> Vec<usize> {
    let mut shown = shown(items, search);
    if let Pick::VehicleGroup(group) = what {
        shown.retain(|&i| status.vehicle_groups.get(i) == Some(&group));
    }
    shown
}

/// The first of `rows` lines shown so that line `at` of `len` sits near the middle.
fn window(at: usize, len: usize, rows: usize) -> usize {
    at.saturating_sub(rows / 2).min(len.saturating_sub(rows))
}

/// The most characters of a details line on one row of the box.
const DETAIL_WIDTH: usize = 34;

/// `line` cut at spaces into rows of at most `width` characters (a word longer than that keeps a row of its
/// own), the rows after the first indented.
fn wrapped(line: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    for word in line.split_whitespace() {
        let room = if rows.is_empty() { width } else { width - 2 };
        if !row.is_empty() && row.chars().count() + 1 + word.chars().count() > room {
            rows.push(std::mem::take(&mut row));
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(word);
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows.into_iter().enumerate().map(|(i, r)| if i == 0 { r } else { format!("  {r}") }).collect()
}

/// The first letter in capitals.
fn capitalised(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The pages: a title and its lines. The first is the main page; each other holds one kind of thing, so a
/// line is found under the tab its name says.
const PAGES: &[(&str, &[Line])] = &[
    (
        "Pibby",
        &[
            Line::Page("Player", PLAYER),
            Line::Page("Weapons", WEAPONS),
            Line::Page("Police", POLICE),
            Line::Page("Vehicles", VEHICLES),
            Line::Page("Teleport", TELEPORT),
            Line::Page("Time and weather", WORLD),
            Line::Page("Clothing", CLOTHING),
            Line::Page("Chaos", CHAOS),
            Line::Page("Info", INFO),
        ],
    ),
    (
        "Player",
        &[
            Line::Do("Heal and armour", Ask::Heal),
            Line::Toggle("Invulnerable", Flag::Invulnerable),
            Line::Toggle("Infinite stamina", Flag::InfiniteStamina),
            Line::Slider("Cash", Slider::Cash),
            Line::Slider("Bank", Slider::Bank),
        ],
    ),
    (
        "Weapons",
        &[
            Line::Toggle("Infinite ammo", Flag::InfiniteAmmo),
            Line::Toggle("Explosive rounds", Flag::ExplosiveRounds),
            Line::Slider("Explosion type", Slider::Explosion),
            Line::Pick("Give gun now", Pick::GiveNow),
        ],
    ),
    (
        "Police",
        &[
            Line::Toggle("Never wanted", Flag::NeverWanted),
            Line::Slider("Wanted level", Slider::Wanted),
            Line::Do("Clear wanted level", Ask::ClearWanted),
        ],
    ),
    (
        "Vehicles",
        &[
            Line::Pick("Find a vehicle", Pick::Vehicles),
            Line::Page("Vehicles by type", VEHICLE_TYPES),
            Line::Do("Random vehicle", Ask::RandomVehicle),
            Line::Do("Repair vehicle", Ask::RepairVehicle),
            Line::Toggle("Indestructible vehicle", Flag::VehicleInvulnerable),
            Line::Toggle("Key cloner: unlock nearby", Flag::KeyCloner),
            Line::Show("Last spawned", Readout::LastVehicle),
        ],
    ),
    (
        "Teleport",
        &[
            Line::Do("To map cursor or marker", Ask::TeleportMap),
            Line::Do("Chase spot 1", Ask::TeleportSpot(0)),
            Line::Do("Chase spot 2", Ask::TeleportSpot(1)),
            Line::Do("Chase spot 3", Ask::TeleportSpot(2)),
            Line::Do("Chase spot 4", Ask::TeleportSpot(3)),
            Line::Do("Chase spot 5", Ask::TeleportSpot(4)),
            Line::Do("Chase spot 6", Ask::TeleportSpot(5)),
        ],
    ),
    (
        "Time and weather",
        &[
            Line::Slider("Hour", Slider::Hour),
            Line::Do("Sunrise", Ask::SetTime(6, 0)),
            Line::Do("Noon", Ask::SetTime(12, 0)),
            Line::Do("Sunset", Ask::SetTime(19, 0)),
            Line::Do("Midnight", Ask::SetTime(0, 0)),
            Line::Toggle("Freeze time", Flag::ClockPaused),
            Line::Slider("Weather", Slider::Weather),
            Line::Do("Freeze weather", Ask::WeatherFreeze),
            Line::Do("Normal weather", Ask::WeatherFree),
        ],
    ),
    (
        "Chaos",
        &[
            Line::Slider("Gravity", Slider::Gravity),
            Line::Do("Gravity back to 9.8", Ask::Gravity(GRAVITY_NORMAL)),
            Line::Toggle("Gravity affects player", Flag::GravityOnPlayer),
            Line::Do("Nearby peds brawl (test)", Ask::Brawl),
            Line::Toggle("Carmageddon: mad drivers", Flag::MadDrivers),
            Line::Toggle("Carmageddon: slippery cars", Flag::SlipperyCars),
        ],
    ),
    (
        "Info",
        &[
            Line::Show("Position", Readout::Position),
            Line::Show("Time", Readout::Clock),
            Line::Show("Weather", Readout::Weather),
            Line::Show("Wanted level", Readout::Wanted),
            Line::Pick("Live details", Pick::Details),
            Line::Do("Write a full report", Ask::Report),
        ],
    ),
    (
        "Clothing",
        &[
            Line::Pick("Wear a suit or outfit", Pick::Outfit),
            Line::Do("Strip", Ask::Clothes(0, 0)),
            Line::Do("Clothes back", Ask::Clothes(2, 0)),
            Line::Do("Log nearby clothes", Ask::Clothes(7, 0)),
        ],
    ),
    (
        "Vehicles by type",
        &[
            Line::Pick(VEHICLE_GROUPS[0], Pick::VehicleGroup(0)),
            Line::Pick(VEHICLE_GROUPS[1], Pick::VehicleGroup(1)),
            Line::Pick(VEHICLE_GROUPS[2], Pick::VehicleGroup(2)),
            Line::Pick(VEHICLE_GROUPS[3], Pick::VehicleGroup(3)),
            Line::Pick(VEHICLE_GROUPS[4], Pick::VehicleGroup(4)),
            Line::Pick(VEHICLE_GROUPS[5], Pick::VehicleGroup(5)),
            Line::Pick(VEHICLE_GROUPS[6], Pick::VehicleGroup(6)),
            Line::Pick(VEHICLE_GROUPS[7], Pick::VehicleGroup(7)),
            Line::Pick(VEHICLE_GROUPS[8], Pick::VehicleGroup(8)),
            Line::Pick(VEHICLE_GROUPS[9], Pick::VehicleGroup(9)),
        ],
    ),
];

static OPEN: AtomicBool = AtomicBool::new(false);

/// Whether the menu is open: the game gets no input while it is.
pub fn open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// Starts the menu's thread, once, if the menu is wanted.
pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if wanted() && STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new().name("trainer".into()).spawn(run);
    }
}

/// Reads the keys every 10 ms, works the menu and shows it again when it changed.
fn run() {
    let mut watched = vec![VK_F4, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RETURN, VK_BACK, VK_PRIOR, VK_NEXT, VK_HOME, VK_END, VK_SPACE];
    watched.extend(0x30..=0x39);
    watched.extend(0x41..=0x5A);
    watched.extend(NUMBER_KEYS.iter().filter(|k| !(0x30..=0x39).contains(*k)));
    let mut was = vec![false; watched.len()];
    let mut held = vec![0u32; watched.len()];
    let mut menu = Trainer::new();
    let mut shown: Option<View> = None;
    let mut looked = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(10));
        let mut process = 0;
        // SAFETY: plain queries; room for the answer.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        let ours = process == std::process::id();
        let mut pressed = Vec::new();
        for (i, &vk) in watched.iter().enumerate() {
            // SAFETY: a plain query.
            let down = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            held[i] = if down { held[i] + 1 } else { 0 };
            // Arrows and Page Up / Down held repeat: after 0.4 s, every 50 ms.
            let repeats = matches!(vk, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_PRIOR | VK_NEXT) && held[i] > 40 && held[i] % 5 == 0;
            if down && (!was[i] || repeats) {
                pressed.push(vk);
            }
            was[i] = down;
        }
        menu.frame(&pressed);
        if !open() {
            if shown.take().is_some() {
                crate::overlay::hide_left();
            }
            continue;
        }
        if pressed.is_empty() && shown.is_some() && looked.elapsed() < Duration::from_millis(100) {
            continue;
        }
        looked = Instant::now();
        let view = menu.view();
        if shown.as_ref() != Some(&view) {
            let v = view.clone();
            crate::overlay::show_painted_at_left(Arc::new(move |w, h| paint(&v, w, h)));
            shown = Some(view);
        }
    }
}

/// What is shown at a line's right.
#[derive(Clone, PartialEq)]
enum Right {
    Nothing,
    Page,
    Toggle(bool),
    /// A slider's value, with arrows while picked.
    Value(String),
    /// A readout of the game.
    Shown(String),
}

/// What is painted: the page's title, its lines, the line picked and what the last action said.
#[derive(Clone, PartialEq)]
struct View {
    title: String,
    lines: Vec<(String, Right)>,
    at: usize,
    footer: String,
    /// In a list longer than the box: where the lines shown start and how many of the whole they are,
    /// both as parts of it, for the bar at the right.
    scroll: Option<(f32, f32)>,
}

/// A canvas of RGB in [0, 1], `w` by `h`.
struct Canvas {
    w: u32,
    h: u32,
    px: Vec<[f32; 3]>,
}

fn rgb(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| f32::from(v) / 255.0)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

impl Canvas {
    fn blend(&mut self, x: i32, y: i32, c: [f32; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || a <= 0.0 {
            return;
        }
        let p = &mut self.px[(y as u32 * self.w + x as u32) as usize];
        *p = mix(*p, c, a.min(1.0));
    }

    /// A rectangle with corners rounded by `r`, its edges smoothed, at opacity `a`.
    #[allow(clippy::too_many_arguments)]
    fn round_rect(&mut self, x0: f32, y0: f32, w: f32, h: f32, r: f32, c: [f32; 3], a: f32) {
        for y in y0.floor() as i32..(y0 + h).ceil() as i32 {
            for x in x0.floor() as i32..(x0 + w).ceil() as i32 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let dx = (x0 + r - px).max(px - (x0 + w - r)).max(0.0);
                let dy = (y0 + r - py).max(py - (y0 + h - r)).max(0.0);
                let d = (dx * dx + dy * dy).sqrt() - r;
                let inside = (0.5 - d).clamp(0.0, 1.0);
                let edge = (x0 - px + 0.5).max(px - (x0 + w) + 0.5).max(y0 - py + 0.5).max(py - (y0 + h) + 0.5);
                let cover = inside * (1.0 - edge.clamp(0.0, 1.0));
                self.blend(x, y, c, cover * a);
            }
        }
    }
}

/// Text drawn by Windows (anti-aliased, in the system's Segoe UI) and blended onto a canvas in the
/// colour given: white on black into a bitmap of the canvas's size, its grey taken as cover.
struct Pen {
    dc: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    bits: *mut u8,
    w: u32,
    h: u32,
}

/// What a line of text is: where, how big and in what.
struct Words<'a> {
    text: &'a str,
    x: i32,
    y: i32,
    px: i32,
    bold: bool,
    colour: [f32; 3],
    alpha: f32,
    /// `x` is where it ends.
    right: bool,
}

impl Pen {
    fn new(w: u32, h: u32) -> Option<Pen> {
        use windows::Win32::Graphics::Gdi::*;
        // SAFETY: a memory DC and a top-down 32-bit DIB section of that size, ours until dropped.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            SelectObject(dc, bitmap.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
            Some(Pen { dc, bitmap, bits: bits.cast(), w, h })
        }
    }

    /// Writes `words` onto `canvas`; gives their width.
    fn write(&self, canvas: &mut Canvas, words: Words) -> i32 {
        use windows::Win32::Graphics::Gdi::*;
        let wide: Vec<u16> = words.text.encode_utf16().collect();
        let face: Vec<u16> = if words.bold { "Segoe UI Semibold" } else { "Segoe UI" }.encode_utf16().chain(Some(0)).collect();
        // SAFETY: our DC and bitmap; the font is made, used and deleted here.
        unsafe {
            let font = CreateFontW(
                -words.px,
                0,
                0,
                0,
                if words.bold { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                windows::core::PCWSTR(face.as_ptr()),
            );
            let old = SelectObject(self.dc, font.into());
            let mut extent = windows::Win32::Foundation::SIZE::default();
            let _ = GetTextExtentPoint32W(self.dc, &wide, &mut extent);
            let x = if words.right { words.x - extent.cx } else { words.x };
            std::ptr::write_bytes(self.bits, 0, (self.w * self.h * 4) as usize);
            let _ = TextOutW(self.dc, x, words.y, &wide);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize);
            let (y0, y1) = (words.y.max(0) as u32, ((words.y + words.px * 2).max(0) as u32).min(self.h));
            let (x0, x1) = (x.max(0) as u32, ((x + extent.cx + 2).max(0) as u32).min(self.w));
            for py in y0..y1 {
                for qx in x0..x1 {
                    let i = ((py * self.w + qx) * 4) as usize;
                    let cover = f32::from(pixels[i + 1]) / 255.0;
                    canvas.blend(qx as i32, py as i32, words.colour, cover * words.alpha);
                }
            }
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
            extent.cx
        }
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        // SAFETY: ours, made in `new`.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(self.bitmap.into());
            let _ = windows::Win32::Graphics::Gdi::DeleteDC(self.dc);
        }
    }
}

/// The box painted for an output `out_w` x `out_h`: its size and RGBA pixels.
fn paint(view: &View, out_w: u32, out_h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let scale = (out_h * 1000 / 1080).clamp(600, 3000);
    let (w, h) = size(scale);
    if w > out_w || h > out_h {
        return None;
    }
    let k = scale as f32 / 1000.0;
    let s = |v: u32| (v as f32 * k) as i32;
    let mut c = Canvas { w, h, px: vec![rgb(BODY_LOW); (w * h) as usize] };
    // Body: a dark gradient top to bottom.
    for y in 0..h {
        let row = mix(rgb(BODY_TOP), rgb(BODY_LOW), y as f32 / h as f32);
        for x in 0..w {
            c.px[(y * w + x) as usize] = row;
        }
    }
    // Header: rose into violet, left to right, a light sheen on its top half.
    let header = (s(HEADER) as u32).min(h);
    for y in 0..header {
        let sheen = (1.0 - y as f32 / header as f32 * 2.0).max(0.0) * 0.12;
        for x in 0..w {
            let p = mix(rgb(ROSE), rgb(VIOLET), x as f32 / w as f32);
            c.px[(y * w + x) as usize] = mix(p, [1.0; 3], sheen);
        }
    }
    let pen = Pen::new(w, h)?;
    let white = [1.0; 3];
    let say = |c: &mut Canvas, text: &str, x: i32, y: i32, px: i32, bold: bool, colour: [f32; 3], alpha: f32, right: bool| {
        pen.write(c, Words { text, x, y, px, bold, colour, alpha, right })
    };
    say(&mut c, "Pibby", s(PAD), s(13), s(34), true, white, 1.0, false);
    if view.title != "Pibby" {
        say(&mut c, &view.title, s(WIDTH - PAD), s(22), s(19), true, white, 0.95, true);
    }
    // Lines.
    let top = header as i32 + s(10);
    let first = view.at.saturating_sub(ROWS as usize - 1);
    for (n, (label, right_side)) in view.lines.iter().enumerate().skip(first).take(ROWS as usize) {
        let y = top + (n - first) as i32 * s(ROW);
        let picked = n == view.at;
        if picked {
            // A glow band, strongest on the left, and the rose bar.
            for yy in y..y + s(ROW) {
                for x in 0..w as i32 {
                    c.blend(x, yy, rgb(ROSE), 0.30 * (1.0 - x as f32 / w as f32) + 0.06);
                }
            }
            c.round_rect(s(6) as f32, (y + s(7)) as f32, s(4) as f32, (s(ROW) - s(14)) as f32, s(2) as f32, rgb(ROSE), 1.0);
        }
        let colour = if picked { rgb(TEXT) } else { rgb(DIM) };
        say(&mut c, label.as_str(), s(PAD + 8), y + s(7), s(18), picked, colour, 1.0, false);
        let right = s(WIDTH - PAD);
        match right_side {
            Right::Toggle(on) => {
                let (pw, ph) = (s(46) as f32, s(22) as f32);
                c.round_rect(right as f32 - pw, (y + s(7)) as f32, pw, ph, ph / 2.0, if *on { rgb(ON) } else { rgb(OFF) }, 1.0);
                let tag = if *on { "ON" } else { "OFF" };
                let ink = if *on { rgb(BODY_LOW) } else { rgb(DIM) };
                say(&mut c, tag, right - s(if *on { 14 } else { 11 }), y + s(10), s(12), true, ink, 1.0, true);
            }
            Right::Page => {
                say(&mut c, "\u{203a}", right, y + s(2), s(26), false, colour, 1.0, true);
            }
            Right::Value(v) => {
                if picked {
                    say(&mut c, "\u{203a}", right, y + s(4), s(22), false, rgb(ROSE), 1.0, true);
                    let width = say(&mut c, v, right - s(16), y + s(8), s(16), true, rgb(TEXT), 1.0, true);
                    say(&mut c, "\u{2039}", right - s(24) - width, y + s(4), s(22), false, rgb(ROSE), 1.0, true);
                } else {
                    say(&mut c, v, right, y + s(8), s(16), false, rgb(DIM), 1.0, true);
                }
            }
            Right::Shown(v) => {
                say(&mut c, v, right, y + s(8), s(16), true, rgb(TEXT), 1.0, true);
            }
            Right::Nothing => {}
        }
    }
    // A list's scroll bar: a thin rose bar at the right edge, as long as the part shown.
    if let Some((from, part)) = view.scroll {
        let span = (ROWS * ROW) as f32 * k;
        let length = (span * part).max(s(12) as f32);
        let y = top as f32 + (span - length) * (from / (1.0 - part).max(1.0e-3)).clamp(0.0, 1.0);
        c.round_rect((w as i32 - s(6)) as f32, y, s(3) as f32, length, s(1) as f32, rgb(ROSE), 0.85);
    }
    // Footer: what the last action said, for a few seconds after it, else the keys.
    let foot = top + ROWS as i32 * s(ROW) + s(6);
    let span = (w as i32 - 2 * s(PAD)).max(1);
    for x in s(PAD)..(w as i32 - s(PAD)) {
        c.blend(x, foot, mix(rgb(ROSE), rgb(VIOLET), (x - s(PAD)) as f32 / span as f32), 0.7);
    }
    say(&mut c, &view.footer, s(PAD), foot + s(11), s(15), false, rgb(DIM), 1.0, false);
    let out = c
        .px
        .iter()
        .map(|p| {
            let [r, g, b] = p.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            [r, g, b, 0xFF]
        })
        .collect();
    Some((w, h, out))
}

/// The menu's state.
struct Trainer {
    page: usize,
    at: usize,
    back: Vec<(usize, usize)>,
    never_wanted: bool,
    infinite_ammo: bool,
    infinite_stamina: bool,
    key_cloner: bool,
    invulnerable: bool,
    vehicle_invulnerable: bool,
    clock_paused: bool,
    explosive_rounds: bool,
    gravity_on_player: bool,
    mad_drivers: bool,
    slippery_cars: bool,
    wanted: i32,
    /// The vehicle picked in the game's list.
    model: u32,
    /// The gun given last.
    give: u32,
    /// The suit or outfit picked last.
    outfit: u32,
    hour: i32,
    weather: usize,
    /// The gravity asked for last, in tenths of a metre a second squared.
    gravity: i32,
    /// A gravity number being typed on its line, set with Enter.
    gravity_typing: Option<String>,
    /// An amount being typed on a money line.
    money_typing: Option<String>,
    /// The explosion type picked, in the game's own numbering.
    explosion: i32,
    /// The list open over the page, if one is.
    picking: Option<Picking>,
    /// The toggles kept from last time were asked for.
    restored: bool,
    /// The last action's words and when they changed: shown for a few seconds.
    said: (String, Option<Instant>),
    /// The menu's own words, the same way.
    note: (String, Option<Instant>),
}

/// How long what an action said is shown.
const SAID_FOR: Duration = Duration::from_secs(4);

impl Trainer {
    fn new() -> Trainer {
        Trainer {
            page: 0,
            at: 0,
            back: Vec::new(),
            never_wanted: false,
            infinite_ammo: false,
            infinite_stamina: false,
            key_cloner: false,
            invulnerable: false,
            vehicle_invulnerable: false,
            clock_paused: false,
            explosive_rounds: false,
            gravity_on_player: true,
            mad_drivers: false,
            slippery_cars: false,
            wanted: 0,
            model: 0,
            give: 0,
            outfit: 0,
            hour: 12,
            weather: 0,
            gravity: GRAVITY_NORMAL,
            gravity_typing: None,
            money_typing: None,
            explosion: 0,
            picking: None,
            restored: false,
            said: (String::new(), None),
            note: (String::new(), None),
        }
    }

    fn status() -> Status {
        ACTIONS.get().map(|a| (a.status)()).unwrap_or_default()
    }

    fn ask(ask: Ask) {
        if let Some(a) = ACTIONS.get() {
            (a.ask)(ask);
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note = (text.into(), Some(Instant::now()));
    }

    fn flag(&self, flag: Flag) -> bool {
        match flag {
            Flag::NeverWanted => self.never_wanted,
            Flag::Invulnerable => self.invulnerable,
            Flag::InfiniteAmmo => self.infinite_ammo,
            Flag::InfiniteStamina => self.infinite_stamina,
            Flag::KeyCloner => self.key_cloner,
            Flag::VehicleInvulnerable => self.vehicle_invulnerable,
            Flag::ClockPaused => self.clock_paused,
            Flag::ExplosiveRounds => self.explosive_rounds,
            Flag::GravityOnPlayer => self.gravity_on_player,
            Flag::MadDrivers => self.mad_drivers,
            Flag::SlipperyCars => self.slippery_cars,
        }
    }

    fn toggle(&mut self, flag: Flag) {
        match flag {
            Flag::NeverWanted => {
                self.never_wanted = !self.never_wanted;
                Self::ask(Ask::NeverWanted(self.never_wanted));
            }
            Flag::Invulnerable => {
                self.invulnerable = !self.invulnerable;
                Self::ask(Ask::Invulnerable(self.invulnerable));
            }
            Flag::InfiniteAmmo => {
                self.infinite_ammo = !self.infinite_ammo;
                Self::ask(Ask::InfiniteAmmo(self.infinite_ammo));
            }
            Flag::InfiniteStamina => {
                self.infinite_stamina = !self.infinite_stamina;
                Self::ask(Ask::InfiniteStamina(self.infinite_stamina));
            }
            Flag::KeyCloner => {
                self.key_cloner = !self.key_cloner;
                Self::ask(Ask::KeyCloner(self.key_cloner));
            }
            Flag::VehicleInvulnerable => {
                self.vehicle_invulnerable = !self.vehicle_invulnerable;
                Self::ask(Ask::VehicleInvulnerable(self.vehicle_invulnerable));
            }
            Flag::ClockPaused => {
                self.clock_paused = !self.clock_paused;
                Self::ask(Ask::ClockPaused(self.clock_paused));
            }
            Flag::ExplosiveRounds => {
                self.explosive_rounds = !self.explosive_rounds;
                Self::ask(Ask::ExplosiveRounds(if self.explosive_rounds { self.explosion } else { -1 }));
            }
            Flag::GravityOnPlayer => {
                self.gravity_on_player = !self.gravity_on_player;
                Self::ask(Ask::GravityOnPlayer(self.gravity_on_player));
            }
            Flag::MadDrivers => {
                self.mad_drivers = !self.mad_drivers;
                Self::ask(Ask::MadDrivers(self.mad_drivers));
            }
            Flag::SlipperyCars => {
                self.slippery_cars = !self.slippery_cars;
                Self::ask(Ask::SlipperyCars(self.slippery_cars));
            }
        }
        if KEPT.iter().any(|(_, f)| *f == flag) {
            let text: String = KEPT.iter().filter(|(_, f)| self.flag(*f)).map(|(name, _)| format!("{name}\n")).collect();
            write_file(TOGGLES_FILE, &text);
        }
    }

    /// The toggles that were on last time, turned on again.
    fn restore(&mut self) {
        let text = read_file(TOGGLES_FILE);
        let mut on = Vec::new();
        for line in text.lines() {
            if let Some((name, flag)) = KEPT.iter().find(|(name, _)| *name == line.trim())
                && !self.flag(*flag)
            {
                self.toggle(*flag);
                on.push(*name);
            }
        }
        if !on.is_empty() {
            self.say(format!("on from last time: {}", on.join(", ")));
        }
    }

    /// A vehicle as the menu shows it: its name, else its number in the game's list.
    fn vehicle_label(status: &Status, i: usize) -> String {
        Self::label(&status.vehicles, i)
    }

    /// An item of one of the game's lists as the menu shows it: its name, else its number in the list.
    fn label(list: &[String], i: usize) -> String {
        match list.get(i) {
            Some(name) if !name.is_empty() => name.clone(),
            _ => format!("No. {} of {}", i + 1, list.len()),
        }
    }

    fn slider(&self, status: &Status, slider: Slider) -> String {
        match slider {
            Slider::Wanted => format!("{}", self.wanted),
            Slider::Hour => format!("{:02}:00", self.hour),
            Slider::Weather => status.weathers.get(self.weather).cloned().unwrap_or_else(|| "loading".to_owned()),
            Slider::Gravity => match &self.gravity_typing {
                Some(typed) => format!("{typed}_ m/s2"),
                None if self.gravity == GRAVITY_NORMAL => "9.8 m/s2 (normal)".to_owned(),
                None => format!("{:.1} m/s2", f64::from(self.gravity) / 10.0),
            },
            Slider::Explosion => format!("type {}", self.explosion),
            Slider::Cash | Slider::Bank => match (&self.money_typing, if slider == Slider::Cash { status.cash } else { status.bank }) {
                (Some(typed), _) => format!("{}_", dollars(typed.parse().unwrap_or(0))),
                (None, Some(now)) => dollars(now),
                (None, None) => "\u{2014}".to_owned(),
            },
        }
    }

    /// A list's items as the menu shows them.
    fn items(status: &Status, what: Pick) -> Vec<String> {
        match what {
            Pick::Vehicles | Pick::VehicleGroup(_) => (0..status.vehicles.len()).map(|i| Self::vehicle_label(status, i)).collect(),
            Pick::GiveNow => (0..status.guns.len()).map(|i| Self::label(&status.guns, i)).collect(),
            Pick::Details => status.details.iter().flat_map(|d| wrapped(d, DETAIL_WIDTH)).collect(),
            Pick::Outfit => status.outfits.clone(),
        }
    }

    /// A list opened, on the item picked last.
    fn open_pick(&mut self, what: Pick) {
        let at = match what {
            Pick::Vehicles => self.model as usize,
            Pick::GiveNow => self.give as usize,
            Pick::Details | Pick::VehicleGroup(_) => 0,
            Pick::Outfit => self.outfit as usize,
        };
        let n = Self::items(&Self::status(), what).len();
        self.picking = Some(Picking { what, search: String::new(), at: at.min(n.saturating_sub(1)) });
    }

    /// The item at `index` of a whole list picked: the game asked.
    fn choose(&mut self, what: Pick, index: usize) {
        match what {
            Pick::Vehicles | Pick::VehicleGroup(_) => {
                self.model = index as u32;
                Self::ask(Ask::Model(self.model));
            }
            Pick::GiveNow => {
                self.give = index as u32;
                Self::ask(Ask::GiveGun(self.give));
            }
            // Read only: Enter does nothing.
            Pick::Details => {}
            Pick::Outfit => {
                self.outfit = index as u32;
                Self::ask(Ask::Clothes(1, self.outfit));
            }
        }
    }

    /// A key on an open list.
    fn pick_key(&mut self, vk: u16) {
        let Some(p) = &mut self.picking else { return };
        let status = Self::status();
        let items = Self::items(&status, p.what);
        let shown = listed(&status, p.what, &items, &p.search);
        let last = shown.len().saturating_sub(1);
        let page = ROWS as usize;
        let mut chosen = None;
        let mut close = false;
        match vk {
            VK_UP => p.at = if p.at == 0 { last } else { p.at - 1 },
            VK_DOWN => p.at = if p.at >= last { 0 } else { p.at + 1 },
            VK_LEFT | VK_PRIOR => p.at = p.at.saturating_sub(page),
            VK_RIGHT | VK_NEXT => p.at = (p.at + page).min(last),
            VK_HOME => p.at = 0,
            VK_END => p.at = last,
            VK_RETURN => chosen = shown.get(p.at).map(|&i| (p.what, i)),
            VK_BACK => {
                close = p.search.pop().is_none();
                p.at = 0;
            }
            VK_SPACE => {
                if !p.search.is_empty() && !p.search.ends_with(' ') {
                    p.search.push(' ');
                }
            }
            0x30..=0x39 | 0x41..=0x5A => {
                p.search.push(char::from(vk as u8).to_ascii_lowercase());
                p.at = 0;
            }
            _ => {}
        }
        if close {
            self.picking = None;
        }
        if let Some((what, index)) = chosen {
            self.choose(what, index);
        }
    }

    /// An open list as painted: the lines around the one picked, what was typed in the header, and how far
    /// down the list it is in the footer.
    fn pick_view(p: &mut Picking, status: &Status, fresh: Option<String>) -> View {
        let name = match p.what {
            Pick::Vehicles => "Vehicles",
            Pick::VehicleGroup(group) => VEHICLE_GROUPS.get(group as usize).copied().unwrap_or("Vehicles"),
            Pick::GiveNow => "Give gun now",
            Pick::Details => "Details",
            Pick::Outfit => "Wear",
        };
        let last_one = match p.what {
            Pick::Vehicles | Pick::VehicleGroup(_) => status.last_vehicle,
            Pick::GiveNow | Pick::Details | Pick::Outfit => None,
        };
        let items = Self::items(status, p.what);
        let shown = listed(status, p.what, &items, &p.search);
        let title = if p.search.is_empty() { name.to_owned() } else { format!("\u{201c}{}\u{201d}", p.search.trim_end()) };
        let empty = |line: &str, hint: &str| View {
            title: title.clone(),
            lines: vec![(line.to_owned(), Right::Nothing)],
            at: 0,
            footer: fresh.clone().unwrap_or_else(|| hint.to_owned()),
            scroll: None,
        };
        if items.is_empty() {
            return empty("Loading the list", "the game has not listed them yet");
        }
        if shown.is_empty() {
            return empty("Nothing matches", "Bksp takes a letter back");
        }
        p.at = p.at.min(shown.len() - 1);
        let rows = ROWS as usize;
        let first = window(p.at, shown.len(), rows);
        let lines = shown[first..]
            .iter()
            .take(rows)
            .map(|&i| {
                let right = if Some(i) == last_one { Right::Shown("last".to_owned()) } else { Right::Nothing };
                (items[i].clone(), right)
            })
            .collect();
        let len = shown.len() as f32;
        View {
            title,
            lines,
            at: p.at - first,
            footer: fresh.unwrap_or_else(|| {
                let enter = match p.what {
                    Pick::Details => "read only",
                    Pick::Outfit => "Enter wear",
                    Pick::Vehicles | Pick::VehicleGroup(_) | Pick::GiveNow => "Enter spawn",
                };
                format!("{} of {}   type to search   {enter}", p.at + 1, shown.len())
            }),
            scroll: (shown.len() > rows).then(|| (first as f32 / len, rows as f32 / len)),
        }
    }

    fn readout(&self, status: &Status, what: Readout) -> String {
        let dash = || "\u{2014}".to_owned();
        match what {
            Readout::Position => status.position.map_or_else(dash, |p| format!("{:.0}, {:.0}, {:.0}", p[0], p[1], p[2])),
            Readout::Clock => status.clock.map_or_else(dash, |(h, m)| format!("{h:02}:{m:02}")),
            Readout::Weather => status.weather.clone().unwrap_or_else(dash),
            Readout::Wanted => status.wanted.map_or_else(dash, |w| w.to_string()),
            Readout::LastVehicle => status.last_vehicle.map_or_else(dash, |i| Self::vehicle_label(status, i)),
        }
    }

    fn view(&mut self) -> View {
        let title = PAGES[self.page].0;
        // What the last action said, while it is new.
        if let Some(a) = ACTIONS.get() {
            let last = (a.last)();
            if last != self.said.0 {
                self.said = (last, Some(Instant::now()));
            }
        }
        let fresh = [&self.said, &self.note]
            .into_iter()
            .filter(|(text, when)| !text.is_empty() && when.is_some_and(|w| w.elapsed() < SAID_FOR))
            .max_by_key(|(_, when)| *when)
            .map(|(text, _)| capitalised(text));
        let status = Self::status();
        if let Some(p) = &mut self.picking {
            return Self::pick_view(p, &status, fresh);
        }
        let lines = PAGES[self.page].1;
        let footer = fresh.unwrap_or_else(|| HINTS.to_owned());
        let lines = lines
            .iter()
            .map(|&l| match l {
                Line::Page(label, _) => (label.to_owned(), Right::Page),
                Line::Do(label, _) => (label.to_owned(), Right::Nothing),
                Line::Toggle(label, f) => (label.to_owned(), Right::Toggle(self.flag(f))),
                Line::Slider(label, s) => (label.to_owned(), Right::Value(self.slider(&status, s))),
                Line::Show(label, r) => (label.to_owned(), Right::Shown(self.readout(&status, r))),
                Line::Pick(label, _) => (label.to_owned(), Right::Page),
            })
            .collect();
        View { title: title.to_owned(), lines, at: self.at, footer, scroll: None }
    }

    /// Left (-1) or Right (+1) on a slider: its value moved and the game asked at once.
    fn slide(&mut self, slider: Slider, by: i32) {
        match slider {
            Slider::Wanted => {
                self.wanted = (self.wanted + by).clamp(0, 6);
                Self::ask(Ask::SetWanted(self.wanted));
            }
            Slider::Hour => {
                self.hour = (self.hour + by).rem_euclid(24);
                Self::ask(Ask::SetTime(self.hour, 0));
            }
            Slider::Weather => {
                let n = Self::status().weathers.len();
                if n == 0 {
                    return;
                }
                self.weather = (self.weather as i64 + i64::from(by)).rem_euclid(n as i64) as usize;
                Self::ask(Ask::Weather(self.weather));
            }
            Slider::Gravity => {
                // Enter sets a typed number (one that is not a number is dropped); Left / Right add tenths.
                if by == 0
                    && let Some(typed) = self.gravity_typing.take()
                {
                    match gravity_typed(&typed) {
                        Some(tenths) => self.gravity = tenths,
                        None => return,
                    }
                } else {
                    self.gravity_typing = None;
                    self.gravity = self.gravity.saturating_add(by);
                }
                Self::ask(Ask::Gravity(self.gravity));
            }
            Slider::Explosion => {
                if by != 0 {
                    self.explosion = (self.explosion + by).rem_euclid(EXPLOSION_TYPES);
                    if self.explosive_rounds {
                        Self::ask(Ask::ExplosiveRounds(self.explosion));
                    }
                }
            }
            // Enter ends a typed amount, which was set as it was typed.
            Slider::Cash | Slider::Bank => self.money_typing = None,
        }
    }

    /// A page opened: its sliders start where the game is.
    fn enter(&mut self, page: usize) {
        let status = Self::status();
        match page {
            POLICE => self.wanted = status.wanted.unwrap_or(self.wanted).clamp(0, 6),
            WORLD => {
                self.hour = status.clock.map_or(self.hour, |(h, _)| h);
                if let Some(now) = &status.weather
                    && let Some(i) = status.weathers.iter().position(|w| w == now)
                {
                    self.weather = i;
                }
            }
            _ => {}
        }
        self.back.push((self.page, self.at));
        (self.page, self.at) = (page, 0);
    }

    /// Keys taken once a frame.
    fn frame(&mut self, pressed: &[u16]) {
        if !self.restored && ACTIONS.get().is_some() {
            self.restored = true;
            self.restore();
        }
        for &vk in pressed {
            let open = open();
            if vk == VK_F4 {
                OPEN.store(!open, Ordering::Relaxed);
                continue;
            }
            if !open {
                continue;
            }
            if self.picking.is_some() {
                self.pick_key(vk);
                continue;
            }
            let lines = PAGES[self.page].1;
            let line = lines[self.at];
            // On the gravity line: digits, minus and a point type a number, Backspace takes one back, Page Up /
            // Down add or take a whole one.
            if matches!(line, Line::Slider(_, Slider::Gravity)) {
                if let Some(c) = number_char(vk) {
                    self.gravity_typing.get_or_insert_with(String::new).push(c);
                    continue;
                }
                match vk {
                    VK_BACK if self.gravity_typing.is_some() => {
                        if let Some(typed) = &mut self.gravity_typing {
                            typed.pop();
                        }
                        if self.gravity_typing.as_ref().is_some_and(String::is_empty) {
                            self.gravity_typing = None;
                        }
                        continue;
                    }
                    VK_PRIOR | VK_NEXT => {
                        self.slide(Slider::Gravity, if vk == VK_NEXT { -10 } else { 10 });
                        continue;
                    }
                    _ => {}
                }
            }
            // On a money line: digits type an amount, set as it is typed; Backspace takes one back.
            if let Line::Slider(_, s @ (Slider::Cash | Slider::Bank)) = line {
                let digit = number_char(vk).filter(char::is_ascii_digit);
                if digit.is_some() || (vk == VK_BACK && self.money_typing.is_some()) {
                    let mut typed = self.money_typing.take().unwrap_or_default();
                    match digit {
                        Some(c) if typed.len() < 9 => typed.push(c),
                        Some(_) => {}
                        None => {
                            typed.pop();
                        }
                    }
                    if let Ok(amount) = typed.parse() {
                        Self::ask(if s == Slider::Cash { Ask::SetCash(amount) } else { Ask::SetBank(amount) });
                    }
                    self.money_typing = (!typed.is_empty()).then_some(typed);
                    continue;
                }
            }
            if matches!(vk, VK_UP | VK_DOWN) {
                self.gravity_typing = None;
                self.money_typing = None;
            }
            match vk {
                VK_UP => self.at = (self.at + lines.len() - 1) % lines.len(),
                VK_DOWN => self.at = (self.at + 1) % lines.len(),
                VK_LEFT | VK_RIGHT => {
                    if let Line::Slider(_, s) = line {
                        self.slide(s, if vk == VK_LEFT { -1 } else { 1 });
                    }
                }
                VK_BACK => match self.back.pop() {
                    Some((page, at)) => (self.page, self.at) = (page, at),
                    None => OPEN.store(false, Ordering::Relaxed),
                },
                VK_RETURN => match line {
                    Line::Page(_, to) => self.enter(to),
                    Line::Do(_, ask) => {
                        if let Ask::Gravity(tenths) = ask {
                            self.gravity = tenths;
                            self.gravity_typing = None;
                        }
                        Self::ask(ask);
                    }
                    Line::Slider(_, s) => self.slide(s, 0),
                    Line::Toggle(_, f) => self.toggle(f),
                    Line::Show(..) => {}
                    Line::Pick(_, what) => self.open_pick(what),
                },
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A typed gravity number is read whatever its size or sign, in tenths; the number keys type it.
    #[test]
    fn typed_gravity_reads_any_number() {
        assert_eq!(dollars(0), "$0");
        assert_eq!(dollars(17_517), "$17,517");
        assert_eq!(dollars(998_820_995), "$998,820,995");
        assert_eq!(gravity_typed("9.8"), Some(98));
        assert_eq!(gravity_typed("-25"), Some(-250));
        assert_eq!(gravity_typed("0"), Some(0));
        assert_eq!(gravity_typed("1000000"), Some(10_000_000));
        assert_eq!(gravity_typed("-"), None);
        assert_eq!(gravity_typed("1.2.3"), None);
        let typed: String = [0x31, 0xBD, 0x6E, 0x65].into_iter().filter_map(number_char).collect();
        assert_eq!(typed, "1-.5");
    }

    /// A long details line wraps at spaces into indented rows that fit.
    #[test]
    fn details_wrap_to_the_box() {
        let rows = wrapped("function GIVE_WEAPON: found at 0x7ff6a1b2c3d4 (image +0x246d950)", DETAIL_WIDTH);
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|r| r.chars().count() <= DETAIL_WIDTH));
        assert!(rows[1].starts_with("  "));
        assert_eq!(wrapped("frame: 12", DETAIL_WIDTH), vec!["frame: 12".to_owned()]);
        assert_eq!(wrapped("", DETAIL_WIDTH), vec![String::new()]);
    }

    /// Every page a line opens is there, every line fits, and a view paints in each format.
    #[test]
    fn pages_hold_together_and_paint() {
        for (_, lines) in PAGES {
            assert!(lines.len() <= ROWS as usize);
            for l in *lines {
                assert!(l.label().len() <= 26, "{}", l.label());
                if let Line::Page(_, to) = l {
                    assert!(*to < PAGES.len());
                }
            }
        }
        let view = View {
            title: "Player".into(),
            lines: vec![
                ("Heal".into(), Right::Nothing),
                ("Wanted level".into(), Right::Value("2".into())),
                ("Never wanted".into(), Right::Toggle(true)),
                ("Time".into(), Right::Shown("12:00".into())),
            ],
            at: 1,
            footer: HINTS.into(),
            scroll: None,
        };
        let list = Trainer::pick_view(&mut Picking { what: Pick::Vehicles, search: String::new(), at: 40 }, &sample(), None);
        assert!(list.scroll.is_some());
        for view in [view, list] {
            let (w, h, out) = paint(&view, 1920, 1080).unwrap();
            assert_eq!((w, h), size(1000));
            assert_eq!(out.len(), (w * h) as usize);
        }
        assert!(paint(&Trainer::new().view(), 200, 100).is_none());
    }

    #[test]
    fn a_group_lists_only_its_own_vehicles() {
        let mut status = sample();
        status.vehicle_groups = (0..120).map(|i| if i % 3 == 0 { 6 } else { 0 }).collect();
        let view = Trainer::pick_view(&mut Picking { what: Pick::VehicleGroup(6), search: String::new(), at: 0 }, &status, None);
        assert_eq!(view.title, "Boats");
        assert!(view.footer.starts_with("1 of 40"), "{}", view.footer);
        let items = Trainer::items(&status, Pick::VehicleGroup(6));
        assert!(listed(&status, Pick::VehicleGroup(6), &items, "").iter().all(|i| i % 3 == 0));
    }

    /// A made-up list of vehicles, some without a name.
    fn sample() -> Status {
        let names = ["Box truck", "City bus", "", "Coupe", "Dirt bike", "Fire truck", "Hatchback", "Pickup", "Sports car", "Van"];
        let vehicles = (0..120).map(|i| if names[i % 10].is_empty() { String::new() } else { format!("{} {}", names[i % 10], i / 10 + 1) }).collect();
        Status { vehicles, last_vehicle: Some(41), ..Default::default() }
    }

    #[test]
    fn typing_narrows_the_list() {
        let names: Vec<String> = ["Banshee", "Bison", "", "Comet", "City bus"].iter().map(|s| s.to_string()).collect();
        assert_eq!(shown(&names, ""), vec![0, 1, 2, 3, 4]);
        assert_eq!(shown(&names, "b"), vec![0, 1, 4]);
        assert_eq!(shown(&names, "BI"), vec![1]);
        assert_eq!(shown(&names, "bus ci"), vec![4]);
        assert!(shown(&names, "zz").is_empty());
    }

    #[test]
    fn the_picked_line_stays_in_view() {
        assert_eq!(window(0, 100, 10), 0);
        assert_eq!(window(7, 100, 10), 2);
        assert_eq!(window(99, 100, 10), 90);
        assert_eq!(window(3, 4, 10), 0);
        let mut p = Picking { what: Pick::Vehicles, search: "truck".into(), at: 500 };
        let view = Trainer::pick_view(&mut p, &sample(), None);
        assert_eq!(p.at, 23, "held to the last of the 24 trucks");
        assert_eq!(view.lines[view.at].0, "Fire truck 12");
        assert!(view.footer.starts_with("24 of 24"));
        let view = Trainer::pick_view(&mut Picking { what: Pick::Vehicles, search: "zz".into(), at: 0 }, &sample(), None);
        assert_eq!(view.lines[0].0, "Nothing matches");
    }
    /// The menu as a BMP where `LARP_TRAINER_PREVIEW` says (`cargo test -p larp-gpu trainer_preview -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn trainer_preview() {
        let Some(path) = std::env::var_os("LARP_TRAINER_PREVIEW") else { return };
        let view = Trainer::pick_view(&mut Picking { what: Pick::Vehicles, search: String::new(), at: 40 }, &sample(), None);
        let (w, h, out) = paint(&view, 1920, 1080).unwrap();
        let mut bmp = Vec::new();
        let row = w as usize * 4;
        let size = 54 + row * h as usize;
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(size as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(w as i32).to_le_bytes());
        bmp.extend_from_slice(&(-(h as i32)).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        for [r, g, b, a] in out {
            bmp.extend_from_slice(&[b, g, r, a]);
        }
        std::fs::write(path, bmp).unwrap();
    }

}
