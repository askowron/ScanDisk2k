#![windows_subsystem = "windows"]
//! ScanDisk 2k: skaner powierzchni dysków HDD/SSD w stylu MS-DOS.
//!
//! scandisk2k.exe                  dyski fizyczne (wymaga administratora)
//! scandisk2k.exe --image PLIK     skan obrazu dysku (.img, .vhd o stałym rozmiarze...)
//! scandisk2k.exe --demo           dysk pokazowy z błędami

mod bench;
mod cp437;
mod fs;
mod gfx;
mod scan;
mod ui;
mod win;

use gfx::{CH, CW, Screen};
use minifb::{Key as K, KeyRepeat, MouseButton, MouseMode, ScaleMode, Window, WindowOptions};
use ui::{App, Key};

fn map(k: K) -> Option<Key> {
    Some(match k {
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::Left => Key::Left,
        K::Right | K::Tab => Key::Right,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Enter | K::NumPadEnter | K::Space => Key::Enter,
        K::Escape => Key::Esc,
        _ => {
            let s = format!("{k:?}");
            let mut c = s.chars();
            match (c.next(), c.next()) {
                (Some(c), None) if c.is_ascii_uppercase() => Key::Char(c),
                _ => return None,
            }
        }
    })
}

fn fail(msg: &str) -> ! {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            win::wide(msg).as_ptr(),
            win::wide("ScanDisk 2k").as_ptr(),
            0x10,
        )
    };
    std::process::exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fixed = match args.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
        [] => None,
        ["--demo"] => Some(ui::demo_disk()),
        ["--image", p] => match win::image(p) {
            Ok(d) if d.size > 0 => Some(d),
            Ok(_) => fail("Obraz jest pusty."),
            Err(e) => fail(&format!("Nie można otworzyć obrazu:\n{e}")),
        },
        _ => fail("Użycie: scandisk2k [--demo | --image PLIK]"),
    };

    let (sw, sh) = unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
        (GetSystemMetrics(0).max(1) as usize, GetSystemMetrics(1).max(1) as usize)
    };
    let mut zoom = (sh / 1080).max(1);
    let (_, cols, rows, ..) = Screen::layout(sw * 3 / 4, sh.saturating_sub(130), zoom);
    let (scale, ..) = Screen::layout(sw, sh, zoom);
    let opt = WindowOptions { resize: true, scale_mode: ScaleMode::UpperLeft, ..Default::default() };
    let mut w = Window::new("ScanDisk 2k", cols * CW * scale, rows * CH * scale, opt).unwrap_or_else(|e| fail(&format!("Nie można utworzyć okna:\n{e}")));
    w.set_target_fps(30);

    let mut app = App::new(fixed);
    // jedyne ustawienie programu: motyw kolorów
    let cfg = std::env::var_os("APPDATA").map(|d| std::path::Path::new(&d).join("ScanDisk2k.cfg"));
    app.night = cfg.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.trim() == "night");
    let mut saved = app.night;
    let mut buf = vec![];
    let mut last: Option<(Screen, (usize, usize), usize)> = None;
    let mut down = false;
    while w.is_open() && !app.quit {
        app.tick();
        if app.night != saved {
            saved = app.night;
            if let Some(p) = &cfg {
                let _ = std::fs::write(p, if saved { "night" } else { "classic" });
            }
        }
        let size = w.get_size();
        zoom = zoom.min(Screen::layout(size.0, size.1, zoom).0.max(1));
        (_, app.w, app.h, _, _) = Screen::layout(size.0, size.1, zoom);
        let screen = app.draw();
        // przerysowujemy tylko przy zmianach, żeby nie obciążać procesora
        if size.0 > 0 && size.1 > 0 && last.as_ref().is_none_or(|l| l.0 != screen || l.1 != size || l.2 != zoom) {
            screen.render(size.0, size.1, zoom, &mut buf);
            if w.update_with_buffer(&buf, size.0, size.1).is_err() {
                break;
            }
            last = Some((screen, size, zoom));
        } else {
            w.update();
        }
        for k in w.get_keys_pressed(KeyRepeat::Yes) {
            match k {
                K::Equal | K::NumPadPlus => zoom = Screen::layout(size.0, size.1, zoom + 1).0,
                K::Minus | K::NumPadMinus => zoom = zoom.saturating_sub(1).max(1),
                _ => {}
            }
            if let Some(k) = map(k) {
                app.key(k);
            }
        }
        let now = w.get_mouse_down(MouseButton::Left);
        if now && !down {
            if let Some((x, y)) = w.get_unscaled_mouse_pos(MouseMode::Discard) {
                let (s, _, _, ox, oy) = last.as_ref().map_or((1, 0, 0, 0, 0), |l| Screen::layout(l.1.0, l.1.1, l.2));
                let (x, y) = (x as usize, y as usize);
                if x >= ox && y >= oy {
                    app.click((x - ox) / (CW * s), (y - oy) / (CH * s));
                }
            }
        }
        down = now;
        if let Some((_, dy)) = w.get_scroll_wheel() {
            if dy != 0.0 {
                app.key(if dy > 0.0 { Key::Up } else { Key::Down });
            }
        }
    }
    app.close_request();
    // odczyt z uszkodzonego dysku może wisieć w sterowniku: nie czekamy na wątek
    std::process::exit(0);
}
