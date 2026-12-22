//! Ekrany programu, stylizowane na ScanDisk z MS-DOS.
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bench::{self, Bench, SharedBench};
use crate::gfx::*;
use crate::scan::{self, Cell, Checks, Ctl, End, HIST, Mode, Scan, Shared, State};
use crate::win::{self, Disk, Part};

#[path = "draw.rs"]
mod draw;


#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Enter,
    Esc,
    Char(char),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Loading,
    NeedAdmin,
    Select,
    Smart,
    Help,
    Checks,
    Scan,
    Monitor,
    Tests,
    ConfirmStop,
    Summary,
    Errors,
    Message,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Pick(usize),
    Go(View),
    Elevate,
    Demo,
    Refresh,
    Mode,
    Theme,
    Check,
    Start,
    Pause,
    Bench,
    StopTests,
    Stop,
    Save,
    Home,
    Quit,
}

struct Hit {
    x: usize,
    y: usize,
    w: usize,
    act: Act,
}

pub struct App {
    /// wielkość ekranu w znakach
    pub w: usize,
    pub h: usize,
    pub view: View,
    pub disks: Vec<Disk>,
    pub sel: usize,
    top: usize,
    pub mode: Mode,
    /// motyw nocny (czarne tło) zamiast niebiesko-szarego
    pub night: bool,
    pub admin: bool,
    pub quit: bool,
    pub shared: Option<Shared>,
    pub bench: Option<SharedBench>,
    pub ctl: Arc<Ctl>,
    pub checks: Checks,
    message: Vec<String>,
    scroll: usize,
    focus: usize,
    buttons: Vec<(char, Act)>,
    hits: Vec<Hit>,
    rx: Option<Receiver<Vec<Disk>>>,
    fixed: Option<Disk>,
    born: Instant,
}

pub fn size(b: u64) -> String {
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1000.0 && u < 5 {
        v /= 1024.0;
        u += 1;
    }
    let p = if u == 0 || v >= 100.0 { 0 } else if v >= 10.0 { 1 } else { 2 };
    format!("{v:.p$} {}", ["B", "KB", "MB", "GB", "TB", "PB"][u]).replace('.', ",")
}
fn speed(b: f64) -> String {
    if b <= 0.0 || b == f64::MAX { "-".into() } else { format!("{:.0} MB/s", b / 1e6) }
}
fn time(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { s.chars().take(n.saturating_sub(2)).chain("..".chars()).collect() }
}
pub fn num(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(' ');
        }
        o.push(c);
    }
    o
}
fn level(l: u8) -> u8 {
    [LGREEN, YELLOW, LRED][l.min(2) as usize]
}

pub fn demo_disk() -> Disk {
    let gb = 1u64 << 30;
    let mut d = Disk {
        path: "DEMO".into(),
        title: "Dysk 9".into(),
        model: "QUANTUM FIREBALL 2k (demo)".into(),
        serial: "DEMO-1996".into(),
        firmware: "A1.0".into(),
        bus: "SATA".into(),
        ssd: Some(false),
        trim: Some(false),
        size: 32 * gb,
        lsec: 512,
        psec: 4096,
        style: "GPT".into(),
        demo: true,
        ..Default::default()
    };
    let p = |num, start, len, kind: &str, fs: &str, mount: &str, label: &str, free| Part {
        num,
        start,
        len,
        kind: kind.into(),
        fs: fs.into(),
        mount: mount.into(),
        label: label.into(),
        free,
        cluster: 4096,
        ..Default::default()
    };
    d.parts = vec![
        p(1, 1 << 20, 1 << 28, "System EFI", "FAT32", "", "EFI", None),
        p(2, gb / 2, 20 * gb, "Dane podstawowe", "NTFS", "C:", "GRY", Some(11 * gb)),
        p(3, 21 * gb, 10 * gb, "Linux", "ext4", "", "slackware", Some(6 * gb)),
    ];
    let mut v = [0u8; 512];
    for (i, (id, cur, raw)) in [(5u8, 100u8, 8u32), (9, 60, 34012), (12, 99, 1996), (194, 60, 41), (197, 98, 12), (198, 100, 0), (199, 100, 0)].iter().enumerate() {
        let o = 2 + i * 12;
        v[o] = *id;
        v[o + 3] = *cur;
        v[o + 5..o + 9].copy_from_slice(&raw.to_le_bytes());
    }
    d.health = win::parse_ata(&v, false, "").unwrap();
    d
}

