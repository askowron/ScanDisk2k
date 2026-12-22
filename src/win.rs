//! Warstwa systemowa: wykrywanie dysków, woluminów, S.M.A.R.T. Nigdzie nie zapisuje na dysk.
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::*;

use crate::fs;

#[derive(Clone, Default, Debug)]
pub struct Part {
    pub num: u32,
    pub start: u64,
    pub len: u64,
    pub kind: String,
    pub name: String,
    pub fs: String,
    pub label: String,
    pub mount: String,
    /// `\\?\Volume{...}` bez końcowego ukośnika
    pub volume: Option<String>,
    pub free: Option<u64>,
    pub cluster: u32,
    pub dirty: Option<bool>,
}

#[derive(Clone, Default, Debug)]
pub struct Health {
    pub temp: Option<i32>,
    pub hours: Option<u64>,
    pub cycles: Option<u64>,
    /// zużycie w procentach (0 = nowy)
    pub wear: Option<u8>,
    pub realloc: u64,
    pub pending: u64,
    pub uncorr: u64,
    pub media_err: u64,
    pub critical: bool,
    pub known: bool,
    /// (nazwa, wartość, poziom 0 ok / 1 uwaga / 2 źle)
    pub rows: Vec<(String, String, u8)>,
}

impl Health {
    /// Indeks kondycji 0–100 z danych S.M.A.R.T. (własna heurystyka programu).
    pub fn score(&self) -> Option<u8> {
        if !self.known {
            return None;
        }
        let pen = |n: u64, base: u64, per: u64, cap: u64| if n == 0 { 0 } else { (base + n * per).min(cap) };
        let mut p = pen(self.realloc.div_ceil(4), 5, 1, 35)
            + pen(self.pending, 10, 1, 40)
            + pen(self.uncorr, 15, 1, 40)
            + pen(self.media_err, 10, 1, 40)
            + self.wear.unwrap_or(0) as u64 / 2;
        p += match self.temp.unwrap_or(0) {
            70.. => 15,
            60..=69 => 5,
            _ => 0,
        };
        let s = 100u64.saturating_sub(p);
        Some(if self.critical { s.min(10) } else { s } as u8)
    }
    pub fn verdict(&self) -> (&'static str, u8) {
        if !self.known {
            return ("brak danych", 0);
        }
        if self.critical {
            return ("ZAGROŻONY", 2);
        }
        if self.realloc + self.pending + self.uncorr + self.media_err > 0 || self.wear.unwrap_or(0) >= 90 {
            return ("UWAGA", 1);
        }
        ("DOBRY", 0)
    }
}

#[derive(Clone, Default, Debug)]
pub struct Disk {
    pub path: String,
    pub title: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub bus: String,
    pub ssd: Option<bool>,
    pub trim: Option<bool>,
    pub size: u64,
    pub lsec: u32,
    pub psec: u32,
    pub style: String,
    pub removable: bool,
    pub parts: Vec<Part>,
    pub health: Health,
    pub demo: bool,
    pub image: bool,
}

impl Disk {
    pub fn kind(&self) -> &'static str {
        match self.ssd {
            Some(true) => "SSD",
            Some(false) => "HDD",
            None if self.image => "OBR",
            None => "?",
        }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn unwide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
}
fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

pub fn open(path: &str, access: u32, flags: u32) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(flags)
        .open(path)
}

