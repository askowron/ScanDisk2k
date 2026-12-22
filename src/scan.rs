//! Silnik skanowania powierzchni. Wyłącznie odczyt.
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

use crate::fs;
use crate::win::{self, Aligned, Disk, Part};

pub const BLOCK: u64 = 1 << 20;
/// Liczba pól mapy w pamięci; ekran skleja je do swojej wielkości.
pub const CELLS: usize = 60_000;
/// Liczba próbek w trybie szybkim.
const QUICK: u64 = 8000;
const MAX_BAD_PER_BLOCK: u32 = 64;
const MAX_SPOTS: usize = 5000;

pub trait Source: Send {
    /// Czyta cały bufor; zwraca czas odpowiedzi albo kod błędu Windows.
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<Duration, u32>;
}

pub struct RawDisk(pub File);
impl Source for RawDisk {
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<Duration, u32> {
        let t = Instant::now();
        match self.0.seek_read(buf, off) {
            Ok(n) if n == buf.len() => Ok(t.elapsed()),
            Ok(_) => Err(38), // ERROR_HANDLE_EOF
            Err(e) => Err(e.raw_os_error().unwrap_or(1117) as u32),
        }
    }
}

/// Dysk pokazowy: zmyślone czasy i błędy, niczego nie dotyka.
pub struct Demo {
    size: u64,
    rnd: u64,
    debt: Duration,
    head: u64,
}
impl Demo {
    pub fn new(size: u64) -> Self {
        Demo { size, rnd: 0x9E3779B97F4A7C15, debt: Duration::ZERO, head: 0 }
    }
}
impl Source for Demo {
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<Duration, u32> {
        self.rnd ^= self.rnd << 13;
        self.rnd ^= self.rnd >> 7;
        self.rnd ^= self.rnd << 17;
        let at = off as f64 / self.size as f64;
        // talerz: na końcu wolniej niż na początku
        let mut us = buf.len() as f64 / (210.0 - 110.0 * at) + (self.rnd % 400) as f64;
        if self.rnd % 700 == 0 || (0.61..0.625).contains(&at) && self.rnd % 6 == 0 {
            us += 180_000.0;
        }
        let end = off + buf.len() as u64;
        if off != self.head {
            // skok głowicy + średnio pół obrotu talerza (7200 obr./min)
            us += 1500.0 + 9000.0 * (off.abs_diff(self.head) as f64 / self.size as f64) + (self.rnd % 8300) as f64;
        }
        self.head = end;
        let bad = [(0.334, 3u64), (0.3352, 9), (0.618, 40), (0.6195, 2)];
        let hit = bad.iter().any(|&(p, n)| {
            let s = (self.size as f64 * p) as u64 / 4096 * 4096;
            off < s + n * 4096 && end > s
        });
        self.debt += Duration::from_micros(if hit { if cfg!(test) { 300 } else { 3000 } } else { us as u64 / if cfg!(test) { 80 } else { 12 } });
        if self.debt > Duration::from_millis(12) {
            std::thread::sleep(self.debt);
            self.debt = Duration::ZERO;
        }
        if hit { Err(23) } else { Ok(Duration::from_micros(us as u64)) }
    }
}