impl App {
    pub fn new(fixed: Option<Disk>) -> App {
        let admin = win::is_admin();
        let mut a = App {
            w: MIN_W,
            h: MIN_H,
            view: View::Loading,
            disks: vec![],
            sel: 0,
            top: 0,
            mode: Mode::Full,
            night: false,
            admin,
            quit: false,
            shared: None,
            bench: None,
            ctl: Arc::default(),
            checks: Arc::default(),
            message: vec![],
            scroll: 0,
            focus: 0,
            buttons: vec![],
            hits: vec![],
            rx: None,
            fixed,
            born: Instant::now(),
        };
        a.refresh();
        a
    }

    fn refresh(&mut self) {
        self.view = View::Loading;
        if let Some(d) = &self.fixed {
            self.disks = vec![d.clone()];
            self.go(View::Select);
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || tx.send(win::disks()));
        self.rx = Some(rx);
    }

    fn go(&mut self, v: View) {
        self.view = v;
        self.focus = 0;
        self.scroll = 0;
    }

    fn rows(&self) -> Vec<(usize, Option<usize>)> {
        let it = self.disks.iter().enumerate();
        it.flat_map(|(i, d)| std::iter::once((i, None)).chain((0..d.parts.len()).map(move |p| (i, Some(p))))).collect()
    }
    fn target(&self) -> Option<(&Disk, Option<usize>)> {
        self.rows().get(self.sel).map(|&(d, p)| (&self.disks[d], p))
    }
    pub fn scanning(&self) -> bool {
        self.shared.as_ref().is_some_and(|s| s.lock().unwrap().end.is_none())
    }