/// Zwraca (bajty, czy było więcej danych) albo kod błędu Windows.
pub fn ioctl(f: &File, code: u32, input: &[u8], out_len: usize) -> Result<(Vec<u8>, bool), u32> {
    // Vec<u64>, aby bufor był wyrównany do 8 bajtów
    let mut out = vec![0u64; out_len.div_ceil(8)];
    let mut got = 0u32;
    unsafe {
        let ok = DeviceIoControl(
            f.as_raw_handle() as HANDLE,
            code,
            input.as_ptr() as *const c_void,
            input.len() as u32,
            out.as_mut_ptr() as *mut c_void,
            out_len as u32,
            &mut got,
            std::ptr::null_mut(),
        );
        let err = if ok == 0 { GetLastError() } else { 0 };
        if err != 0 && err != ERROR_MORE_DATA {
            return Err(err);
        }
        let bytes = std::slice::from_raw_parts(out.as_ptr() as *const u8, (got as usize).min(out_len));
        Ok((bytes.to_vec(), err == ERROR_MORE_DATA))
    }
}

fn query(f: &File, prop: i32, out: usize) -> Option<Vec<u8>> {
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&prop.to_le_bytes());
    ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, out).ok().map(|r| r.0)
}

fn bus_name(b: u32) -> &'static str {
    match b {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "1394",
        6 => "FC",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "VIRT",
        15 => "VHD",
        16 => "SPACES",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "?",
    }
}

pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// Uruchamia ponownie program z podniesionymi uprawnieniami (okno UAC).
pub fn relaunch_as_admin() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    r as usize > 32
}

struct Vol {
    disk: u32,
    part: u32,
    volume: String,
    mount: String,
    label: String,
    fs: String,
    free: Option<u64>,
    cluster: u32,
    dirty: Option<bool>,
}

fn volumes() -> Vec<Vol> {
    let mut res = vec![];
    let mut name = [0u16; 260];
    unsafe {
        let h = FindFirstVolumeW(name.as_mut_ptr(), 260);
        if h == INVALID_HANDLE_VALUE {
            return res;
        }
        loop {
            let root = unwide(&name);
            if let Some(v) = volume(&root) {
                res.push(v);
            }
            if FindNextVolumeW(h, name.as_mut_ptr(), 260) == 0 {
                break;
            }
        }
        FindVolumeClose(h);
    }
    res
}

fn volume(root: &str) -> Option<Vol> {
    let volume = root.trim_end_matches('\\').to_string();
    let f = open(&volume, 0, 0).ok()?;
    let (n, _) = ioctl(&f, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12).ok()?;
    if n.len() < 12 || u32at(&n, 0) != 7 {
        return None; // 7 = FILE_DEVICE_DISK (pomijamy CD/DVD)
    }
    let w = wide(root);
    let (mut paths, mut label, mut fsn) = ([0u16; 1024], [0u16; 261], [0u16; 64]);
    let (mut got, mut spc, mut bps, mut fc, mut tc) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut free = 0u64;
    unsafe {
        GetVolumePathNamesForVolumeNameW(w.as_ptr(), paths.as_mut_ptr(), 1024, &mut got);
        GetVolumeInformationW(
            w.as_ptr(),
            label.as_mut_ptr(),
            261,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fsn.as_mut_ptr(),
            64,
        );
        let has_free = GetDiskFreeSpaceExW(w.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), &mut free) != 0;
        GetDiskFreeSpaceW(w.as_ptr(), &mut spc, &mut bps, &mut fc, &mut tc);
        Some(Vol {
            disk: u32at(&n, 4),
            part: u32at(&n, 8),
            mount: unwide(&paths).trim_end_matches('\\').to_string(),
            label: unwide(&label),
            fs: unwide(&fsn),
            free: has_free.then_some(free),
            cluster: spc.saturating_mul(bps),
            dirty: ioctl(&f, FSCTL_IS_VOLUME_DIRTY, &[], 4).ok().filter(|r| r.0.len() == 4).map(|r| u32at(&r.0, 0) & 1 != 0),
            volume,
        })
    }
}

