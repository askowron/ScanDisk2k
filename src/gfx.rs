//! Emulowany ekran tekstowy: siatka znaków z fontem IBM VGA 9x16 i paletą VGA.
use crate::cp437::code;

/// Najmniejsza siatka, na której mieszczą się wszystkie ekrany.
pub const MIN_W: usize = 80;
pub const MIN_H: usize = 34;
pub const CW: usize = 9;
pub const CH: usize = 16;

pub const BLUE: u8 = 1;
pub const RED: u8 = 4;
pub const GRAY: u8 = 7;
pub const DARK: u8 = 8;
pub const LBLUE: u8 = 9;
pub const LGREEN: u8 = 10;
pub const LCYAN: u8 = 11;
pub const LRED: u8 = 12;
pub const PINK: u8 = 13;
pub const YELLOW: u8 = 14;
pub const WHITE: u8 = 15;

const PALETTE: [u32; 16] = [
    0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xAA5500, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55,
    0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF,
];
static FONT: &[u8; 4096] = include_bytes!("../assets/vga_8x16.bin");

type Glyph = [u16; CH];

fn rom(c: char) -> Glyph {
    let i = code(c) as usize;
    std::array::from_fn(|y| {
        let b = FONT[i * CH + y] as u16;
        // karta VGA powiela ósmą kolumnę tylko w znakach ramek
        b << 1 | if (0xC0..=0xDF).contains(&i) { b & 1 } else { 0 }
    })
}

/// Polskie litery: znak bazowy z ROM-u + dorysowany znak diakrytyczny.
pub fn glyph(c: char) -> Glyph {
    let (base, mark) = match c {
        'ą' => ('a', 'o'),
        'ę' => ('e', 'o'),
        'Ą' => ('A', 'o'),
        'Ę' => ('E', 'o'),
        'ć' => ('c', 'a'),
        'ń' => ('n', 'a'),
        'ś' => ('s', 'a'),
        'ź' => ('z', 'a'),
        'Ć' => ('C', 'a'),
        'Ń' => ('N', 'a'),
        'Ó' => ('O', 'a'),
        'Ś' => ('S', 'a'),
        'Ź' => ('Z', 'a'),
        'ż' => ('z', 'd'),
        'Ż' => ('Z', 'd'),
        'ł' => ('l', 's'),
        'Ł' => ('L', 's'),
        '–' | '—' => return rom('-'),
        '„' | '”' => return rom('"'),
        _ => return rom(c),
    };
    let mut g = rom(base);
    let top = if base.is_uppercase() { 0 } else { 2 };
    match mark {
        'a' => {
            g[top] |= 0b000011000;
            g[top + 1] |= 0b000110000;
        }
        'd' => g[top] |= 0b000110000,
        'o' => {
            g[12] |= 0b000011000;
            g[13] |= 0b000110000;
            g[14] |= 0b000011100;
        }
        _ if c == 'ł' => {
            g[5] |= 0b000001100;
            g[6] |= 0b000111000;
            g[7] |= 0b001110000;
            g[8] |= 0b011000000;
        }
        _ => {
            g[5] |= 0b000110000;
            g[6] |= 0b011100000;
            g[7] |= 0b111000000;
        }
    }
    g
}

#[derive(Clone, Copy, PartialEq)]
pub struct Ch {
    pub c: char,
    pub fg: u8,
    pub bg: u8,
}

#[derive(Clone, PartialEq)]
pub struct Screen {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<Ch>,
}

impl Screen {
    pub fn new(w: usize, h: usize, bg: u8) -> Self {
        Screen { w, h, cells: vec![Ch { c: ' ', fg: GRAY, bg }; w * h] }
    }
    pub fn put(&mut self, x: usize, y: usize, c: char, fg: u8, bg: u8) {
        if x < self.w && y < self.h {
            self.cells[y * self.w + x] = Ch { c, fg, bg };
        }
    }
    pub fn text(&mut self, x: usize, y: usize, s: &str, fg: u8, bg: u8) {
        for (i, c) in s.chars().enumerate() {
            self.put(x + i, y, c, fg, bg);
        }
    }
    pub fn right(&mut self, x_end: usize, y: usize, s: &str, fg: u8, bg: u8) {
        self.text(x_end.saturating_sub(s.chars().count()), y, s, fg, bg);
    }
    pub fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, c: char, fg: u8, bg: u8) {
        for j in y..y + h {
            for i in x..x + w {
                self.put(i, j, c, fg, bg);
            }
        }
    }
    pub fn frame(&mut self, x: usize, y: usize, w: usize, h: usize, double: bool, fg: u8, bg: u8) {
        let k: Vec<char> = if double { "╔═╗║╚╝" } else { "┌─┐│└┘" }.chars().collect();
        self.fill(x, y, w, h, ' ', fg, bg);
        self.fill(x, y, w, 1, k[1], fg, bg);
        self.fill(x, y + h - 1, w, 1, k[1], fg, bg);
        self.fill(x, y, 1, h, k[3], fg, bg);
        self.fill(x + w - 1, y, 1, h, k[3], fg, bg);
        self.put(x, y, k[0], fg, bg);
        self.put(x + w - 1, y, k[2], fg, bg);
        self.put(x, y + h - 1, k[4], fg, bg);
        self.put(x + w - 1, y + h - 1, k[5], fg, bg);
    }
    /// Cień okna dialogowego jak w programach DOS.
    pub fn shadow(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for j in y + 1..=y + h {
            for i in x + 2..x + w + 2 {
                if (i >= x + w || j == y + h) && i < self.w && j < self.h {
                    let c = &mut self.cells[j * self.w + i];
                    (c.fg, c.bg) = (DARK, 0);
                }
            }
        }
    }

    /// Dla okna w pikselach: (powiększenie, kolumny, wiersze, margines x, margines y).
    pub fn layout(w: usize, h: usize, zoom: usize) -> (usize, usize, usize, usize, usize) {
        let s = zoom.min(w / (MIN_W * CW)).min(h / (MIN_H * CH)).max(1);
        let (c, r) = ((w / (CW * s)).max(MIN_W), (h / (CH * s)).max(MIN_H));
        (s, c, r, w.saturating_sub(c * CW * s) / 2, h.saturating_sub(r * CH * s) / 2)
    }

    pub fn render(&self, w: usize, h: usize, zoom: usize, buf: &mut Vec<u32>) {
        buf.clear();
        buf.resize(w * h, 0);
        let (s, _, _, ox, oy) = Self::layout(w, h, zoom);
        for (i, c) in self.cells.iter().enumerate() {
            let (cx, cy) = (i % self.w * CW, i / self.w * CH);
            let g = glyph(c.c);
            let (fg, bg) = (PALETTE[c.fg as usize], PALETTE[c.bg as usize]);
            for (y, row) in g.iter().enumerate() {
                for k in 0..s {
                    let py = oy + (cy + y) * s + k;
                    if py >= h {
                        break;
                    }
                    for x in 0..CW {
                        let v = if row >> (CW - 1 - x) & 1 != 0 { fg } else { bg };
                        let px = ox + (cx + x) * s;
                        if px < w {
                            buf[py * w + px..py * w + (px + s).min(w)].fill(v);
                        }
                    }
                }
            }
        }
    }
}