    pub fn tick(&mut self) {
        if let Some(d) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.rx = None;
            self.disks = d;
            self.sel = self.sel.min(self.rows().len().saturating_sub(1));
            self.go(if self.admin { View::Select } else { View::NeedAdmin });
        }
        if matches!(self.view, View::Scan | View::Monitor | View::ConfirmStop) && !self.scanning() {
            self.go(View::Summary);
        }
    }

    pub fn close_request(&mut self) {
        self.ctl.stop.store(true, Relaxed);
        self.quit = true;
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Pick(i) => self.sel = i,
            Act::Go(v) => self.go(v),
            Act::Elevate => {
                if win::relaunch_as_admin() {
                    self.quit = true;
                }
            }
            Act::Demo => {
                self.fixed = Some(demo_disk());
                self.sel = 0;
                self.refresh();
            }
            Act::Refresh => self.refresh(),
            Act::Theme => self.night = !self.night,
            Act::Mode => self.mode = self.mode.next(),
            Act::Check => {
                let Some((d, _)) = self.target() else { return };
                if !self.admin && !d.demo && !d.image {
                    self.go(View::NeedAdmin);
                    return;
                }
                let (d, c) = (d.clone(), Checks::default());
                self.checks = c.clone();
                std::thread::spawn(move || scan::preflight(&d, &c));
                self.go(View::Checks);
            }
            Act::Start => {
                let Some((d, p)) = self.target() else { return };
                let d = d.clone();
                match scan::source(&d) {
                    Ok(src) => {
                        let sh = Arc::new(Mutex::new(Scan::new(&d, p, self.mode, scan::CELLS)));
                        self.ctl = Arc::default();
                        self.shared = Some(sh.clone());
                        let ctl = self.ctl.clone();
                        std::thread::spawn(move || scan::run(d, src, sh, ctl));
                        self.go(View::Scan);
                    }
                    Err(e) => {
                        self.message = vec!["Nie można otworzyć dysku do odczytu:".into(), format!("{}.", scan::error_text(e))];
                        self.go(View::Message);
                    }
                }
            }
            Act::Bench => {
                let Some((d, _)) = self.target() else { return };
                if !self.admin && !d.demo && !d.image {
                    self.go(View::NeedAdmin);
                    return;
                }
                let d = d.clone();
                let sh = Arc::new(Mutex::new(Bench::new(format!("{}: {} ({} {})", d.title, d.model, d.kind(), d.bus))));
                self.ctl = Arc::default();
                self.bench = Some(sh.clone());
                let (ctl, k) = (self.ctl.clone(), bench::scale(&d));
                let src = d.clone();
                std::thread::spawn(move || bench::run(d, Box::new(move || scan::source(&src)), sh, ctl, k));
                self.go(View::Tests);
            }
            Act::StopTests => self.ctl.stop.store(true, Relaxed),
            Act::Pause => {
                self.ctl.pause.fetch_xor(true, Relaxed);
            }
            Act::Stop => {
                self.ctl.stop.store(true, Relaxed);
                self.go(View::Scan);
            }
            Act::Save => {
                self.message = match self.save() {
                    Ok(p) => vec!["Raport zapisano w pliku:".into(), cut(&p, 56)],
                    Err(e) => vec!["Nie udało się zapisać raportu:".into(), cut(&e.to_string(), 56)],
                };
                self.go(View::Message);
            }
            Act::Home => {
                self.shared = None;
                self.bench = None;
                self.refresh();
            }
            Act::Quit => self.close_request(),
        }
    }

    pub fn key(&mut self, k: Key) {
        self.handle(k);
        self.draw(); // kolejny klawisz ma trafić w przyciski nowego ekranu
    }

    fn handle(&mut self, k: Key) {
        let n = self.buttons.len();
        let step = |v: usize, d: isize| v.saturating_add_signed(d);
        let mv = |k| match k {
            Key::Up => -1,
            Key::Down => 1,
            Key::PageUp => -10,
            Key::PageDown => 10,
            _ => 0,
        };
        match k {
            Key::Left if n > 0 => self.focus = (self.focus + n - 1) % n,
            Key::Right if n > 0 => self.focus = (self.focus + 1) % n,
            Key::Enter => {
                if let Some(&(_, a)) = self.buttons.get(self.focus) {
                    self.act(a);
                }
            }
            Key::Esc => match self.view {
                View::Smart | View::Help | View::Checks | View::NeedAdmin if self.scanning() => self.go(View::Scan),
                View::Smart | View::Help | View::Checks | View::NeedAdmin => self.go(View::Select),
                View::Scan => self.go(View::ConfirmStop),
                View::ConfirmStop | View::Monitor => self.go(View::Scan),
                View::Tests if self.bench.as_ref().is_some_and(|b| b.lock().unwrap().end) => self.act(Act::Home),
                View::Tests => self.act(Act::StopTests),
                View::Errors => self.go(if self.scanning() { View::Scan } else { View::Summary }),
                View::Message => self.go(self.back_view()),
                View::Summary => self.act(Act::Home),
                View::Select | View::Loading => self.act(Act::Quit),
            },
            Key::Char(c) => {
                if let Some(&(_, a)) = self.buttons.iter().find(|b| b.0 == c) {
                    self.act(a);
                } else if c == 'K' {
                    self.act(Act::Theme);
                }
            }
            _ if self.view == View::Select => {
                self.sel = step(self.sel, mv(k)).min(self.rows().len().saturating_sub(1));
            }
            _ => self.scroll = step(self.scroll, mv(k)),
        }
    }

    fn back_view(&self) -> View {
        if self.bench.is_some() { View::Tests } else if self.shared.is_some() { View::Summary } else { View::Select }
    }

    pub fn click(&mut self, x: usize, y: usize) {
        if let Some(a) = self.hits.iter().rev().find(|h| h.y == y && (h.x..h.x + h.w).contains(&x)).map(|h| h.act) {
            self.act(a);
        }
    }

    fn save(&self) -> std::io::Result<String> {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
        let docs = std::path::Path::new(&home).join("Documents");
        let dir = if docs.is_dir() { docs } else { home.into() };
        let now = now();
        let path = dir.join(format!("ScanDisk2k {}.txt", now.replace(':', ".")));
        let text = match (&self.bench, &self.shared) {
            (Some(b), _) => bench::report(&b.lock().unwrap(), &now),
            (_, Some(g)) => report(&g.lock().unwrap(), self.target().map(|t| t.0), &now),
            _ => return Err(std::io::Error::other("brak wyników")),
        };
        std::fs::write(&path, text)?;
        Ok(path.display().to_string())
    }
}

