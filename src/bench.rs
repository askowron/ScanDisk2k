//! Testy wydajności, stabilności i spójności odczytu. Tak jak skan: wyłącznie odczyt.
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::scan::{self, BLOCK, Ctl, Lat, Source};
use crate::win::{self, Aligned, Disk};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum St {
    Wait,
    Run,
    Done,
    Skip,
}

#[derive(Clone, Debug)]
pub struct Test {
    pub name: &'static str,
    pub what: &'static str,
    pub st: St,
    pub value: String,
    pub note: String,
    pub level: u8,
    /// wskaźnik 0..1 względem typowego dobrego dysku tej klasy
    pub gauge: f64,
    pub progress: f64,
}

#[derive(Clone)]
pub struct Bench {
    pub title: String,
    pub tests: Vec<Test>,
    /// przebieg bieżącego testu (MB/s albo ms) i jego jednostka
    pub series: Vec<f64>,
    pub unit: &'static str,
    pub errors: u64,
    pub end: bool,
    pub stopped: bool,
    pub lost: Option<u32>,
}

pub type SharedBench = Arc<Mutex<Bench>>;
pub type Open = dyn Fn() -> Result<Box<dyn Source>, u32> + Sync + Send;

impl Bench {
    pub fn new(title: String) -> Bench {
        let t = |name, what| Test {
            name,
            what,
            st: St::Wait,
            value: String::new(),
            note: String::new(),
            level: 0,
            gauge: 0.0,
            progress: 0.0,
        };
        Bench {
            title,
            tests: vec![
                t("Odczyt ciągły", "początek, środek i koniec dysku"),
                t("Losowy 4K, kolejka 1", "responsywność przy pojedynczych żądaniach"),
                t("Losowy 4K, kolejka 32", "praca pod wieloma żądaniami naraz"),
                t("Ruch głowicy", "krótkie i pełne skoki po talerzu"),
                t("Stabilność", "długi odczyt: spadki prędkości i temperatura"),
                t("Spójność odczytu", "te same dane czytane dwukrotnie"),
            ],
            series: vec![],
            unit: "",
            errors: 0,
            end: false,
            stopped: false,
            lost: None,
        }
    }
}

struct Rng(u64);
impl Rng {
    fn new(n: u64) -> Rng {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Rng((t ^ n.wrapping_mul(0x9E3779B97F4A7C15)) | 1)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
}

struct Ctx<'a> {
    disk: &'a Disk,
    open: &'a Open,
    sh: &'a Mutex<Bench>,
    ctl: &'a Ctl,
    /// bloki 1 MiB z danymi (na SSD wolne miejsce odpowiada z pominięciem pamięci)
    data: Vec<u64>,
    scale: f64,
}

/// Przerwanie: przez użytkownika (None) albo błąd otwarcia/utraty dysku.
type Halt = Option<u32>;