fn partitions(f: &File) -> Option<(String, Vec<Part>)> {
    let b = ioctl(f, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], 48 + 144 * 256).ok()?.0;
    if b.len() < 48 {
        return None;
    }
    let style = u32at(&b, 0);
    let mut v = vec![];
    for i in 0..u32at(&b, 4) as usize {
        let Some(e) = b.get(48 + i * 144..48 + (i + 1) * 144) else { break };
        let (start, len, num) = (u64at(e, 8), u64at(e, 16), u32at(e, 24));
        if len == 0 {
            continue;
        }
        let (kind, name) = if style == 1 {
            let nm: Vec<u16> = e[72..144].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            (fs::gpt_type(&e[32..48]), unwide(&nm))
        } else {
            if matches!(e[32], 0 | 5 | 0x0f) {
                continue;
            }
            (fs::mbr_type(e[32]), String::new())
        };
        v.push(Part { num, start, len, kind, name, ..Default::default() });
    }
    v.sort_by_key(|p| p.start);
    let s = match style {
        0 => "MBR",
        1 => "GPT",
        _ => "brak",
    };
    Some((s.into(), v))
}

pub fn disks() -> Vec<Disk> {
    unsafe {
        // bez systemowych okienek „włóż dysk do stacji”
        windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(1);
    }
    let vols = volumes();
    (0..64).filter_map(|i| disk(i, &vols)).collect()
}

fn disk(i: u32, vols: &[Vol]) -> Option<Disk> {
    let path = format!(r"\\.\PhysicalDrive{i}");
    let f = open(&path, 0, 0).ok()?;
    let geo = ioctl(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256).ok()?.0; // pusty czytnik kart => błąd
    if geo.len() < 32 {
        return None;
    }
    let mut d = Disk {
        title: format!("Dysk {i}"),
        lsec: u32at(&geo, 20).max(512),
        size: u64at(&geo, 24),
        path,
        ..Default::default()
    };
    d.psec = d.lsec;
    if d.size == 0 {
        return None;
    }
    if let Some(b) = query(&f, 0, 1024).filter(|b| b.len() >= 36) {
        let s = |o: usize| {
            let o = u32at(&b, o) as usize;
            if o == 0 || o >= b.len() {
                return String::new();
            }
            let e = b[o..].iter().position(|&c| c == 0).map_or(b.len(), |n| o + n);
            String::from_utf8_lossy(&b[o..e]).trim().to_string()
        };
        d.model = format!("{} {}", s(12), s(16)).trim().to_string();
        d.firmware = s(20);
        d.serial = s(24);
        d.removable = b[10] != 0;
        d.bus = bus_name(u32at(&b, 28)).into();
    }
    let flag = |p| query(&f, p, 12).filter(|b| b.len() > 8).map(|b| b[8] != 0);
    d.ssd = flag(StorageDeviceSeekPenaltyProperty).map(|x| !x);
    if d.bus == "NVMe" {
        d.ssd = Some(true);
    }
    d.trim = flag(StorageDeviceTrimProperty);
    if let Some(b) = query(&f, StorageAccessAlignmentProperty, 28).filter(|b| b.len() >= 24) {
        d.psec = u32at(&b, 20).clamp(d.lsec, 65536);
    }
    if let Some((s, p)) = partitions(&f) {
        d.style = s;
        d.parts = p;
    }
    let raw = open(&d.path, GENERIC_READ, FILE_FLAG_NO_BUFFERING).ok();
    let (size, lsec) = (d.size, d.lsec as u64);
    let rd = |o: u64, n: usize| raw.as_ref().and_then(|r| read_vec(r, size, lsec, o, n));
    if d.parts.is_empty() {
        // „superfloppy”: system plików wprost na nośniku
        if fs::detect(&rd).is_some() || vols.iter().any(|v| v.disk == i) {
            d.parts.push(Part { len: d.size, kind: "Cały nośnik".into(), ..Default::default() });
        }
    }
    let single = d.parts.len() == 1;
    for p in &mut d.parts {
        if let Some(v) = vols.iter().find(|v| v.disk == i && (v.part == p.num || single && v.part == 0)) {
            p.volume = Some(v.volume.clone());
            p.mount = v.mount.clone();
            p.label = v.label.clone();
            p.fs = v.fs.clone();
            p.cluster = v.cluster;
            p.free = v.free;
            p.dirty = v.dirty;
        }
        detect_into(p, &rd);
    }
    d.health = health(&f, &d.model);
    Some(d)
}