fn verdict(g: &Scan) -> (Vec<String>, u8) {
    let bad = g.bad_bytes + g.unread > 0;
    let found = if bad { "Znaleziono uszkodzone sektory. Zrób kopię danych!" } else { "Uszkodzonych sektorów nie znaleziono." };
    match &g.end {
        Some(End::Lost(e)) => (vec!["Skan przerwany: utracono kontakt z dyskiem".into(), format!("({}).", scan::error_text(*e)), found.into()], 2),
        Some(End::Cancelled) => (vec!["Skan przerwany przez użytkownika.".into(), format!("W zbadanej części: {}", found.to_lowercase())], bad as u8),
        _ if bad => (vec![found.into(), "Dysk może wymagać wymiany.".into()], 2),
        _ if g.weak_bytes > 0 => (vec![found.into(), "Część odczytów udała się dopiero po ponowieniu.".into()], 1),
        _ if g.mode == Mode::Quick => (vec![found.into(), "To próbkowanie: zbadano tylko część powierzchni.".into()], 0),
        _ if g.mode == Mode::Used => (vec![found.into(), "Wolnego miejsca nie sprawdzano.".into()], 0),
        _ => (vec![found.into(), "Cała powierzchnia została odczytana.".into()], 0),
    }
}

fn now() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn report(g: &Scan, d: Option<&Disk>, now: &str) -> String {
    let mut o = format!("ScanDisk 2k - raport z {now}\r\n{}\r\n\r\nObiekt:      {}\r\n", "=".repeat(60), g.title);
    let mut line = |k: &str, v: String| o.push_str(&format!("{k:<13}{v}\r\n"));
    if let Some(d) = d {
        line("Model:", format!("{} ({} {})", d.model, d.kind(), d.bus));
        line("Nr seryjny:", d.serial.clone());
        line("Firmware:", d.firmware.clone());
        line("S.M.A.R.T.:", d.health.verdict().0.into());
        for (k, v, _) in &d.health.rows {
            line("", format!("{k}: {v}"));
        }
    }
    line("Tryb:", g.mode.label().into());
    line("Wynik:", verdict(g).0.join(" "));
    line("Odczytano:", format!("{} z {}", size(g.read), size(g.len)));
    line("Czas:", time(g.elapsed));
    line("Prędkość:", format!("średnia {}, min {}, maks {}", speed(g.average()), speed(g.min), speed(g.max)));
    line("Uszkodzone:", format!("{} sektorów po {} B", g.bad_bytes / g.sector, g.sector));
    line("Słabe:", format!("{} sektorów", g.weak_bytes.div_ceil(g.sector)));
    line("Niezbadane:", size(g.unread));
    o.push_str("\r\nCzasy odpowiedzi (bloki 1 MB):\r\n");
    for (h, n) in HIST.iter().zip(g.hist) {
        o.push_str(&format!("  {h:<10}{n}\r\n"));
    }
    o.push_str("\r\nBłędy (LBA w jednostkach 512 B):\r\n");
    for s in &g.spots {
        o.push_str(&format!(
            "  {:<14} {:>8} B  {}  {}  {}\r\n",
            s.off / 512,
            s.len,
            if s.bad { "USZKODZONY" } else { "słaby     " },
            s.place,
            scan::error_text(s.err)
        ));
        for f in &s.files {
            o.push_str(&format!("      {f}\r\n"));
        }
    }
    if g.spots.is_empty() {
        o.push_str("  brak\r\n");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(a: &mut App, name: &str) {
        let s = a.draw();
        for c in &s.cells {
            let g = glyph(c.c);
            assert!(c.c == '?' || g != glyph('?'), "brak znaku {:?} w foncie ({name})", c.c);
        }
        let (w, h) = (s.w * CW, s.h * CH);
        let mut b = vec![];
        s.render(w, h, 1, &mut b);
        let mut f = b"BM".to_vec();
        for v in [54 + (w * h * 4) as u32, 0, 54, 40, w as u32, (-(h as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            f.extend(v.to_le_bytes());
        }
        b.iter().for_each(|p| f.extend(p.to_le_bytes()));
        std::fs::create_dir_all("target/shots").unwrap();
        std::fs::write(format!("target/shots/{name}.bmp"), f).unwrap();
    }

    fn wait(what: &str, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(60), "limit czasu: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Przechodzi cały program klawiaturą na dysku pokazowym.
    #[test]
    fn walkthrough() {
        let mut a = App::new(Some(demo_disk()));
        (a.w, a.h) = (160, 66);
        a.draw();
        a.key(Key::Char('M'));
        shot(&mut a, "smart");
        a.key(Key::Esc);
        a.key(Key::Char('I'));
        shot(&mut a, "help");
        a.key(Key::Esc);
        a.key(Key::Down);
        a.key(Key::Up);
        a.draw();
        a.key(Key::Enter);
        wait("testy", || a.checks.lock().unwrap().1);
        shot(&mut a, "checks");
        a.key(Key::Enter);
        assert_eq!(a.view, View::Scan);
        let sh = a.shared.clone().unwrap();
        wait("70%", || sh.lock().unwrap().percent() > 70.0);
        a.key(Key::Char('?'));
        shot(&mut a, "scan");
        a.key(Key::Char('K'));
        assert!(a.night);
        shot(&mut a, "scan_night");
        a.key(Key::Char('K'));
        assert!(!a.night);
        (a.w, a.h) = (MIN_W, MIN_H);
        shot(&mut a, "scan_min");
        (a.w, a.h) = (231, 75);
        a.view = View::Monitor;
        shot(&mut a, "monitor_max");
        (a.w, a.h, a.night) = (160, 66, true);
        shot(&mut a, "monitor_night");
        a.night = false;
        (a.w, a.h) = (MIN_W, MIN_H);
        shot(&mut a, "monitor_min");
        a.view = View::Scan;
        (a.w, a.h) = (231, 75);
        shot(&mut a, "scan_max");
        (a.w, a.h) = (160, 66);
        a.key(Key::Char('P'));
        a.draw();
        assert!(a.ctl.pause.load(Relaxed));
        std::thread::sleep(Duration::from_millis(100));
        let p = sh.lock().unwrap().read;
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(p, sh.lock().unwrap().read, "pauza nie działa");
        a.key(Key::Esc);
        shot(&mut a, "confirm");
        a.key(Key::Esc);
        a.draw();
        a.key(Key::Char('W'));
        a.key(Key::Char('C'));
        assert_eq!(a.view, View::Monitor);
        a.key(Key::Esc);
        wait("koniec", || sh.lock().unwrap().end.is_some());
        a.tick();
        assert_eq!(a.view, View::Summary);
        shot(&mut a, "summary");
        a.night = true;
        shot(&mut a, "summary_night");
        a.night = false;
        a.key(Key::Char('L'));
        shot(&mut a, "errors");
        let g = sh.lock().unwrap().clone();
        assert_eq!(g.end, Some(End::Done));
        assert_eq!(g.bad_bytes / 4096, 3 + 9 + 40 + 2);
        assert!(report(&g, a.target().map(|t| t.0), "x").contains("DOOM2.WAD"));

        a.key(Key::Esc);
        a.key(Key::Esc);
        a.key(Key::Char('E'));
        assert_eq!(a.view, View::Tests);
        let b = a.bench.clone().unwrap();
        wait("test 5", || b.lock().unwrap().tests[4].progress > 0.4);
        shot(&mut a, "tests_run");
        wait("koniec testów", || b.lock().unwrap().end);
        shot(&mut a, "tests");
        a.night = true;
        shot(&mut a, "tests_night");
        a.night = false;
        (a.w, a.h) = (MIN_W, MIN_H);
        shot(&mut a, "tests_min");
        let b = b.lock().unwrap();
        assert!(b.lost.is_none() && b.tests.iter().all(|t| t.st == bench::St::Done), "{:#?}", b.tests);
        assert!(bench::report(&b, "x").contains("ZGODNE"));
    }

    /// Prawdziwe dyski tego komputera (sam odczyt metadanych).
    #[test]
    fn real_disks() {
        let mut a = App::new(None);
        wait("dyski", || {
            a.tick();
            a.view != View::Loading
        });
        shot(&mut a, "real_admin_prompt");
        a.view = View::Select;
        shot(&mut a, "real_select");
        (a.w, a.h) = (160, 66);
        shot(&mut a, "real_select_big");
        a.night = true;
        shot(&mut a, "real_select_night");
        for d in &a.disks {
            println!("{d:#?}");
        }
        assert!(!a.disks.is_empty());
    }
}