impl Ctx<'_> {
    fn check(&self) -> Result<(), Halt> {
        if self.ctl.stop.load(Relaxed) { Err(None) } else { Ok(()) }
    }
    fn fail(&self, e: u32) -> Result<(), Halt> {
        if !scan::media_error(e) {
            return Err(Some(e));
        }
        self.sh.lock().unwrap().errors += 1;
        Ok(())
    }
    fn begin(&self, i: usize, unit: &'static str) {
        let mut s = self.sh.lock().unwrap();
        s.tests[i].st = St::Run;
        s.series.clear();
        s.unit = unit;
    }
    fn point(&self, i: usize, v: f64, progress: f64) {
        let mut s = self.sh.lock().unwrap();
        s.series.push(v);
        s.tests[i].progress = progress.min(1.0);
    }
    fn done(&self, i: usize, value: String, note: String, gauge: f64, level: u8) {
        let mut s = self.sh.lock().unwrap();
        let t = &mut s.tests[i];
        (t.st, t.value, t.note, t.gauge, t.level, t.progress) = (St::Done, value, note, gauge.clamp(0.0, 1.0), level, 1.0);
    }
    fn blocks(&self) -> u64 {
        (self.disk.size / BLOCK).max(1)
    }
    /// Odczyt ciągły od `from` przez `secs`; zwraca bajty/s.
    fn stream(&self, i: usize, src: &mut dyn Source, from: u64, secs: f64, prog: (f64, f64)) -> Result<f64, Halt> {
        let n = BLOCK.min(self.disk.size) as usize / self.disk.psec as usize * self.disk.psec as usize;
        let mut buf = Aligned::new(n);
        let (mut off, mut bytes, mut time, mut wb, mut wt) = (from, 0u64, 0.0, 0u64, 0.0);
        let wall = Instant::now();
        while time < secs && wall.elapsed().as_secs_f64() < secs {
            self.check()?;
            if off + n as u64 > self.disk.size {
                off = 0;
            }
            match src.read(off, &mut buf[..n]) {
                Ok(t) => {
                    let t = t.as_secs_f64();
                    (bytes, time, wb, wt) = (bytes + n as u64, time + t, wb + n as u64, wt + t);
                }
                Err(e) => self.fail(e)?,
            }
            off += n as u64;
            if wt >= secs / 40.0 {
                self.point(i, wb as f64 / wt / 1e6, prog.0 + prog.1 * time / secs);
                (wb, wt) = (0, 0.0);
            }
        }
        Ok(if time > 0.0 { bytes as f64 / time } else { 0.0 })
    }

    /// Losowe odczyty 4K z `threads` wątków; zwraca (IOPS, rozkład czasów).
    fn random(&self, i: usize, threads: u64, secs: f64) -> Result<(f64, Lat), Halt> {
        let unit = (self.disk.psec as u64).max(4096).min(self.disk.size);
        let all: Mutex<(Lat, f64)> = Mutex::new((Lat::default(), 0.0));
        let res: Vec<Result<(), Halt>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..threads)
                .map(|k| {
                    let all = &all;
                    sc.spawn(move || -> Result<(), Halt> {
                        let mut src = (self.open)().map_err(Some)?;
                        let mut buf = Aligned::new(unit as usize);
                        let mut r = Rng::new(k + 1);
                        let (mut lat, mut time) = (Lat::default(), 0.0);
                        let (mut worst, mut mark) = (0.0f64, 0.0);
                        let wall = Instant::now();
                        while time < secs && wall.elapsed().as_secs_f64() < secs {
                            self.check()?;
                            let b = self.data[r.below(self.data.len() as u64) as usize] * BLOCK;
                            let off = (b + r.below(BLOCK / unit) * unit).min((self.disk.size - unit) / unit * unit);
                            match src.read(off, &mut buf) {
                                Ok(t) => {
                                    let t = t.as_secs_f64();
                                    lat.add(t * 1e3);
                                    time += t;
                                    worst = worst.max(t * 1e3);
                                }
                                Err(e) => self.fail(e)?,
                            }
                            if k == 0 && time - mark > secs / 100.0 {
                                self.point(i, worst, time / secs);
                                (worst, mark) = (0.0, time);
                            }
                        }
                        let mut a = all.lock().unwrap();
                        a.0.merge(&lat);
                        a.1 += if time > 0.0 { lat.count() as f64 / time } else { 0.0 };
                        Ok(())
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or(Err(None))).collect()
        });
        res.into_iter().collect::<Result<Vec<_>, _>>()?;
        let a = all.into_inner().unwrap();
        Ok((a.1, a.0))
    }

    fn all(&self) -> Result<(), Halt> {
        let hdd = self.disk.ssd == Some(false);
        let nvme = self.disk.bus == "NVMe";
        // (MB/s, IOPS przy kolejce 1, IOPS przy kolejce 32) dobrego dysku tej klasy
        let good = if hdd { (220.0, 90.0, 200.0) } else if nvme { (3500.0, 13e3, 250e3) } else { (540.0, 9e3, 80e3) };
        let low = |g: f64| (g < 0.25 && !self.disk.removable && self.disk.bus != "USB") as u8;
        let mut src = (self.open)().map_err(Some)?;

        // 1. odczyt ciągły w trzech strefach
        self.begin(0, "MB/s");
        let mut z = [0.0; 3];
        for (k, v) in z.iter_mut().enumerate() {
            let from = self.data[k * (self.data.len() - 1) / 2] * BLOCK;
            *v = self.stream(0, &mut *src, from, 2.0 * self.scale, (k as f64 / 3.0, 1.0 / 3.0))?;
        }
        let best = z.iter().cloned().fold(0.0, f64::max) / 1e6;
        let note = format!("początek {:.0}, środek {:.0}, koniec {:.0} MB/s", z[0] / 1e6, z[1] / 1e6, z[2] / 1e6);
        self.done(0, format!("{best:.0} MB/s"), note, best / good.0, low(best / good.0));

        // 2–3. losowe 4K
        for (i, q, g) in [(1, 1, good.1), (2, 32, good.2)] {
            self.begin(i, "ms");
            let (iops, l) = self.random(i, q, 4.0 * self.scale)?;
            let note = format!("typowo {}, 99% poniżej {}, maks. {}", ms(l.pct(0.5)), ms(l.pct(0.99)), ms(l.max));
            let bad = low(iops / g).max((l.max > 1000.0) as u8);
            self.done(i, format!("{} IOPS", thousands(iops.round() as u64)), note, iops / g, bad);
        }

        // 4. głowica (tylko dyski talerzowe)
        if self.disk.ssd == Some(true) {
            let mut s = self.sh.lock().unwrap();
            s.tests[3].st = St::Skip;
            s.tests[3].note = "nie dotyczy: SSD nie ma głowicy".into();
        } else {
            self.begin(3, "ms");
            let unit = self.disk.psec as u64;
            let mut buf = Aligned::new(unit as usize);
            let mut r = Rng::new(99);
            let span = (self.disk.size / unit).max(2);
            let mut avg = [0.0; 2];
            for (k, a) in avg.iter_mut().enumerate() {
                let near = span / 2;
                let (mut n, mut sum) = (0u32, 0.0);
                let count = ((60.0 * self.scale) as u64).max(10);
                for j in 0..count {
                    self.check()?;
                    // k=0: skoki w obrębie ok. 1% dysku; k=1: od krawędzi do krawędzi
                    let edge = r.below((span / 100).max(1));
                    let lba = if k == 0 { near + edge } else if j % 2 == 0 { edge } else { span - 1 - edge };
                    match src.read(lba.min(span - 1) * unit, &mut buf) {
                        Ok(t) => {
                            (n, sum) = (n + 1, sum + t.as_secs_f64() * 1e3);
                            self.point(3, t.as_secs_f64() * 1e3, (k as f64 + j as f64 / count as f64) / 2.0);
                        }
                        Err(e) => self.fail(e)?,
                    }
                }
                *a = sum / n.max(1) as f64;
            }
            let v = format!("{} / {}", ms(avg[0]), ms(avg[1]));
            self.done(3, v, "średnio: krótki skok / przez cały talerz".into(), 12.0 / avg[1].max(0.1), (avg[1] > 40.0) as u8);
        }

        // 5. stabilność pod ciągłym obciążeniem
        self.begin(4, "MB/s");
        let t0 = self.temp();
        self.stream(4, &mut *src, self.data[0] * BLOCK, 12.0 * self.scale, (0.0, 1.0))?;
        let t1 = self.temp();
        let v = self.sh.lock().unwrap().series.clone();
        let k = (v.len() / 4).max(1).min(v.len());
        let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len().max(1) as f64;
        let keep = if v.is_empty() { 0.0 } else { mean(&v[v.len() - k..]) / mean(&v[..k]).max(1e-9) };
        let temp = match (t0, t1) {
            (Some(a), Some(b)) => format!(", temperatura {a} -> {b} °C"),
            _ => String::new(),
        };
        let lv = if keep < 0.6 { 1 } else { 0 }.max(t1.is_some_and(|t| t >= if hdd { 55 } else { 75 }) as u8);
        self.done(4, format!("{:.0}%", (keep * 100.0).min(100.0)), format!("tyle prędkości zostało pod koniec testu{temp}"), keep, lv);

        // 6. spójność
        self.begin(5, "%");
        self.consistency(&mut *src)
    }

    fn temp(&self) -> Option<i32> {
        if self.disk.demo || self.disk.image { self.disk.health.temp } else { win::temperature(&self.disk.path) }
    }

    fn consistency(&self, src: &mut dyn Source) -> Result<(), Halt> {
        let n = BLOCK.min(self.disk.size) as usize / self.disk.psec as usize * self.disk.psec as usize;
        let mut buf = Aligned::new(n);
        let mut hash = |src: &mut dyn Source, b: u64| -> Result<Option<u64>, Halt> {
            self.check()?;
            match src.read((b * BLOCK).min(self.disk.size - n as u64), &mut buf) {
                Ok(_) => {
                    let mut h = DefaultHasher::new();
                    h.write(&buf);
                    Ok(Some(h.finish()))
                }
                Err(e) => self.fail(e).map(|_| None),
            }
        };
        // najpierw wszystkie miejsca, potem powtórka: druga tura nie trafia od razu w bufor dysku
        let count = ((128.0 * self.scale) as usize).max(16);
        let mut r = Rng::new(7);
        let at: Vec<u64> = (0..count).map(|_| self.data[r.below(self.data.len() as u64) as usize]).filter(|b| (b + 1) * BLOCK <= self.disk.size.max(BLOCK)).collect();
        let mut first = vec![];
        for (i, &b) in at.iter().enumerate() {
            first.push(hash(src, b)?);
            self.point(5, 100.0, i as f64 / at.len() as f64 / 2.0);
        }
        let (mut same, mut changed, mut unstable) = (0u64, 0u64, 0u64);
        for (i, &b) in at.iter().enumerate() {
            let (Some(a), Some(c)) = (first[i], hash(src, b)?) else { continue };
            if a == c {
                same += 1;
            } else {
                // system mógł w międzyczasie coś zapisać: kolejne odczyty muszą już być identyczne
                let (d, e) = (hash(src, b)?, hash(src, b)?);
                if d == Some(c) && e == Some(c) { changed += 1 } else { unstable += 1 }
            }
            self.point(5, same as f64 * 100.0 / (i + 1) as f64, 0.5 + i as f64 / at.len() as f64 / 2.0);
        }
        let total = (same + changed + unstable).max(1);
        let note = if unstable > 0 {
            format!("{unstable} z {total} miejsc zwraca różne dane! Sprawdź kabel, RAM i dysk")
        } else if changed > 0 {
            format!("{same} z {total} zgodnych, {changed} zmienił w trakcie system")
        } else {
            format!("{same} z {total} miejsc identycznych")
        };
        let v = if unstable > 0 { "BŁĄD" } else { "ZGODNE" };
        self.done(5, v.into(), note, (same + changed) as f64 / total as f64, if unstable > 0 { 2 } else { 0 });
        Ok(())
    }
}