/// Uzupełnia dane o systemie plików z superbloku (Linux, macOS, BSD...), gdy Windows go nie zna.
fn detect_into(p: &mut Part, rd: &dyn Fn(u64, usize) -> Option<Vec<u8>>) {
    let start = p.start;
    if let Some(x) = fs::detect(&|o, n| rd(start + o, n)) {
        if p.fs.is_empty() || p.fs == "RAW" {
            p.fs = x.name;
            p.free = x.free;
            p.cluster = x.cluster;
            p.dirty = x.dirty;
        }
        if p.label.is_empty() {
            p.label = x.label;
        }
    }
}

/// Odczyt dowolnego zakresu z zachowaniem wyrównania wymaganego przez NO_BUFFERING.
pub fn read_vec(f: &File, size: u64, sec: u64, off: u64, n: usize) -> Option<Vec<u8>> {
    let a = off / sec * sec;
    let end = (off + n as u64).div_ceil(sec) * sec;
    if end > size {
        return None;
    }
    let mut b = Aligned::new((end - a) as usize);
    let got = f.seek_read(&mut b, a).ok()?;
    let s = (off - a) as usize;
    (got >= s + n).then(|| b[s..s + n].to_vec())
}

pub fn image(path: &str) -> std::io::Result<Disk> {
    let f = open(path, GENERIC_READ, 0)?;
    let size = f.metadata()?.len() / 512 * 512;
    let rd = |o: u64, n: usize| read_vec(&f, size, 512, o, n);
    let (style, mut parts) = fs::table(&rd, size);
    if parts.is_empty() && fs::detect(&rd).is_some() {
        parts.push(Part { len: size, kind: "Cały obraz".into(), ..Default::default() });
    }
    for p in &mut parts {
        detect_into(p, &rd);
    }
    Ok(Disk {
        title: "Obraz".into(),
        model: std::path::Path::new(path).file_name().map_or(path.into(), |n| n.to_string_lossy().into_owned()),
        path: path.into(),
        bus: "PLIK".into(),
        size,
        lsec: 512,
        psec: 512,
        style,
        parts,
        image: true,
        ..Default::default()
    })
}

pub fn temperature(path: &str) -> Option<i32> {
    temp_of(&open(path, 0, 0).ok()?)
}

fn temp_of(f: &File) -> Option<i32> {
    let b = query(f, StorageDeviceTemperatureProperty, 512).filter(|b| b.len() >= 28)?;
    let t = i16::from_le_bytes([b[26], b[27]]) as i32;
    (u16::from_le_bytes([b[12], b[13]]) > 0 && (1..150).contains(&t)).then_some(t)
}

fn health(f: &File, model: &str) -> Health {
    let mut h = nvme(f).or_else(|| ata(f, model)).unwrap_or_default();
    if h.temp.is_none() {
        h.temp = temp_of(f);
    }
    h
}

fn nvme(f: &File) -> Option<Health> {
    let mut q = vec![0u8; 8 + 40 + 512];
    let mut put = |o: usize, v: u32| q[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put(0, StorageDeviceProtocolSpecificProperty as u32);
    put(8, ProtocolTypeNvme as u32);
    put(12, NVMeDataTypeLogPage as u32);
    put(16, 2); // SMART / Health Information
    put(24, 40);
    put(28, 512);
    let b = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, q.len()).ok()?.0;
    parse_nvme(b.get(48..560)?)
}