pub fn source(d: &Disk) -> Result<Box<dyn Source>, u32> {
    if d.demo {
        return Ok(Box::new(Demo::new(d.size)));
    }
    let flags = if d.image { 0 } else { FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN };
    match win::open(&d.path, GENERIC_READ, flags) {
        Ok(f) => Ok(Box::new(RawDisk(f))),
        Err(e) => Err(e.raw_os_error().unwrap_or(0) as u32),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Full,
    Used,
    Quick,
}
impl Mode {
    pub fn next(self) -> Mode {
        match self {
            Mode::Full => Mode::Used,
            Mode::Used => Mode::Quick,
            Mode::Quick => Mode::Full,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Full => "Pełny (każdy sektor)",
            Mode::Used => "Tylko zajęte obszary",
            Mode::Quick => "Szybki (próbkowanie)",
        }
    }
}

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
pub enum State {
    #[default]
    Todo,
    Skipped,
    Ok,
    Slow,
    Weak,
    Bad,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Cell {
    pub state: State,
    /// 0 = nieznane, 1 = wolne, 2 = zajęte, 3 = częściowo zajęte
    pub used: u8,
}

#[derive(Clone, Debug)]
pub struct Spot {
    pub off: u64,
    pub len: u64,
    pub err: u32,
    /// true = sektor nie dał się odczytać; false = udało się po ponowieniu
    pub bad: bool,
    pub place: String,
    pub files: Vec<String>,
}

/// Rozkład czasów odpowiedzi w skali logarytmicznej (percentyle bez pamiętania próbek).
#[derive(Clone)]
pub struct Lat {
    n: [u32; 128],
    pub max: f64,
}
impl Default for Lat {
    fn default() -> Self {
        Lat { n: [0; 128], max: 0.0 }
    }
}
impl Lat {
    /// 4 przedziały na każde podwojenie, od 1 µs
    pub fn add(&mut self, ms: f64) {
        let i = ((ms * 1e3).max(1.0).log2() * 4.0) as usize;
        self.n[i.min(127)] += 1;
        self.max = self.max.max(ms);
    }
    pub fn count(&self) -> u64 {
        self.n.iter().map(|&x| x as u64).sum()
    }
    pub fn merge(&mut self, o: &Lat) {
        self.n.iter_mut().zip(o.n).for_each(|(a, b)| *a += b);
        self.max = self.max.max(o.max);
    }
    pub fn pct(&self, p: f64) -> f64 {
        let want = (self.count() as f64 * p).ceil() as u64;
        let mut sum = 0;
        for (i, &x) in self.n.iter().enumerate() {
            sum += x as u64;
            if x > 0 && sum >= want {
                return (2f64.powf((i as f64 + 1.0) / 4.0) / 1e3).min(self.max);
            }
        }
        0.0
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum End {
    Done,
    Cancelled,
    Lost(u32),
}

#[derive(Clone)]
pub struct Scan {
    pub title: String,
    pub start: u64,
    pub len: u64,
    pub mode: Mode,
    pub sector: u64,
    pub cells: Vec<Cell>,
    pub pos: u64,
    pub read: u64,
    pub total: u64,
    pub elapsed: Duration,
    pub speed: f64,
    pub min: f64,
    pub max: f64,
    pub hist: [u64; 6],
    pub lat: Lat,
    /// (najgorszy czas odpowiedzi [ms], prędkość [B/s]) w kolejnych odcinkach ok. 60 ms
    pub recent: std::collections::VecDeque<(f64, f64)>,
    /// (bajty, sekundy) w kolejnych odcinkach dysku
    pub graph: Vec<(u64, f64)>,
    pub temp: Option<i32>,
    pub temp_max: Option<i32>,
    pub bad_bytes: u64,
    pub weak_bytes: u64,
    pub unread: u64,
    pub spots: Vec<Spot>,
    pub note: String,
    pub end: Option<End>,
}

pub const HIST: [&str; 6] = ["< 5 ms", "< 20 ms", "< 50 ms", "< 150 ms", "< 500 ms", "> 500 ms"];

impl Scan {
    pub fn new(d: &Disk, part: Option<usize>, mode: Mode, cells: usize) -> Scan {
        let (start, len) = part.map_or((0, d.size), |p| (d.parts[p].start, d.parts[p].len));
        let len = len.min(d.size.saturating_sub(start)) / d.lsec as u64 * d.lsec as u64;
        let blocks = len.div_ceil(BLOCK).max(1);
        Scan {
            title: match part {
                None => format!("{}: {}", d.title, d.model),
                Some(p) => format!("{}, {}", d.title, part_name(&d.parts[p])),
            },
            start,
            len,
            mode,
            sector: d.psec as u64,
            cells: vec![Cell::default(); cells.min(blocks as usize).min(if mode == Mode::Quick { QUICK as usize } else { usize::MAX })],
            pos: 0,
            read: 0,
            total: len,
            elapsed: Duration::ZERO,
            speed: 0.0,
            min: f64::MAX,
            max: 0.0,
            hist: [0; 6],
            lat: Lat::default(),
            recent: Default::default(),
            graph: vec![(0, 0.0); blocks.min(480) as usize],
            temp: d.health.temp,
            temp_max: d.health.temp,
            bad_bytes: 0,
            weak_bytes: 0,
            unread: 0,
            spots: vec![],
            note: String::new(),
            end: None,
        }
    }
    pub fn blocks(&self) -> u64 {
        self.len.div_ceil(BLOCK).max(1)
    }
    pub fn cell_of(&self, block: u64) -> usize {
        (block as u128 * self.cells.len() as u128 / self.blocks() as u128) as usize
    }
    pub fn percent(&self) -> f64 {
        if self.end == Some(End::Done) || self.total == 0 {
            return 100.0;
        }
        (self.read as f64 / self.total as f64 * 100.0).min(99.9)
    }
    pub fn average(&self) -> f64 {
        let (b, s) = self.graph.iter().fold((0, 0.0), |a, g| (a.0 + g.0, a.1 + g.1));
        if s > 0.0 { b as f64 / s } else { 0.0 }
    }
    pub fn eta(&self) -> Option<Duration> {
        (self.read > 0 && self.elapsed.as_secs() >= 2)
            .then(|| self.elapsed.mul_f64(self.total.saturating_sub(self.read) as f64 / self.read as f64))
    }
    fn pulse(&mut self, ms: f64, speed: f64) {
        if self.recent.len() >= 400 {
            self.recent.pop_front();
        }
        self.recent.push_back((ms, speed));
    }
    fn mark(&mut self, block: u64, s: State) {
        let i = self.cell_of(block);
        if s > self.cells[i].state {
            self.cells[i].state = s;
        }
    }
    fn spot(&mut self, off: u64, len: u64, err: u32, bad: bool) {
        if bad {
            self.bad_bytes += len;
        } else {
            self.weak_bytes += len;
        }
        if let Some(l) = self.spots.last_mut() {
            if l.off + l.len == off && l.bad == bad && l.err == err {
                l.len += len;
                return;
            }
        }
        if self.spots.len() < MAX_SPOTS {
            self.spots.push(Spot { off, len, err, bad, place: String::new(), files: vec![] });
        }
    }
}

pub fn part_name(p: &Part) -> String {
    let fs = if p.fs.is_empty() { &p.kind } else { &p.fs };
    if !p.mount.is_empty() {
        format!("{} ({fs})", p.mount)
    } else {
        format!("partycja {} ({fs})", p.num)
    }
}

#[derive(Default)]
pub struct Ctl {
    pub pause: AtomicBool,
    pub stop: AtomicBool,
}

pub type Shared = Arc<Mutex<Scan>>;

/// Błąd nośnika (konkretne sektory) w odróżnieniu od utraty całego urządzenia.
pub fn media_error(e: u32) -> bool {
    // CRC, SEEK, SECTOR_NOT_FOUND, READ_FAULT, IO_DEVICE, DISK_OPERATION_FAILED, DATA_CHECKSUM_ERROR
    matches!(e, 23 | 25 | 27 | 30 | 1117 | 1127 | 323)
}

pub fn error_text(e: u32) -> String {
    match e {
        5 => "odmowa dostępu".into(),
        21 => "urządzenie nie jest gotowe".into(),
        23 => "błąd danych (CRC)".into(),
        25 => "błąd pozycjonowania".into(),
        27 => "nie znaleziono sektora".into(),
        30 => "błąd odczytu".into(),
        31 | 433 | 1167 => "urządzenie odłączone lub nie odpowiada".into(),
        32 => "dysk jest używany na wyłączność".into(),
        121 | 1460 => "przekroczony czas oczekiwania".into(),
        1117 => "błąd we/wy urządzenia".into(),
        _ => format!("błąd systemu {e}"),
    }
}

struct Runner<'a> {
    src: Box<dyn Source>,
    sh: &'a Mutex<Scan>,
    ctl: &'a Ctl,
    start: u64,
    len: u64,
    unit: u64,
    active: Duration,
    tick: Instant,
}

enum Stop {
    Cancelled,
    Lost(u32),
}

impl Runner<'_> {
    fn gate(&mut self) -> Result<(), Stop> {
        while self.ctl.pause.load(Relaxed) && !self.ctl.stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
            self.tick = Instant::now();
        }
        self.active += self.tick.elapsed();
        self.tick = Instant::now();
        if self.ctl.stop.load(Relaxed) { Err(Stop::Cancelled) } else { Ok(()) }
    }

    /// Rozstrzyga, czy po nietypowym błędzie urządzenie jeszcze żyje.
    fn classify(&mut self, e: u32) -> Result<(), Stop> {
        // seria błędów we/wy bywa też skutkiem odpięcia dysku
        if media_error(e) && e != 1117 {
            return Ok(());
        }
        let mut b = Aligned::new(self.unit as usize);
        let slots = (self.len / self.unit).max(1);
        for i in 0..5 {
            if self.src.read(self.start + slots * i / 5 * self.unit, &mut b).is_ok() {
                return Ok(());
            }
        }
        Err(Stop::Lost(e))
    }

    /// Zawęża błąd do pojedynczych sektorów.
    fn drill(&mut self, off: u64, buf: &mut [u8], err: u32, bad: &mut u32) -> Result<(), Stop> {
        let n = buf.len() as u64;
        self.gate()?;
        if n <= self.unit {
            for _ in 0..3 {
                if self.src.read(off, buf).is_ok() {
                    self.sh.lock().unwrap().spot(off, n, err, false);
                    return Ok(());
                }
            }
            *bad += 1;
            self.sh.lock().unwrap().spot(off, n, err, true);
            return Ok(());
        }
        let step = (n / 16).max(self.unit).next_multiple_of(self.unit);
        let mut o = 0;
        let mut failed = false;
        while o < n {
            if *bad >= MAX_BAD_PER_BLOCK {
                self.sh.lock().unwrap().unread += n - o;
                return Ok(());
            }
            self.gate()?;
            let m = step.min(n - o);
            if let Err(e) = self.src.read(off + o, &mut buf[o as usize..(o + m) as usize]) {
                failed = true;
                self.classify(e)?;
                self.drill(off + o, &mut buf[o as usize..(o + m) as usize], e, bad)?;
            }
            o += m;
        }
        if !failed {
            // większy odczyt zawiódł, a wszystkie części się udały: obszar niestabilny
            self.sh.lock().unwrap().spot(off, n, err, false);
        }
        Ok(())
    }
}

pub fn run(disk: Disk, src: Box<dyn Source>, sh: Shared, ctl: Arc<Ctl>) {
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
    let finished = Arc::new(AtomicBool::new(false));
    if !disk.demo && !disk.image {
        let (f, s, p) = (finished.clone(), sh.clone(), disk.path.clone());
        std::thread::spawn(move || {
            while !f.load(Relaxed) {
                if let Some(t) = win::temperature(&p) {
                    let mut s = s.lock().unwrap();
                    s.temp = Some(t);
                    s.temp_max = s.temp_max.max(Some(t));
                }
                for _ in 0..50 {
                    if !f.load(Relaxed) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        });
    }
    let end = match body(&disk, src, &sh, &ctl) {
        Ok(()) => End::Done,
        Err(Stop::Cancelled) => End::Cancelled,
        Err(Stop::Lost(e)) => End::Lost(e),
    };
    finished.store(true, Relaxed);
    locate(&disk, &sh);
    let mut s = sh.lock().unwrap();
    s.note.clear();
    s.end = Some(end);
    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
}

fn body(disk: &Disk, src: Box<dyn Source>, sh: &Mutex<Scan>, ctl: &Ctl) -> Result<(), Stop> {
    let (start, len, mode, blocks) = {
        let mut s = sh.lock().unwrap();
        s.note = "Odczyt mapy zajętości...".into();
        (s.start, s.len, s.mode, s.blocks())
    };
    let alloc = alloc_map(disk, start, len, blocks);
    let todo: Vec<u64> = {
        let mut s = sh.lock().unwrap();
        s.note.clear();
        for (b, &a) in alloc.iter().enumerate() {
            let i = s.cell_of(b as u64);
            s.cells[i].used |= a;
        }
        let v: Vec<u64> = match mode {
            Mode::Full => (0..blocks).collect(),
            Mode::Used => (0..blocks).filter(|&b| alloc[b as usize] != 1).collect(),
            Mode::Quick => {
                let k = QUICK.min(blocks);
                (0..k).map(|i| (i as u128 * blocks as u128 / k as u128) as u64).collect()
            }
        };
        s.total = v.iter().map(|b| BLOCK.min(len - b * BLOCK)).sum();
        if mode == Mode::Used {
            for b in 0..blocks {
                if alloc[b as usize] == 1 {
                    s.mark(b, State::Skipped);
                }
            }
            for &b in &v {
                let i = s.cell_of(b);
                s.cells[i].state = State::Todo;
            }
        }
        v
    };
    let mut r = Runner {
        src,
        sh,
        ctl,
        start,
        len,
        unit: disk.psec as u64,
        active: Duration::ZERO,
        tick: Instant::now(),
    };
    let mut buf = Aligned::new(BLOCK as usize);
    let mut typical = 0.0f64; // ms, wygładzona typowa odpowiedź
    let (mut wb, mut ws) = (0u64, 0.0f64);
    let (mut worst, mut slot) = (0.0f64, Instant::now());
    let (mut sb, mut st) = (0u64, 0.0); // bajty i czas odczytu w bieżącym odcinku
    for b in todo {
        r.gate()?;
        let rel = b * BLOCK;
        let n = BLOCK.min(len - rel);
        let res = r.src.read(start + rel, &mut buf[..n as usize]);
        r.gate()?;
        let state = match res {
            Ok(t) => {
                let ms = t.as_secs_f64() * 1e3;
                let limit = 150f64.max(typical * 6.0);
                typical = if typical == 0.0 { ms.min(50.0) } else { typical * 0.98 + ms.min(typical * 4.0 + 5.0) * 0.02 };
                let mut s = sh.lock().unwrap();
                let h = [5.0, 20.0, 50.0, 150.0, 500.0].iter().position(|&x| ms < x).unwrap_or(5);
                s.hist[h] += 1;
                s.lat.add(ms);
                worst = worst.max(ms);
                sb += n;
                st += t.as_secs_f64();
                if slot.elapsed().as_millis() >= 60 {
                    s.pulse(worst, sb as f64 / st.max(1e-9));
                    (worst, slot, sb, st) = (0.0, Instant::now(), 0, 0.0);
                }
                let g = (rel as u128 * s.graph.len() as u128 / len as u128) as usize;
                s.graph[g].0 += n;
                s.graph[g].1 += t.as_secs_f64();
                wb += n;
                ws += t.as_secs_f64();
                if ws > 0.4 {
                    let v = wb as f64 / ws;
                    s.speed = v;
                    s.min = s.min.min(v);
                    s.max = s.max.max(v);
                    (wb, ws) = (0, 0.0);
                } else if s.speed == 0.0 {
                    s.speed = wb as f64 / ws.max(1e-9);
                }
                if ms > limit { State::Slow } else { State::Ok }
            }
            Err(e) => {
                r.classify(e)?;
                {
                    let mut s = sh.lock().unwrap();
                    s.pos = rel;
                    s.pulse(1000.0, 0.0);
                }
                let mut bad = 0;
                r.drill(start + rel, &mut buf[..n as usize], e, &mut bad)?;
                if bad > 0 { State::Bad } else { State::Weak }
            }
        };
        let mut s = sh.lock().unwrap();
        s.mark(b, state);
        s.pos = rel + n;
        s.read += n;
        s.elapsed = r.active;
    }
    Ok(())
}

/// Zajętość w blokach 1 MiB: 0 nieznana, 1 wolne, 2 zajęte.
pub fn alloc_map(disk: &Disk, start: u64, len: u64, blocks: u64) -> Vec<u8> {
    let mut a = vec![0u8; blocks as usize];
    if disk.demo {
        for (i, x) in a.iter_mut().enumerate() {
            let p = i as f64 / blocks as f64;
            *x = if p < 0.42 || (0.6..0.64).contains(&p) || (i / 1500) % 5 == 0 { 2 } else { 1 };
        }
        return a;
    }
    let end = start + len;
    for p in disk.parts.iter().filter(|p| p.start < end && p.start + p.len > start) {
        // blok jest "wolny" tylko wtedy, gdy mapa obejmuje go w całości
        let mut seen = vec![0u64; if p.volume.is_some() { blocks as usize } else { 0 }];
        win::allocation(p, |off, n, used| {
            let (s, e) = (off.max(start), (off + n).min(end).min(p.start + p.len));
            if s >= e {
                return;
            }
            for b in (s - start) / BLOCK..=(e - 1 - start) / BLOCK {
                let (bs, be) = (start + b * BLOCK, (start + (b + 1) * BLOCK).min(end));
                seen[b as usize] += e.min(be) - s.max(bs);
                if used {
                    a[b as usize] = 2;
                }
            }
        });
        for (b, &n) in seen.iter().enumerate() {
            if a[b] == 0 && n >= BLOCK.min(len - b as u64 * BLOCK) {
                a[b] = 1;
            }
        }
    }
    a
}

/// Dopisuje do błędów partycję i nazwy plików.
fn locate(disk: &Disk, sh: &Mutex<Scan>) {
    let mut spots = {
        let mut s = sh.lock().unwrap();
        if !s.spots.is_empty() {
            s.note = "Ustalanie uszkodzonych plików...".into();
        }
        s.spots.clone()
    };
    for (i, s) in spots.iter_mut().enumerate() {
        let Some(p) = disk.parts.iter().find(|p| s.off >= p.start && s.off < p.start + p.len) else {
            s.place = "poza partycjami".into();
            continue;
        };
        s.place = part_name(p);
        if i < 200 {
            let step = (p.cluster as u64).max(4096);
            for k in 0..(s.len.div_ceil(step)).min(16) {
                for f in win::files_at(p, s.off + k * step) {
                    if !s.files.contains(&f) {
                        s.files.push(f);
                    }
                }
            }
        }
        if disk.demo && i == 0 {
            s.files.push(r"C:\GRY\DOOM2\DOOM2.WAD".into());
        }
    }
    sh.lock().unwrap().spots = spots;
}

/// Wstępne testy, jak lista kontrolna w dawnym ScanDisku: (nazwa, wynik, poziom).
pub type Checks = Arc<Mutex<(Vec<(String, u8)>, bool)>>;

pub fn preflight(d: &Disk, out: &Checks) {
    let push = |s: String, l: u8| out.lock().unwrap().0.push((s, l));
    if d.demo {
        for (s, l) in [("GPT: obie kopie zgodne, CRC poprawne", 0), ("NTFS: wolumin czysty", 0), ("Uwaga: 12 sektorów oczekujących", 1)] {
            std::thread::sleep(Duration::from_millis(250));
            push(s.into(), l);
        }
    } else {
        let f = win::open(&d.path, GENERIC_READ, if d.image { 0 } else { FILE_FLAG_NO_BUFFERING });
        match &f {
            Ok(f) => {
                let (s, l) = fs::check_table(&|o, n| win::read_vec(f, d.size, d.lsec as u64, o, n), &d.style, d.size, d.lsec as u64);
                push(s, l);
            }
            Err(e) => push(format!("Brak odczytu: {}", error_text(e.raw_os_error().unwrap_or(0) as u32)), 2),
        }
        let dirty: Vec<String> = d.parts.iter().filter(|p| p.dirty == Some(true)).map(part_name).collect();
        let known = d.parts.iter().filter(|p| !p.fs.is_empty()).count();
        if dirty.is_empty() {
            push(format!("Rozpoznano {known} z {}, brak flag błędów", d.parts.len()), 0);
        } else {
            push(format!("Wymaga sprawdzenia: {}", dirty.join(", ")), 1);
        }
        let (v, l) = d.health.verdict();
        push(format!("Stan: {v}"), l);
    }
    out.lock().unwrap().1 = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dysk w pamięci z zadanymi uszkodzeniami.
    struct Fake {
        size: u64,
        hard: Vec<(u64, u64)>,
        soft: Vec<u64>, // błąd tylko przy pierwszym odczycie
        gone_at: Option<u64>,
    }
    impl Source for Fake {
        fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<Duration, u32> {
            let end = off + buf.len() as u64;
            assert!(end <= self.size, "odczyt poza dyskiem");
            assert!(off % 512 == 0 && buf.len() % 512 == 0);
            if self.gone_at.is_some_and(|g| end > g) {
                self.gone_at = Some(0);
                return Err(1167);
            }
            if self.hard.iter().any(|&(o, n)| off < o + n && end > o) {
                return Err(23);
            }
            if let Some(i) = self.soft.iter().position(|&o| off <= o && o < end) {
                self.soft.remove(i);
                return Err(23);
            }
            Ok(Duration::from_millis(3))
        }
    }

    fn go(size: u64, mode: Mode, f: Fake) -> Scan {
        let d = Disk { size, lsec: 512, psec: 4096, image: true, ..Default::default() };
        let sh = Arc::new(Mutex::new(Scan::new(&d, None, mode, 100)));
        run(d, Box::new(f), sh.clone(), Arc::default());
        let s = sh.lock().unwrap().clone();
        s
    }

    #[test]
    fn finds_exact_bad_sectors() {
        let size = 300 * BLOCK + 512 * 5; // niepełny ostatni blok
        let hard = vec![(8192, 4096), (50 * BLOCK - 4096, 8192), (300 * BLOCK + 2048, 512)];
        let s = go(size, Mode::Full, Fake { size, hard, soft: vec![200 * BLOCK + 40960], gone_at: None });
        assert_eq!(s.end, Some(End::Done));
        assert_eq!(s.read, size);
        let bad: Vec<_> = s.spots.iter().filter(|x| x.bad).map(|x| (x.off, x.len)).collect();
        assert_eq!(bad, [(8192, 4096), (50 * BLOCK - 4096, 8192), (300 * BLOCK, 2560)]);
        assert_eq!(s.spots.iter().filter(|x| !x.bad).count(), 1);
        assert_eq!(s.cells[0].state, State::Bad);
        assert_eq!(s.cells[s.cell_of(200)].state, State::Weak);
        assert!(s.cells.iter().all(|c| c.state != State::Todo));
    }

    #[test]
    fn clean_and_quick() {
        let size = 20_000 * BLOCK;
        let f = || Fake { size, hard: vec![], soft: vec![], gone_at: None };
        let s = go(size, Mode::Full, f());
        assert!(s.spots.is_empty() && s.cells.iter().all(|c| c.state == State::Ok));
        let q = go(size, Mode::Quick, f());
        assert_eq!(q.read, 8000 * BLOCK);
        assert!(q.cells.iter().all(|c| c.state == State::Ok));
    }

    #[test]
    fn unplugged_disk_is_not_bad_sectors() {
        let size = 100 * BLOCK;
        let s = go(size, Mode::Full, Fake { size, hard: vec![], soft: vec![], gone_at: Some(40 * BLOCK) });
        assert_eq!(s.end, Some(End::Lost(1167)));
        assert!(s.spots.is_empty());
        assert_eq!(s.bad_bytes, 0);
    }

    #[test]
    fn huge_dead_area_is_capped_and_reported() {
        let size = 10 * BLOCK;
        let s = go(size, Mode::Full, Fake { size, hard: vec![(2 * BLOCK, 3 * BLOCK)], soft: vec![], gone_at: None });
        assert_eq!(s.end, Some(End::Done));
        assert_eq!(s.bad_bytes + s.unread, 3 * BLOCK);
        assert!(s.unread > 0);
    }

    /// Prawdziwa ścieżka odczytu Windows (NO_BUFFERING) na obrazie MBR + ext4.
    #[test]
    fn scans_real_image_file() {
        let size = 24 * BLOCK as usize;
        let mut b = vec![0u8; size];
        b[510..512].copy_from_slice(&[0x55, 0xAA]);
        b[450] = 0x83;
        b[454..458].copy_from_slice(&2048u32.to_le_bytes());
        b[458..462].copy_from_slice(&40960u32.to_le_bytes());
        let sb = BLOCK as usize + 1024;
        b[sb + 56..sb + 58].copy_from_slice(&[0x53, 0xEF]);
        b[sb + 96] = 0x40;
        let path = std::env::temp_dir().join(format!("scandisk2k-{}.img", std::process::id()));
        std::fs::write(&path, &b).unwrap();
        let mut d = win::image(path.to_str().unwrap()).unwrap();
        assert_eq!((d.style.as_str(), d.parts.len(), d.parts[0].fs.as_str()), ("MBR", 1, "ext4"));
        d.image = false; // wymusza flagi jak dla dysku fizycznego
        d.psec = 4096;
        for part in [None, Some(0)] {
            let sh = Arc::new(Mutex::new(Scan::new(&d, part, Mode::Used, 100)));
            run(d.clone(), source(&d).unwrap(), sh.clone(), Arc::default());
            let s = sh.lock().unwrap();
            assert_eq!(s.end, Some(End::Done));
            assert_eq!(s.read, if part.is_none() { size as u64 } else { 20 * BLOCK });
            assert!(s.spots.is_empty());
        }
        std::fs::remove_file(path).unwrap();
    }
}