pub fn ms(v: f64) -> String {
    if v < 1.0 { format!("{:.0} µs", v * 1e3) } else if v < 100.0 { format!("{v:.1} ms").replace('.', ",") } else { format!("{v:.0} ms") }
}

fn thousands(n: u64) -> String {
    crate::ui::num(n)
}

pub fn run(disk: Disk, open: Box<Open>, sh: SharedBench, ctl: Arc<Ctl>, scale: f64) {
    let blocks = disk.size.div_ceil(BLOCK).max(1);
    let alloc = scan::alloc_map(&disk, 0, disk.size, blocks);
    let full = (disk.size / BLOCK).max(1); // tylko pełne bloki
    let mut data: Vec<u64> = (0..full).filter(|&b| alloc[b as usize] == 2).collect();
    if data.len() < 64 {
        data = (0..full).collect();
    }
    let c = Ctx { disk: &disk, open: &*open, sh: &sh, ctl: &ctl, data, scale };
    debug_assert!(c.blocks() >= 1);
    let r = c.all();
    let mut s = sh.lock().unwrap();
    s.end = true;
    match r {
        Err(None) => s.stopped = true,
        Err(Some(e)) => s.lost = Some(e),
        Ok(()) => {}
    }
    for t in &mut s.tests {
        if matches!(t.st, St::Run | St::Wait) {
            (t.st, t.note) = (St::Skip, "przerwano".into());
        }
    }
}