pub fn parse_nvme(l: &[u8]) -> Option<Health> {
    let kelvin = u16::from_le_bytes([l[1], l[2]]) as i32;
    if kelvin == 0 {
        return None;
    }
    let tb = |o| format!("{:.1} TB", u64at(l, o) as f64 * 512_000.0 / 1e12).replace('.', ",");
    let mut h = Health {
        known: true,
        temp: Some(kelvin - 273),
        wear: Some(l[5]),
        cycles: Some(u64at(l, 112)),
        hours: Some(u64at(l, 128)),
        media_err: u64at(l, 160),
        critical: l[0] != 0,
        ..Default::default()
    };
    let mut r = |n: &str, v: String, lv: u8| h.rows.push((n.into(), v, lv));
    r("Ostrzeżenia krytyczne", format!("0x{:02X}", l[0]), if l[0] != 0 { 2 } else { 0 });
    r("Temperatura", format!("{} °C", kelvin - 273), (kelvin - 273 >= 70) as u8);
    r("Zapas komórek (próg)", format!("{}% ({}%)", l[3], l[4]), if l[3] < l[4] { 2 } else { 0 });
    r("Zużycie nośnika", format!("{}%", l[5]), (l[5] >= 90) as u8);
    r("Odczytano łącznie", tb(32), 0);
    r("Zapisano łącznie", tb(48), 0);
    r("Cykle zasilania", u64at(l, 112).to_string(), 0);
    r("Godziny pracy", u64at(l, 128).to_string(), 0);
    r("Nagłe zaniki zasilania", u64at(l, 144).to_string(), 0);
    r("Błędy nośnika i danych", u64at(l, 160).to_string(), (u64at(l, 160) > 0) as u8);
    r("Wpisy w dzienniku błędów", u64at(l, 176).to_string(), 0);
    Some(h)
}

fn ata(f: &File, model: &str) -> Option<Health> {
    let b = ioctl(f, IOCTL_STORAGE_PREDICT_FAILURE, &[], 516).ok()?.0;
    parse_ata(b.get(4..516)?, u32at(&b, 0) != 0, model)
}

pub fn parse_ata(v: &[u8], predict: bool, model: &str) -> Option<Health> {
    let mut h = Health { critical: predict, known: true, ..Default::default() };
    for e in v[2..362].chunks(12).filter(|e| e[0] != 0) {
        let raw = e[5..11].iter().rev().fold(0u64, |a, &x| a << 8 | x as u64);
        let raw32 = raw & 0xffff_ffff;
        let bad = (raw32 > 0) as u8;
        let (name, val, lv) = match e[0] {
            1 => ("Błędy odczytu (surowe)", raw.to_string(), 0),
            5 => {
                h.realloc = raw32;
                ("Sektory realokowane", raw32.to_string(), bad)
            }
            9 => {
                h.hours = Some(raw32);
                ("Godziny pracy", raw32.to_string(), 0)
            }
            12 => {
                h.cycles = Some(raw32);
                ("Cykle zasilania", raw32.to_string(), 0)
            }
            177 if model.to_lowercase().contains("samsung") => {
                h.wear = Some(100u8.saturating_sub(e[3]));
                ("Zużycie komórek", format!("{}% ({raw32} cykli)", 100u8.saturating_sub(e[3])), (e[3] <= 10) as u8)
            }
            231 if e[3] <= 100 => {
                h.wear = Some(100 - e[3]);
                ("Pozostała żywotność SSD", format!("{}%", e[3]), (e[3] <= 10) as u8)
            }
            187 => ("Błędy niekorygowalne", raw32.to_string(), bad),
            190 | 194 => {
                let t = e[5] as i32;
                h.temp = Some(t);
                ("Temperatura", format!("{t} °C"), (t >= 60) as u8)
            }
            196 => ("Operacje realokacji", raw32.to_string(), 0),
            197 => {
                h.pending = raw32;
                ("Sektory oczekujące", raw32.to_string(), bad)
            }
            198 => {
                h.uncorr = raw32;
                ("Sektory nienaprawialne", raw32.to_string(), bad)
            }
            199 => ("Błędy CRC (kabel SATA)", raw32.to_string(), bad),
            241 => ("Zapisy hosta (surowe)", raw.to_string(), 0),
            242 => ("Odczyty hosta (surowe)", raw.to_string(), 0),
            _ => continue,
        };
        h.rows.push((format!("{:>3} {name}", e[0]), val, lv));
    }
    if h.rows.is_empty() {
        return None;
    }
    h.rows.insert(0, ("    Prognoza awarii".into(), if predict { "TAK!" } else { "nie" }.into(), 2 * predict as u8));
    Some(h)
}

