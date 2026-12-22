//! Wygląd ekranów: szare okna ScanDiska na niebieskim tle, czarne „wyświetlacze LCD" ze wskaźnikami.
use super::*;
use crate::bench::{St, ms};

const BLACK: u8 = 0;
const BROWN: u8 = 6;

/// Znak i kolory pola mapy (na czarnym tle, jak w oryginale).
fn tile(c: &Cell) -> (char, u8, u8) {
    let body = match c.used {
        1 => '░',
        3 => '▒',
        _ => '◘',
    };
    match c.state {
        State::Todo => (body, LCYAN, BLACK),
        State::Skipped => ('·', DARK, BLACK),
        State::Ok => (body, TESTED, BLACK),
        State::Slow => (body, PINK, BLACK),
        State::Weak => ('R', WHITE, 2),
        State::Bad => ('B', LRED, BLACK),
    }
}

/// Kolory poziomu na szarym tle.
fn ink(l: u8) -> u8 {
    [2, BROWN, RED][l.min(2) as usize]
}
fn score_ramp(v: u8) -> u8 {
    if v >= 80 { LEAF } else if v >= 50 { AMBER } else { REDS }
}
/// Pozycja czasu odpowiedzi na skali logarytmicznej 50 µs – 1 s.
fn lat_frac(ms: f64) -> f64 {
    ((ms / 0.05).max(1.0).ln() / (1000f64 / 0.05).ln()).clamp(0.05, 1.0)
}

/// Poziomy wskaźnik z kwadratów; kolor przechodzi przez gradient `ramp`.
fn gauge(s: &mut Screen, x: usize, y: usize, w: usize, v: f64, ramp: u8) {
    let v = v.clamp(0.0, 1.0);
    let k = if v > 0.0 { ((v * w as f64).round() as usize).max(1) } else { 0 };
    for i in 0..w {
        s.put(x + i, y, '■', if i < k { shade(ramp, i as f64 / (w - 1).max(1) as f64) } else { HOLE }, BLACK);
    }
}

/// Wykres słupkowy z półbloków; `v` to pary (wysokość 0..1, gradient).
fn plot(s: &mut Screen, x: usize, y: usize, h: usize, v: &[(f64, u8)]) {
    for (i, &(a, ramp)) in v.iter().enumerate() {
        let k = if a > 0.0 { ((a * 2.0 * h as f64).round() as usize).max(1) } else { 0 };
        for r in 0..h {
            let ch = if k >= r * 2 + 2 { '█' } else if k == r * 2 + 1 { '▄' } else { ' ' };
            s.put(x + i, y + h - 1 - r, ch, shade(ramp, r as f64 / (h - 1).max(1) as f64), BLACK);
        }
    }
}

/// Połowa wykresu lustrzanego: słupki rosną od wiersza `y` w górę albo w dół,
/// najnowsze przy prawej krawędzi, końcówki cieniowane.
fn wave(s: &mut Screen, x: usize, y: usize, w: usize, h: usize, v: &[f64], ramp: u8, up: bool) {
    let v = &v[v.len().saturating_sub(w)..];
    for (i, a) in v.iter().enumerate() {
        for r in 0..h {
            let part = (a * h as f64 - r as f64).max(if r == 0 { 0.1 } else { 0.0 });
            let ch = match part {
                p if p >= 0.95 => '█',
                p if p >= 0.65 => '▓',
                p if p >= 0.35 => '▒',
                p if p >= 0.05 => '░',
                _ => break,
            };
            let c = shade(ramp, r as f64 / (h - 1).max(1) as f64);
            s.put(x + w - v.len() + i, if up { y - r } else { y + r }, ch, c, BLACK);
        }
    }
}

/// Prędkość w górę, czas odpowiedzi w dół od osi; zwraca ostatni pomiar.
fn live(s: &mut Screen, x: usize, y: usize, w: usize, h: usize, g: &Scan) -> (f64, f64) {
    let v: Vec<(f64, f64)> = g.recent.iter().skip(g.recent.len().saturating_sub(w)).copied().collect();
    let top = v.iter().fold(1.0, |a, p| p.1.max(a));
    let up: Vec<f64> = v.iter().map(|p| p.1 / top).collect();
    let down: Vec<f64> = v.iter().map(|p| lat_frac(p.0)).collect();
    wave(s, x, y + h / 2 - 1, w, h / 2, &up, COOL, true);
    wave(s, x, y + h / 2, w, h / 2, &down, ROSE, false);
    v.last().copied().unwrap_or_default()
}

/// Tytuł wpięty w ramkę: ┐tytuł┌
fn tab(s: &mut Screen, x: usize, y: usize, t: &str, fg: u8, line: u8, bg: u8) {
    let n = t.chars().count();
    s.put(x, y, '┐', line, bg);
    s.text(x + 1, y, t, fg, bg);
    s.put(x + 1 + n, y, '┌', line, bg);
}
/// Czarny panel w kolorowej ramce.
fn panel(s: &mut Screen, x: usize, y: usize, w: usize, h: usize, title: &str, line: u8) {
    s.frame(x, y, w, h, false, line, BLACK);
    tab(s, x + 2, y, title, WHITE, line, BLACK);
}

/// Motyw nocny: przekłada kolory okien ScanDiska na czarne tło.
fn night(s: &mut Screen) {
    s.night = true;
    for c in &mut s.cells {
        let line = "─│┌┐└┘├┤┬┴".contains(c.c);
        (c.fg, c.bg) = match (c.fg, c.bg) {
            (f, GRAY) => (
                match f {
                    WHITE if line => OLIVE,
                    BLACK => TEXT,
                    BLUE => LABEL,
                    2 => LGREEN,
                    BROWN => YELLOW,
                    RED => LRED,
                    f => f,
                },
                BLACK,
            ),
            (LCYAN, BLUE) if line => (INDIGO, BLACK),
            (f, BLUE) => (f, BLACK),
            (f, DARK) => (f, HOLE),
            k => k,
        };
    }
}