/// Skrócony czas testów dla dysku pokazowego.
pub fn scale(d: &Disk) -> f64 {
    if cfg!(test) { 0.05 } else if d.demo { 0.6 } else { 1.0 }
}

pub fn report(b: &Bench, now: &str) -> String {
    let mut o = format!("ScanDisk 2k - testy z {now}\r\n{}\r\n\r\nObiekt: {}\r\n\r\n", "=".repeat(60), b.title);
    for t in &b.tests {
        let mark = match (t.st, t.level) {
            (St::Skip | St::Wait | St::Run, _) => "-",
            (_, 0) => "OK",
            (_, 1) => "UWAGA",
            _ => "BŁĄD",
        };
        o.push_str(&format!("{:<24}{:<18}{mark}\r\n    {}\r\n", t.name, t.value, t.note));
    }
    o.push_str(&format!("\r\nBłędy odczytu w trakcie testów: {}\r\n", b.errors));
    if let Some(e) = b.lost {
        o.push_str(&format!("Testy przerwane: {}\r\n", scan::error_text(e)));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Good,
        Flaky,
        Rewritten,
        Gone,
    }
    struct Fake(Kind, Arc<AtomicU64>, std::collections::HashMap<u64, u8>);
    impl Source for Fake {
        fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<Duration, u32> {
            assert!(off % 4096 == 0 && buf.len() % 4096 == 0 && off + buf.len() as u64 <= 512 * BLOCK);
            let n = self.1.fetch_add(1, Relaxed);
            let seen = self.2.entry(off).or_default();
            *seen = seen.saturating_add(1);
            buf[0] = match self.0 {
                Kind::Flaky => n as u8,
                Kind::Rewritten => (*seen > 1) as u8,
                Kind::Gone => return Err(1167),
                Kind::Good => 0,
            };
            Ok(Duration::from_micros(500))
        }
    }

    fn go(k: Kind) -> Bench {
        let d = Disk { size: 512 * BLOCK, lsec: 512, psec: 4096, ssd: Some(false), image: true, ..Default::default() };
        let sh = Arc::new(Mutex::new(Bench::new("x".into())));
        let n = Arc::new(AtomicU64::new(0));
        run(d, Box::new(move || Ok(Box::new(Fake(k, n.clone(), Default::default())))), sh.clone(), Arc::default(), 0.05);
        let b = sh.lock().unwrap().clone();
        b
    }

    #[test]
    fn all_tests_finish() {
        let b = go(Kind::Good);
        assert!(b.end && b.lost.is_none() && b.errors == 0);
        assert!(b.tests.iter().all(|t| t.st == St::Done && !t.value.is_empty()), "{:#?}", b.tests);
        assert_eq!(b.tests[1].value, "2 000 IOPS"); // 1 / 500 µs
        assert_eq!(b.tests[2].value, "64 000 IOPS"); // 32 równolegle
        assert_eq!(b.tests[5].value, "ZGODNE");
    }

    #[test]
    fn silent_corruption_is_detected() {
        let b = go(Kind::Flaky);
        assert_eq!((b.tests[5].value.as_str(), b.tests[5].level), ("BŁĄD", 2));
    }

    #[test]
    fn system_writes_are_not_corruption() {
        let b = go(Kind::Rewritten);
        assert_eq!((b.tests[5].value.as_str(), b.tests[5].level), ("ZGODNE", 0));
    }

    #[test]
    fn lost_disk_stops_tests() {
        let b = go(Kind::Gone);
        assert!(b.end && b.lost == Some(1167));
    }
}