/// Dla każdego kawałka mapy zajętości wywołuje `cb(offset_na_dysku, długość, zajęte)`.
pub fn allocation(p: &Part, mut cb: impl FnMut(u64, u64, bool)) -> Option<()> {
    let f = open(p.volume.as_ref()?, GENERIC_READ, 0).ok()?;
    let cl = p.cluster as u64;
    if cl == 0 {
        return None;
    }
    // FAT/exFAT: klaster 0 nie leży na początku partycji
    let base = ioctl(&f, FSCTL_GET_RETRIEVAL_POINTER_BASE, &[], 8).ok().filter(|r| r.0.len() == 8).map_or(0, |r| u64at(&r.0, 0) * 512);
    let mut lcn = 0u64;
    loop {
        let (b, more) = ioctl(&f, FSCTL_GET_VOLUME_BITMAP, &lcn.to_le_bytes(), 16 + (1 << 20)).ok()?;
        if b.len() <= 16 {
            return None;
        }
        let first = u64at(&b, 0);
        for (i, &x) in b[16..].iter().enumerate() {
            cb(p.start + base + (first + i as u64 * 8) * cl, 8 * cl, x != 0);
        }
        lcn = first + (b.len() as u64 - 16) * 8;
        if !more {
            return Some(());
        }
    }
}

/// Nazwy plików zajmujących dany bajt woluminu (NTFS/ReFS).
pub fn files_at(p: &Part, off: u64) -> Vec<String> {
    let Some(f) = p.volume.as_ref().and_then(|v| open(v, GENERIC_READ, 0).ok()) else { return vec![] };
    if p.cluster == 0 || off < p.start {
        return vec![];
    }
    let mut q = [0u8; 24];
    q[4] = 1;
    q[16..24].copy_from_slice(&((off - p.start) / p.cluster as u64).to_le_bytes());
    let Ok((b, _)) = ioctl(&f, FSCTL_LOOKUP_STREAM_FROM_CLUSTER, &q, 65536) else { return vec![] };
    let mut v = vec![];
    if b.len() < 12 || u32at(&b, 4) == 0 {
        return v;
    }
    let mut o = u32at(&b, 0) as usize;
    while o != 0 && o + 24 < b.len() {
        let w: Vec<u16> = b[o + 24..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        v.push(format!("{}{}", p.mount, String::from_utf16_lossy(&w).trim_end_matches("::$DATA")));
        let next = u32at(&b, o) as usize;
        if next == 0 {
            break;
        }
        o += next;
    }
    v
}

/// Bufor wyrównany do 4 KiB (wymóg odczytu bez pamięci podręcznej).
pub struct Aligned(*mut u8, std::alloc::Layout);
unsafe impl Send for Aligned {}
impl Aligned {
    pub fn new(n: usize) -> Self {
        let l = std::alloc::Layout::from_size_align(n.max(1), 65536).unwrap();
        let p = unsafe { std::alloc::alloc_zeroed(l) };
        assert!(!p.is_null(), "brak pamięci");
        Aligned(p, l)
    }
}
impl std::ops::Deref for Aligned {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0, self.1.size()) }
    }
}
impl std::ops::DerefMut for Aligned {
    fn deref_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.0, self.1.size()) }
    }
}
impl Drop for Aligned {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.0, self.1) }
    }
}