impl App {
    /// Niebieskie tło z szarym oknem. Zawartość: wiersze 2..=h-8, przyciski w h-6.
    fn window(&self, title: &str) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = Screen::new(w, h, BLUE);
        s.shadow(2, 1, w - 5, h - 5);
        s.frame(2, 1, w - 5, h - 5, false, WHITE, GRAY);
        self.caption(&mut s, 2, 1, w - 5, title);
        self.rule(&mut s, 2, h - 7, w - 5);
        s
    }
    fn caption(&self, s: &mut Screen, x: usize, y: usize, w: usize, title: &str) {
        let t = format!(" {title} ");
        s.text(x + (w - t.chars().count()) / 2, y, &t, WHITE, GRAY);
    }
    fn rule(&self, s: &mut Screen, x: usize, y: usize, w: usize) {
        s.fill(x, y, w, 1, '─', WHITE, GRAY);
        s.put(x, y, '├', WHITE, GRAY);
        s.put(x + w - 1, y, '┤', WHITE, GRAY);
    }
    fn hint(&self, s: &mut Screen, t: &str) {
        s.fill(2, self.h - 3, self.w - 5, 1, '─', LCYAN, BLUE);
        s.text(4, self.h - 2, t, LCYAN, BLUE);
    }

    /// Wyśrodkowane przyciski; aktywny ma grot ► ◄, skrótem jest podana litera.
    fn bar(&mut self, s: &mut Screen, y: usize, list: &[(&str, char, Act)]) {
        self.buttons.clear();
        let wide: usize = list.iter().map(|b| b.0.chars().count() + 4).sum();
        let gap = if wide + 2 * list.len() > self.w - 9 { 1 } else { 2 };
        let mut x = (self.w - 1 - wide - gap * (list.len() - 1)) / 2;
        for (i, (label, hot, act)) in list.iter().enumerate() {
            let w = label.chars().count() + 4;
            let on = i == self.focus;
            let f = if on { WHITE } else { GRAY };
            s.text(x, y, &format!("{} {label} {}", if on { '◄' } else { '<' }, if on { '►' } else { '>' }), f, DARK);
            if let Some(p) = label.chars().position(|c| c.to_ascii_uppercase() == *hot) {
                s.put(x + 2 + p, y, label.chars().nth(p).unwrap(), if self.night { LRED } else if on { YELLOW } else { WHITE }, DARK);
            }
            self.buttons.push((*hot, *act));
            self.hits.push(Hit { x, y, w, act: *act });
            x += w + gap;
        }
    }

    /// Okno dialogowe nad bieżącym ekranem: tekst i przyciski.
    fn dialog(&mut self, s: &mut Screen, title: &str, lines: &[&str], list: &[(&str, char, Act)]) {
        let (w, h) = (66, lines.len() + 6);
        let (x, y) = ((self.w - w) / 2, (self.h - 2 - h) / 2);
        s.shadow(x, y, w, h);
        s.frame(x, y, w, h, false, WHITE, GRAY);
        self.caption(s, x, y, w, title);
        for (i, l) in lines.iter().enumerate() {
            s.text(x + 3, y + 2 + i, l, BLACK, GRAY);
        }
        self.hits.clear();
        self.bar(s, y + h - 2, list);
    }

    pub fn draw(&mut self) -> Screen {
        let mut s = self.screen();
        // pasek górny: nazwa, zegar i przełącznik motywu
        let w = self.w;
        s.fill(2, 0, w - 5, 1, '─', LCYAN, BLUE);
        tab(&mut s, 4, 0, "ScanDisk 2k", WHITE, LCYAN, BLUE);
        tab(&mut s, w / 2 - 6, 0, &now()[11..], WHITE, LCYAN, BLUE);
        tab(&mut s, w - 13, 0, "Kolory", GRAY, LCYAN, BLUE);
        s.put(w - 12, 0, 'K', if self.night { LRED } else { YELLOW }, BLUE);
        self.hits.push(Hit { x: w - 12, y: 0, w: 6, act: Act::Theme });
        if self.night {
            night(&mut s);
        }
        s
    }

    fn screen(&mut self) -> Screen {
        self.hits.clear();
        self.buttons.clear();
        match self.view {
            View::Loading => {
                let mut s = self.window("ScanDisk 2k");
                let dots = ".".repeat(self.born.elapsed().as_millis() as usize / 300 % 4);
                s.text(5, 3, &format!("Odczytywanie informacji o dyskach{dots}"), BLACK, GRAY);
                s
            }
            View::Select => self.draw_select(),
            View::Smart => self.draw_smart(),
            View::Help => self.draw_help(),
            View::Checks => self.draw_checks(),
            View::Scan => self.draw_scan(true),
            View::Monitor => self.draw_monitor(),
            View::Tests => self.draw_tests(),
            View::Errors => self.draw_errors(),
            View::Summary => self.draw_summary(),
            View::NeedAdmin => {
                let mut s = self.draw_select();
                self.dialog(
                    &mut s,
                    "Wymagane uprawnienia",
                    &[
                        "Skan i testy czytają sektory bezpośrednio z dysku.",
                        "Windows zezwala na to tylko administratorowi.",
                        "",
                        "Program otwiera dysk wyłącznie do odczytu i niczego",
                        "na nim nie zmienia.",
                        "",
                    ],
                    &[
                        ("Administrator", 'A', Act::Elevate),
                        ("Tylko podgląd", 'P', Act::Go(View::Select)),
                        ("Demo", 'D', Act::Demo),
                    ],
                );
                s
            }
            View::ConfirmStop => {
                let mut s = self.draw_scan(false);
                self.dialog(
                    &mut s,
                    "Przerwać?",
                    &["Skanowanie nie zostało ukończone.", "Czy na pewno chcesz je przerwać?", ""],
                    &[("Nie", 'N', Act::Go(View::Scan)), ("Tak, przerwij", 'T', Act::Stop)],
                );
                s
            }
            View::Message => {
                let mut s = Screen::new(self.w, self.h, BLUE);
                let m = self.message.clone();
                let mut lines: Vec<&str> = m.iter().map(|x| x.as_str()).collect();
                lines.push("");
                let back = Act::Go(self.back_view());
                self.dialog(&mut s, "ScanDisk 2k", &lines, &[("OK", 'O', back)]);
                s
            }
        }
    }

    fn draw_select(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let rows_n = h - 17;
        let end = w - 5; // ostatnia kolumna treści
        let mut s = self.window("Wybierz dysk lub partycję");
        s.text(4, 2, "Urządzenie", BLUE, GRAY);
        s.text(end - 36, 2, "Typ", BLUE, GRAY);
        s.right(end - 15, 2, "Rozmiar", BLUE, GRAY);
        s.text(end - 12, 2, "Kondycja/zaj.", BLUE, GRAY);
        let rows = self.rows();
        self.top = self.top.min(self.sel).max((self.sel + 1).saturating_sub(rows_n));
        for (n, &(di, pi)) in rows.iter().enumerate().skip(self.top).take(rows_n) {
            let y = 3 + n - self.top;
            let d = &self.disks[di];
            let on = n == self.sel;
            let bg = if on { SELECT } else { GRAY };
            let f = |c: u8| if on { WHITE } else { c };
            s.fill(3, y, w - 7, 1, ' ', BLACK, bg);
            let mut meter = |v: f64, c: u8, t: String| {
                gauge(&mut s, end - 12, y, 8, v, c);
                s.right(end + 1, y, &t, f(BLACK), bg);
            };
            if let Some(pi) = pi {
                let p = &d.parts[pi];
                if let Some(fr) = p.free.filter(|_| p.len > 0) {
                    let u = 1.0 - fr as f64 / p.len as f64;
                    meter(u, HEAT, format!("{:.0}%", u * 100.0));
                }
                s.text(5, y, if pi + 1 == d.parts.len() { "└─" } else { "├─" }, f(DARK), bg);
                let nm = if p.label.is_empty() { if p.name.is_empty() { &p.kind } else { &p.name } } else { &p.label };
                let m = if p.mount.is_empty() { format!("#{}", p.num) } else { p.mount.clone() };
                s.text(8, y, &cut(&format!("{m:<3} {nm}"), end - 46), f(BLACK), bg);
                s.text(end - 36, y, &cut(if p.fs.is_empty() { "nieznany" } else { &p.fs }, 11), f(BLACK), bg);
                s.right(end - 15, y, &size(p.len), f(BLACK), bg);
            } else {
                match d.health.score() {
                    Some(v) => meter(v as f64 / 100.0, score_ramp(v), v.to_string()),
                    None => s.text(end - 12, y, "brak danych", f(DARK), bg),
                }
                s.text(4, y, &cut(&format!("■ {}  {}", d.title, d.model), end - 42), f(BLUE), bg);
                s.text(end - 36, y, &format!("{} {}", d.kind(), d.bus), f(BLUE), bg);
                s.right(end - 15, y, &size(d.size), f(BLUE), bg);
            }
            self.hits.push(Hit { x: 3, y, w: w - 7, act: Act::Pick(n) });
        }
        if self.top > 0 {
            s.put(w - 4, 3, '▲', BLACK, GRAY);
        }
        if self.top + rows_n < rows.len() {
            s.put(w - 4, 2 + rows_n, '▼', BLACK, GRAY);
        }
        self.rule(&mut s, 2, h - 14, w - 5);
        if let Some((d, p)) = self.target() {
            let half = (w - 8) / 2;
            let mut kv = |i: usize, k: &str, v: String| {
                let (x, y) = (4 + i % 2 * half, h - 13 + i / 2);
                s.text(x, y, k, BLUE, GRAY);
                s.text(x + 13, y, &cut(&v, half - 14), BLACK, GRAY);
            };
            let or = |v: &str| if v.is_empty() { "-".to_string() } else { v.to_string() };
            let yn = |v: Option<bool>| v.map_or("?", |x| if x { "tak" } else { "nie" }).to_string();
            if let Some(p) = p.map(|p| &d.parts[p]) {
                kv(0, "Partycja", format!("{} ({})", p.num, p.kind));
                kv(1, "Nazwa GPT", or(&p.name));
                kv(2, "Etykieta", or(&p.label));
                kv(3, "System plik.", or(&p.fs));
                kv(4, "Początek LBA", num(p.start / d.lsec as u64));
                kv(5, "Klaster", if p.cluster > 0 { size(p.cluster as u64) } else { "-".into() });
                kv(6, "Wolne", p.free.map_or("-".into(), size));
                kv(7, "Flaga błędu", yn(p.dirty));
                kv(8, "Dysk", d.model.clone());
            } else {
                let hl = &d.health;
                kv(0, "Model", or(&d.model));
                kv(1, "Nr seryjny", or(&d.serial));
                kv(2, "Firmware", or(&d.firmware));
                kv(3, "Sektor", format!("{} B log./{} B fiz.", d.lsec, d.psec));
                kv(4, "Partycje", format!("{}, {} szt.", d.style, d.parts.len()));
                kv(5, "TRIM", yn(d.trim));
                kv(6, "Temperatura", hl.temp.map_or("-".into(), |t| format!("{t} °C")));
                kv(7, "Godziny", hl.hours.map_or("-".into(), num));
                kv(8, "Stan SMART", hl.verdict().0.into());
                kv(9, "Zużycie", hl.wear.map_or("-".into(), |w| format!("{w}%")));
            }
        }
        s.text(4, h - 8, "Tryb skanu", BLUE, GRAY);
        s.text(17, h - 8, &format!("◄ {} ►", self.mode.label()), RED, GRAY);
        self.hits.push(Hit { x: 17, y: h - 8, w: 26, act: Act::Mode });
        self.hint(&mut s, if self.admin { "Strzałki: wybór   T: tryb skanu   + i -: wielkość tekstu" } else { "Podgląd bez uprawnień administratora: skan i testy o nie poproszą" });
        self.bar(&mut s, h - 6, &[
            ("Skanuj", 'S', Act::Check),
            ("Testy", 'E', Act::Bench),
            ("Tryb", 'T', Act::Mode),
            ("SMART", 'M', Act::Go(View::Smart)),
            ("Odśwież", 'O', Act::Refresh),
            ("Info", 'I', Act::Go(View::Help)),
            ("Wyjście", 'W', Act::Quit),
        ]);
        s
    }

    fn draw_smart(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = self.window("Kondycja dysku (S.M.A.R.T.)");
        if let Some((d, _)) = self.target() {
            let hl = &d.health;
            s.text(5, 3, &cut(&format!("{}: {}", d.title, d.model), w - 12), BLACK, GRAY);
            let (v, l) = hl.verdict();
            let gw = w - 40;
            let mut line = |y: usize, k: &str, v: Option<(f64, u8)>, t: String, c: u8| {
                s.text(5, y, k, BLUE, GRAY);
                match v {
                    Some((v, col)) => gauge(&mut s, 20, y, gw, v, col),
                    None => s.fill(20, y, gw, 1, '·', DARK, BLACK),
                }
                s.text(21 + gw, y, &t, c, GRAY);
            };
            let sc = hl.score();
            line(5, "Indeks", sc.map(|x| (x as f64 / 100.0, score_ramp(x))), sc.map_or("-".into(), |x| format!("{x}/100")), BLACK);
            let life = hl.wear.map(|w| 100u8.saturating_sub(w));
            line(6, "Żywotność SSD", life.map(|x| (x as f64 / 100.0, score_ramp(x))), life.map_or("-".into(), |x| format!("{x}%")), BLACK);
            let t = hl.temp;
            line(7, "Temperatura", t.map(|t| (t as f64 / 90.0, HEAT)), t.map_or("-".into(), |t| format!("{t} °C")), BLACK);
            s.text(5, 8, "Ocena SMART", BLUE, GRAY);
            s.text(20, 8, v, if hl.known { ink(l) } else { DARK }, GRAY);
            self.rule(&mut s, 2, 9, w - 5);
            if hl.rows.is_empty() {
                s.text(5, 11, "Dysk lub jego kontroler (np. mostek USB, RAID) nie udostępnia", BLACK, GRAY);
                s.text(5, 12, "danych S.M.A.R.T. przez standardowe wywołania Windows.", BLACK, GRAY);
            }
            for (i, (n, v, l)) in hl.rows.iter().take(h - 17).enumerate() {
                s.text(5, 10 + i, n, BLACK, GRAY);
                s.fill(36, 10 + i, 6, 1, '·', DARK, GRAY);
                s.text(44, 10 + i, v, if *l == 0 { BLACK } else { ink(*l) }, GRAY);
            }
        }
        self.hint(&mut s, "Indeks to własna ocena programu na podstawie danych SMART, nie wynik producenta");
        self.bar(&mut s, h - 6, &[("Powrót", 'P', Act::Go(View::Select)), ("Testy", 'E', Act::Bench)]);
        s
    }

    fn draw_help(&mut self) -> Screen {
        let mut s = self.window("Informacje");
        for (i, t) in [
            "Skan czyta kolejne sektory poniżej systemu plików, więc działa z NTFS,",
            "ReFS, FAT, exFAT, ext, Btrfs, XFS, ZFS, F2FS, APFS, HFS+, BitLocker...",
            "",
            "TRYBY SKANU",
            " Pełny    każdy sektor zaznaczonego dysku lub partycji",
            " Zajęte   pomija wolne miejsce woluminów widocznych w Windows",
            " Szybki   8000 próbek z całości; nie wykryje pojedynczych błędów",
            "",
            "MAPA",
            " różowy   odczyt trwał ponad 150 ms (także przez obciążenie systemu)",
            " R        odczytany dopiero po ponowieniu",
            " B        nieodczytany mimo trzech ponowień",
            "",
            "TESTY  prędkość, czas dostępu, ruch głowicy, stabilność i zgodność danych.",
            " Wskaźnik porównuje wynik z typowym dobrym dyskiem tej klasy.",
            "",
            "SSD: wolne miejsce po TRIM wraca jako zera bez czytania komórek pamięci.",
            "",
            "Program niczego nie naprawia ani nie zapisuje na badanym dysku. Najpierw",
            "kopia danych! Potem np. chkdsk X: /r (NTFS) lub fsck (Linux).",
            "",
            "Klawisze: strzałki, Enter, Esc, litery, + i - (tekst), K (motyw kolorów).",
        ]
        .iter()
        .enumerate()
        {
            let head = t.split("  ").next().is_some_and(|a| a.len() > 3 && a.chars().all(|c| c.is_uppercase() || c == ' '));
            s.text(4, 3 + i, t, BLACK, GRAY);
            if head {
                s.text(4, 3 + i, t.split("  ").next().unwrap_or(""), BLUE, GRAY);
            }
        }
        self.bar(&mut s, self.h - 6, &[("Powrót", 'P', Act::Go(View::Select)), ("Demo", 'D', Act::Demo)]);
        s
    }

    fn draw_checks(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = Screen::new(w, h, BLUE);
        let name = self.target().map(|(d, p)| Scan::new(d, p, self.mode, 1).title).unwrap_or_default();
        s.text(4, 4, "ScanDisk sprawdza teraz następujące obszary:", WHITE, BLUE);
        s.text(4, 5, &cut(&name, w - 8), YELLOW, BLUE);
        let (res, done) = self.checks.lock().unwrap().clone();
        for (i, t) in ["Tablica partycji", "Systemy plików", "Stan S.M.A.R.T.", "Skan powierzchni"].iter().enumerate() {
            let y = 8 + i * 2;
            let cur = i == res.len();
            s.text(10, y, t, if cur { WHITE } else { GRAY }, BLUE);
            if let Some((r, l)) = res.get(i) {
                s.put(7, y, if *l == 0 { '√' } else { '!' }, level(*l), BLUE);
                s.text(30, y, &cut(r, w - 32), level(*l), BLUE);
            } else if cur {
                s.put(7, y, '►', YELLOW, BLUE);
            }
        }
        if done {
            let mode = format!("Tryb: {}", self.mode.label());
            let save = self.h;
            self.h = save.max(44).min(save + 14); // okno pytania poniżej listy
            self.dialog(&mut s, "Skan powierzchni", &["Czy wykonać teraz skan powierzchni?", &mode, ""], &[
                ("Tak", 'T', Act::Start),
                ("Nie", 'N', Act::Go(View::Select)),
            ]);
            self.h = save;
        }
        s
    }

    fn progress(&self, s: &mut Screen, pct: f64, note: &str) {
        let (w, h) = (self.w, self.h);
        s.fill(2, h - 3, w - 5, 1, '─', LCYAN, BLUE);
        let t = if note.is_empty() { format!("{pct:.1}% gotowe").replace('.', ",") } else { note.to_string() };
        s.text(4, h - 2, &t, LCYAN, BLUE);
        let x = 19.max(t.chars().count() + 6);
        let bw = w - 3 - x;
        if self.night {
            return gauge(s, x, h - 2, bw, pct / 100.0, SKY);
        }
        s.fill(x, h - 2, bw, 1, '▒', GRAY, BLUE);
        s.fill(x, h - 2, (pct / 100.0 * bw as f64) as usize, 1, '█', YELLOW, BLUE);
    }

    /// Główny ekran: mapa i legenda jak w ScanDisku + wyświetlacz czasu odpowiedzi.
    fn draw_scan(&mut self, buttons: bool) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = self.window("Skan powierzchni");
        let Some(sh) = &self.shared else { return s };
        let g = sh.lock().unwrap().clone();
        let paused = self.ctl.pause.load(Relaxed);
        let xp = w - 30; // pionowa kreska między mapą a panelem
        s.fill(xp, 2, 1, h - 9, '│', WHITE, GRAY);
        s.put(xp, 1, '┬', WHITE, GRAY);
        s.put(xp, h - 7, '┴', WHITE, GRAY);

        // mapa: pola z pamięci sklejone do liczby miejsc na ekranie
        let lh = (4 + (h - MIN_H) / 6) & !1; // wysokość wyświetlacza
        let (mw, mh) = (xp - 5, h - 12 - lh);
        let n = (mw * mh).min(g.cells.len());
        for i in 0..n {
            let part = &g.cells[i * g.cells.len() / n..(i + 1) * g.cells.len() / n];
            let mut c = Cell { state: State::Todo, used: 0 };
            for p in part {
                c.used |= p.used;
                c.state = if p.state > c.state { p.state } else { c.state };
            }
            if c.state == State::Skipped && part.iter().any(|p| p.state == State::Todo) {
                c.state = State::Todo;
            }
            let (ch, f, b) = tile(&c);
            s.put(4 + i % mw, 2 + i / mw, ch, f, b);
        }
        let cur = g.cell_of((g.pos / scan::BLOCK).min(g.blocks() - 1)).min(g.cells.len() - 1);
        let cur = (((cur + 1) * n).div_ceil(g.cells.len()) - 1).min(n - 1);
        if g.end.is_none() && (paused || self.born.elapsed().as_millis() / 250 % 2 == 0) {
            s.put(4 + cur % mw, 2 + cur / mw, '≡', WHITE, RED);
        }

        // wyświetlacz: czas odpowiedzi na żywo
        let ly = 3 + mh;
        self.rule(&mut s, 2, ly - 1, xp - 1);
        tab(&mut s, 5, ly - 1, "Prędkość ▲ ▼ czas odpowiedzi", WHITE, WHITE, GRAY);
        s.fill(4, ly, mw, lh, ' ', DARK, BLACK);
        let now = live(&mut s, 4 + 10, ly, mw - 10, lh, &g);
        s.text(5, ly, &speed(now.1), LBLUE, BLACK);
        s.text(5, ly + lh - 1, &ms(now.0), PINK, BLACK);
        s.text(4, ly + lh, &format!("LBA {}", num((g.start + g.pos) / 512)), BLUE, GRAY);
        let l = format!("99% poniżej {}", ms(g.lat.pct(0.99)));
        s.right(4 + mw, ly + lh, &l, BLUE, GRAY);

        // panel
        let x = xp + 2;
        let sect = g.sector;
        s.text(x, 2, &cut(&g.title, 24), BLACK, GRAY);
        for (i, (v, t)) in [
            (g.len / sect, "sektorów"),
            (g.read / sect, "zbadano"),
            (g.weak_bytes.div_ceil(sect), "odzyskano"),
            (g.bad_bytes / sect, "złych"),
        ]
        .iter()
        .enumerate()
        {
            let c = if i > 1 && *v > 0 { RED } else { BLACK };
            s.right(x + 13, 4 + i, &num(*v), c, GRAY);
            s.text(x + 14, 4 + i, t, c, GRAY);
        }
        let legend = |st, used| tile(&Cell { state: st, used });
        let per = format!("= {}", size((g.len as f64 / n as f64) as u64));
        for (y, (c, f, b), t) in [
            (9, legend(State::Todo, 1), per.as_str()),
            (11, legend(State::Todo, 1), "wolne"),
            (12, legend(State::Todo, 3), "częściowo zajęte"),
            (13, legend(State::Todo, 2), "zajęte"),
            (14, legend(State::Ok, 2), "zbadane"),
            (15, legend(State::Slow, 2), "wolny odczyt"),
            (16, legend(State::Weak, 0), "odzyskane"),
            (17, legend(State::Bad, 0), "uszkodzone"),
        ] {
            s.put(x, y, c, f, b);
            s.text(x + 2, y, t, BLACK, GRAY);
        }
        let mut kv = |y: usize, k: &str, v: String| {
            s.text(x, y, k, BLUE, GRAY);
            s.right(x + 24, y, &v, BLACK, GRAY);
        };
        kv(19, "Czas", time(g.elapsed));
        kv(20, "Do końca", if g.end.is_some() { "-".into() } else { g.eta().map_or("-".into(), time) });
        kv(21, "Prędkość", speed(g.speed));
        kv(23, "Temperatura", g.temp.map_or("-".into(), |t| format!("{t} °C")));
        gauge(&mut s, x, 22, 24, g.speed / g.max.max(g.speed).max(1.0), COOL);
        let t = g.temp.unwrap_or(0);
        gauge(&mut s, x, 24, 24, t as f64 / 90.0, HEAT);
        // na wyższym ekranie zostaje miejsce na ostatnie błędy
        if h > 40 {
            s.text(x, 27, "Ostatnie błędy (LBA)", BLUE, GRAY);
            if g.spots.is_empty() {
                s.text(x, 28, "brak", BLACK, GRAY);
            }
            for (i, p) in g.spots.iter().rev().take(h - 36).enumerate() {
                let (c, f, b) = legend(if p.bad { State::Bad } else { State::Weak }, 0);
                s.put(x, 28 + i, c, f, b);
                s.text(x + 2, 28 + i, &num(p.off / 512), BLACK, GRAY);
                s.right(x + 24, 28 + i, &size(p.len), BLACK, GRAY);
            }
        }
        self.progress(&mut s, g.percent(), if !g.note.is_empty() { &g.note } else if paused { "WSTRZYMANO" } else { "" });
        if buttons {
            self.scan_bar(&mut s, paused, ("Więcej", 'C', Act::Go(View::Monitor)));
        }
        s
    }

    fn scan_bar(&mut self, s: &mut Screen, paused: bool, other: (&str, char, Act)) {
        self.bar(s, self.h - 6, &[
            (if paused { "Wznów" } else { "Pauza" }, if paused { 'W' } else { 'P' }, Act::Pause),
            other,
            ("Lista błędów", 'L', Act::Go(View::Errors)),
            ("Zakończ", 'Z', Act::Go(View::ConfirmStop)),
        ]);
    }

    /// Szczegóły pracy dysku w czterech panelach.
    fn draw_monitor(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = Screen::new(w, h, BLUE);
        let Some(sh) = &self.shared else { return s };
        let g = sh.lock().unwrap().clone();
        let paused = self.ctl.pause.load(Relaxed);
        let pw = w - 3;
        let avg = g.average();
        // panel na żywo tylko na wyższym ekranie; na małym jest obok mapy
        let lv = if h >= 44 { (8 + (h - 44) / 3) & !1 } else { 0 };
        let gh = h - 26 - lv;

        // profil prędkości wzdłuż dysku
        panel(&mut s, 1, 1, pw, gh + 4, "Profil prędkości", OLIVE);
        tab(&mut s, 21, 1, &cut(&g.title, w - 40), LABEL, OLIVE, BLACK);
        // wskaźnik aktywności: dwa klocki krążące wokół środka
        let ph = if paused { 0 } else { self.born.elapsed().as_millis() as usize / 200 % 4 };
        tab(&mut s, w - 15, 1, ["█▄▄ · ▀▀█", "▄▄▄ • ▀▀▀", "▄▄█ · █▀▀", "▀▀▀ • ▄▄▄"][ph], LCYAN, OLIVE, BLACK);
        let (gx, gw) = (10, w - 14);
        let gn = g.graph.len();
        let v: Vec<f64> = (0..gw)
            .map(|i| {
                let a = i * gn / gw;
                let e = ((i + 1) * gn / gw).max(a + 1);
                let (b, t) = g.graph[a..e].iter().fold((0, 0.0), |z, x| (z.0 + x.0, z.1 + x.1));
                if t > 0.0 { b as f64 / t } else { 0.0 }
            })
            .collect();
        let top = v.iter().cloned().fold(1.0, f64::max);
        let cols: Vec<(f64, u8)> = v.iter().map(|&a| (a / top, if a < avg * 0.5 { REDS } else if a < avg * 0.8 { AMBER } else { SKY })).collect();
        plot(&mut s, gx, 2, gh, &cols);
        for r in 0..gh {
            s.put(gx - 1, 2 + r, if r % 3 == 0 { '┤' } else { '│' }, OLIVE, BLACK);
            if r % 3 == 0 {
                s.right(gx - 1, 2 + r, &format!("{:.0}", top / 1e6 * (gh - r) as f64 / gh as f64), TEXT, BLACK);
                for i in (0..gw).step_by(4) {
                    if s.cells[(2 + r) * w + gx + i].c == ' ' {
                        s.put(gx + i, 2 + r, '·', HOLE, BLACK);
                    }
                }
            }
        }
        let ay = 2 + gh;
        s.text(3, ay, "MB/s", DARK, BLACK);
        s.fill(gx, ay, gw, 1, '─', OLIVE, BLACK);
        s.put(gx - 1, ay, '└', OLIVE, BLACK);
        for k in 0..=4 {
            let x = gx + k * (gw - 1) / 4;
            s.put(x, ay, '┬', OLIVE, BLACK);
            let t = size(g.len * k as u64 / 4);
            let n = t.chars().count();
            s.text(x.saturating_sub(n / 2).min(w - 3 - n), ay + 1, &t, TEXT, BLACK);
        }

        // ostatnie sekundy: prędkość w górę, czas odpowiedzi w dół
        let ly = gh + 5;
        if lv > 0 {
            panel(&mut s, 1, ly, pw, lv, "Na żywo", INDIGO);
            let bw = 27;
            let ww = pw - bw - 4;
            let last = live(&mut s, 3, ly + 1, ww, lv - 2, &g);
            let seen = || g.recent.iter().rev().take(ww);
            let bx = w - 3 - bw;
            let mid = ly + (lv - 2) / 2;
            let mut row = |y: usize, c: u8, k: &str, v: String| {
                s.text(bx, y, k, c, BLACK);
                s.right(bx + bw, y, &v, TEXT, BLACK);
            };
            row(mid - 1, LBLUE, "▲ Prędkość", speed(last.1));
            row(mid, LBLUE, "▲ Szczyt", speed(seen().fold(0.0, |a, p| p.1.max(a))));
            row(mid + 1, PINK, "▼ Odpowiedź", ms(last.0));
            row(mid + 2, PINK, "▼ Szczyt", ms(seen().fold(0.0, |a, p| p.0.max(a))));
        }

        // rozkład czasów odpowiedzi
        let hy = ly + lv;
        panel(&mut s, 1, hy, pw, 8, "Rozkład czasów odpowiedzi", BRICK);
        let sum = g.hist.iter().sum::<u64>().max(1) as f64;
        for (i, n) in g.hist.iter().enumerate() {
            s.right(13, hy + 1 + i, HIST[i], TEXT, BLACK);
            // skala logarytmiczna, żeby pojedyncze wolne odczyty też było widać
            let f = if *n == 0 { 0.0 } else { ((*n as f64).ln() + 1.0) / (sum.ln() + 1.0) };
            gauge(&mut s, 14, hy + 1 + i, w - 38, f, [LEAF, LEAF, LEAF, AMBER, ROSE, REDS][i]);
            s.right(w - 13, hy + 1 + i, &num(*n), TEXT, BLACK);
            s.right(w - 4, hy + 1 + i, &format!("{:.2}%", *n as f64 * 100.0 / sum).replace('.', ","), LABEL, BLACK);
        }

        // liczby
        let py = hy + 8;
        panel(&mut s, 1, py, pw, 6, "Pomiary", OLIVE);
        let third = (w - 4) / 3;
        let mut put = |c: usize, r: usize, k: &str, v: String| {
            let x = 3 + c * third;
            s.text(x, py + 1 + r, k, LABEL, BLACK);
            s.right(x + third - 3, py + 1 + r, &v, TEXT, BLACK);
        };
        put(0, 0, "Czas", time(g.elapsed));
        put(0, 1, "Do końca", g.eta().map_or("-".into(), time));
        put(0, 2, "Odczytano", size(g.read));
        put(0, 3, "Z", size(g.total));
        put(1, 0, "Teraz", speed(g.speed));
        put(1, 1, "Średnio", speed(avg));
        put(1, 2, "Min", speed(g.min));
        put(1, 3, "Maks", speed(g.max));
        put(2, 0, "Typowo", ms(g.lat.pct(0.5)));
        put(2, 1, "99%", ms(g.lat.pct(0.99)));
        put(2, 2, "Najdłużej", ms(g.lat.max));
        let t = |t: Option<i32>| t.map_or("-".to_string(), |t| t.to_string());
        put(2, 3, "Temp./maks", format!("{}/{} °C", t(g.temp), t(g.temp_max)));
        for c in 1..3 {
            s.fill(1 + c * third, py + 1, 1, 4, '│', OLIVE, BLACK);
            s.put(1 + c * third, py, '┬', OLIVE, BLACK);
            s.put(1 + c * third, py + 5, '┴', OLIVE, BLACK);
        }
        self.progress(&mut s, g.percent(), if paused { "WSTRZYMANO" } else { "" });
        self.scan_bar(&mut s, paused, ("Mapa", 'M', Act::Go(View::Scan)));
        s
    }

    fn draw_tests(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let mut s = self.window("Testy wydajności i stabilności");
        let Some(sh) = &self.bench else { return s };
        let b = sh.lock().unwrap().clone();
        s.text(4, 2, &cut(&b.title, w - 10), BLUE, GRAY);
        let gx = w - 40;
        let spin = ['│', '/', '─', '\\'][self.born.elapsed().as_millis() as usize / 150 % 4];
        for (i, t) in b.tests.iter().enumerate() {
            let y = 4 + i * 2 + if h >= 44 { i } else { 0 };
            let (c, col) = match t.st {
                St::Wait => ('·', DARK),
                St::Run => (spin, BLUE),
                St::Skip => ('-', DARK),
                St::Done if t.level == 0 => ('√', 2),
                St::Done => ('!', ink(t.level)),
            };
            s.put(4, y, c, col, GRAY);
            s.text(6, y, t.name, if t.st == St::Wait { DARK } else { BLACK }, GRAY);
            let note = if t.note.is_empty() { t.what } else { &t.note };
            s.text(6, y + 1, &cut(note, w - 12), if t.level == 2 { RED } else { DARK }, GRAY);
            match t.st {
                St::Done => gauge(&mut s, gx, y, 16, t.gauge, [LEAF, AMBER, REDS][t.level as usize]),
                St::Run => gauge(&mut s, gx, y, 16, t.progress, SKY),
                _ => {}
            }
            let v = if t.st == St::Run { format!("{:.0}%", t.progress * 100.0) } else { t.value.clone() };
            s.right(w - 5, y, &v, if t.st == St::Run { BLUE } else { ink(t.level) }, GRAY);
        }
        // przebieg bieżącego testu
        let y0 = if h >= 44 { 23 } else { 17 };
        let lh = h - 8 - y0;
        let pw = w - 9;
        self.rule(&mut s, 2, y0 - 1, w - 5);
        let run = b.tests.iter().find(|t| t.st == St::Run);
        let cap = run.map_or("Przebieg".to_string(), |t| format!("Przebieg: {}", t.name));
        tab(&mut s, 5, y0 - 1, &if b.unit.is_empty() { cap } else { format!("{cap} [{}]", b.unit) }, WHITE, WHITE, GRAY);
        s.fill(4, y0, pw, lh, ' ', DARK, BLACK);
        let from = b.series.len().saturating_sub(pw - 10);
        let v = &b.series[from..];
        let top = v.iter().cloned().fold(0.0, f64::max).max(1e-9);
        let (f, ramp): (Vec<f64>, u8) =
            if b.unit == "ms" { (v.iter().map(|&a| lat_frac(a)).collect(), HEAT) } else { (v.iter().map(|a| a / top).collect(), COOL) };
        if lh >= 12 {
            // dużo miejsca: wykres lustrzany wokół osi
            wave(&mut s, 4, y0 + lh / 2 - 1, pw - 10, lh / 2, &f, ramp, true);
            wave(&mut s, 4, y0 + lh / 2, pw - 10, lh / 2, &f, ramp, false);
        } else {
            plot(&mut s, 4, y0, lh, &f.iter().map(|&a| (a, ramp)).collect::<Vec<_>>());
        }
        if let Some(l) = v.last() {
            let t = |v: f64| if b.unit == "ms" { ms(v) } else { format!("{v:.0}") };
            s.right(4 + pw, y0, &format!("maks {}", t(top)), GRAY, BLACK);
            s.right(4 + pw, y0 + 1, &t(*l), WHITE, BLACK);
        }
        if b.errors > 0 {
            s.right(w - 5, 2, &format!("błędy odczytu: {}", b.errors), RED, GRAY);
        }
        if b.end {
            let t = match b.lost {
                Some(e) => format!("Testy przerwane: {}", scan::error_text(e)),
                None if b.stopped => "Testy przerwane przez użytkownika".into(),
                None => "Testy zakończone. Wskaźnik: 100% to typowy dobry dysk tej klasy".into(),
            };
            self.hint(&mut s, &t);
            self.bar(&mut s, h - 6, &[("Raport", 'R', Act::Save), ("Powtórz", 'P', Act::Bench), ("Menu", 'M', Act::Home)]);
        } else {
            let done: f64 = b.tests.iter().map(|t| if t.st == St::Run { t.progress } else { (t.st != St::Wait) as u8 as f64 }).sum();
            self.progress(&mut s, done / b.tests.len() as f64 * 100.0, "");
            self.bar(&mut s, h - 6, &[("Przerwij", 'P', Act::StopTests)]);
        }
        s
    }

    fn draw_errors(&mut self) -> Screen {
        let (w, h) = (self.w, self.h);
        let (page, room) = (h - 12, w - 13);
        let mut s = self.window("Lista błędów");
        let Some(sh) = &self.shared else { return s };
        let g = sh.lock().unwrap().clone();
        s.text(4, 2, "LBA", BLUE, GRAY);
        s.right(28, 2, "Rozmiar", BLUE, GRAY);
        s.text(30, 2, "Stan", BLUE, GRAY);
        s.text(42, 2, "Położenie / plik", BLUE, GRAY);
        self.rule(&mut s, 2, 3, w - 5);
        type Row = (Option<(String, String, bool)>, String);
        let mut lines: Vec<Row> = vec![];
        for p in &g.spots {
            let place = if p.place.is_empty() { scan::error_text(p.err) } else { p.place.clone() };
            lines.push((Some((num(p.off / 512), size(p.len), p.bad)), place));
            lines.extend(p.files.iter().map(|f| (None, f.clone())));
        }
        if lines.is_empty() {
            s.text(4, 5, "Nie znaleziono uszkodzonych ani odzyskanych sektorów.", 2, GRAY);
        }
        self.scroll = self.scroll.min(lines.len().saturating_sub(page));
        for (i, (l, t)) in lines.iter().skip(self.scroll).take(page).enumerate() {
            let y = 4 + i;
            if let Some((a, b, bad)) = l {
                s.text(4, y, a, BLACK, GRAY);
                s.right(28, y, b, BLACK, GRAY);
                s.text(30, y, if *bad { "USZKODZONY" } else { "odzyskany" }, if *bad { RED } else { 2 }, GRAY);
                s.text(42, y, &cut(t, w - 47), BLACK, GRAY);
            } else {
                // koniec ścieżki jest ważniejszy niż początek
                let n = t.chars().count();
                let t: String = if n > room { "..".chars().chain(t.chars().skip(n - (room - 2))).collect() } else { t.clone() };
                s.text(7, y, &t, BLUE, GRAY);
            }
        }
        if lines.len() > page {
            self.hint(&mut s, &format!("▲▼ {}-{} z {}", self.scroll + 1, (self.scroll + page).min(lines.len()), lines.len()));
        }
        let back = Act::Go(if g.end.is_none() { View::Scan } else { View::Summary });
        self.bar(&mut s, h - 6, &[("Powrót", 'P', back)]);
        s
    }

    fn draw_summary(&mut self) -> Screen {
        let mut s = self.draw_scan(false);
        let Some(sh) = &self.shared else { return s };
        let g = sh.lock().unwrap().clone();
        let (mut lines, l) = verdict(&g);
        let heads = lines.len();
        lines.resize(4, String::new());
        for (k, v) in [
            ("Odczytano", format!("{} z {}", size(g.read), size(g.len))),
            ("Czas / średnia", format!("{} / {}", time(g.elapsed), speed(g.average()))),
            ("Uszkodzone sektory", format!("{} ({})", num(g.bad_bytes / g.sector), size(g.bad_bytes))),
            ("Odzyskane sektory", num(g.weak_bytes.div_ceil(g.sector))),
            ("Niezbadane w pobliżu", size(g.unread)),
            ("Wolne odczyty >150 ms", num(g.hist[4] + g.hist[5])),
            ("Temperatura maks.", g.temp_max.map_or("-".into(), |t| format!("{t} °C"))),
        ] {
            lines.push(format!("{k:<24}{v}"));
        }
        lines.push(String::new());
        let refs: Vec<&str> = lines.iter().map(|x| x.as_str()).collect();
        self.dialog(&mut s, "Wynik skanowania", &refs, &[
            ("Lista błędów", 'L', Act::Go(View::Errors)),
            ("Raport", 'R', Act::Save),
            ("Menu", 'M', Act::Home),
            ("Wyjście", 'W', Act::Quit),
        ]);
        let (x, y) = ((self.w - 66) / 2 + 3, (self.h - 2 - refs.len() - 6) / 2 + 2);
        for (i, t) in refs.iter().take(heads).enumerate() {
            s.text(x, y + i, t, ink(l), GRAY);
        }
        s
    }
}
