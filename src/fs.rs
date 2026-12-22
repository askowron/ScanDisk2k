//! Rozpoznawanie tablic partycji i systemów plików po sygnaturach na nośniku.
use crate::win::Part;

pub type Rd<'a> = dyn Fn(u64, usize) -> Option<Vec<u8>> + 'a;

#[derive(Default, Debug)]
pub struct FsInfo {
    pub name: String,
    pub label: String,
    pub free: Option<u64>,
    pub cluster: u32,
    pub dirty: Option<bool>,
}

fn le16(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u64
}
fn le32(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64
}
fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn be32(b: &[u8], o: usize) -> u64 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as u64
}
fn be64(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}
fn text(b: &[u8]) -> String {
    let e = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..e]).trim().to_string()
}

pub fn detect(rd: &Rd) -> Option<FsInfo> {
    // małe partycje: czytamy tyle, ile się da
    let mut b = rd(0, 256 << 10).or_else(|| rd(0, 72 << 10)).or_else(|| rd(0, 4096))?;
    b.resize(256 << 10, 0);
    let mk = |n: &str| Some(FsInfo { name: n.into(), ..Default::default() });
    let at = |o: usize, s: &[u8]| &b[o..o + s.len()] == s;

    if at(3, b"NTFS    ") {
        return Some(FsInfo { name: "NTFS".into(), cluster: ntfs_cluster(&b), ..Default::default() });
    }
    if at(3, b"ReFS") {
        return mk("ReFS");
    }
    if at(3, b"EXFAT   ") {
        let cluster = 1u32.checked_shl(b[108] as u32 + b[109] as u32).unwrap_or(0);
        return Some(FsInfo { name: "exFAT".into(), cluster, dirty: Some(le16(&b, 106) & 2 != 0), ..Default::default() });
    }
    if at(3, b"-FVE-FS-") {
        return mk("BitLocker");
    }
    if at(0, b"LUKS\xba\xbe") {
        return mk(if b[7] == 2 { "LUKS2" } else { "LUKS1" });
    }
    if at(0, b"XFSB") {
        let bs = be32(&b, 4);
        return Some(FsInfo {
            name: "XFS".into(),
            label: text(&b[108..120]),
            free: be64(&b, 144).checked_mul(bs),
            cluster: bs as u32,
            dirty: None,
        });
    }
    if at(32, b"NXSB") {
        return Some(FsInfo { name: "APFS".into(), cluster: le32(&b, 36) as u32, ..Default::default() });
    }
    if at(1024, b"H+") || at(1024, b"HX") {
        let bs = be32(&b, 1024 + 40);
        return Some(FsInfo {
            name: if b[1025] == b'X' { "HFSX" } else { "HFS+" }.into(),
            free: Some(be32(&b, 1024 + 48) * bs),
            cluster: bs as u32,
            // bit 8 atrybutów = poprawnie odmontowany
            dirty: Some(be32(&b, 1024 + 4) & 0x100 == 0),
            ..Default::default()
        });
    }
    if at(1024 + 56, &[0x53, 0xEF]) {
        let s = &b[1024..2048];
        let bs = 1024u64.checked_shl(le32(s, 24) as u32).unwrap_or(0);
        let (compat, incompat) = (le32(s, 92), le32(s, 96));
        let hi = if incompat & 0x80 != 0 { le32(s, 0x158) << 32 } else { 0 };
        let name = if incompat & 0x2C0 != 0 { "ext4" } else if compat & 4 != 0 { "ext3" } else { "ext2" };
        return Some(FsInfo {
            name: name.into(),
            label: text(&s[120..136]),
            free: (hi | le32(s, 12)).checked_mul(bs),
            cluster: bs as u32,
            dirty: Some(le16(s, 58) & 1 == 0 || le16(s, 58) & 2 != 0),
        });
    }
    if at(65536 + 64, b"_BHRfS_M") {
        let s = &b[65536..];
        return Some(FsInfo {
            name: "Btrfs".into(),
            label: text(&s[299..299 + 256]),
            free: le64(s, 112).checked_sub(le64(s, 120)),
            cluster: le32(s, 144) as u32,
            dirty: None,
        });
    }
    if at(1024, &[0x10, 0x20, 0xF5, 0xF2]) {
        return mk("F2FS");
    }
    if at(4096 + 24, &[0xc6, 0x85, 0x73, 0xf6]) {
        return mk("bcachefs");
    }
    if at(4096, &[0xfc, 0x4e, 0x2b, 0xa9]) {
        return mk("Linux RAID");
    }
    if (0..4).any(|i| at(i * 512, b"LABELONE")) {
        return mk("LVM2");
    }
    if at(4086, b"SWAPSPACE2") {
        return mk("Linux swap");
    }
    if at(32768, b"JFS1") {
        return mk("JFS");
    }
    if at(65536 + 52, b"ReIsEr") {
        return mk("ReiserFS");
    }
    if (0..128).any(|i| matches!(le64(&b, (128 << 10) + i * 1024), 0x00bab10c | 0x0cb1ba0000000000)) {
        return mk("ZFS");
    }
    if (16..32).any(|i| at(i * 2048 + 1, b"NSR0")) {
        return mk("UDF");
    }
    if at(32769, b"CD001") {
        return mk("ISO 9660");
    }
    // FAT na końcu: ma najsłabszą sygnaturę
    if b[510] == 0x55 && b[511] == 0xAA {
        let cl = (le16(&b, 11) * b[13] as u64) as u32;
        let ok = le16(&b, 11).is_power_of_two() && le16(&b, 11) >= 512 && b[13].is_power_of_two();
        if ok && at(82, b"FAT32") {
            return Some(FsInfo { name: "FAT32".into(), label: fat_label(&b[71..82]), cluster: cl, ..Default::default() });
        }
        if ok && at(54, b"FAT") {
            return Some(FsInfo { name: text(&b[54..62]), label: fat_label(&b[43..54]), cluster: cl, ..Default::default() });
        }
    }
    None
}

fn fat_label(b: &[u8]) -> String {
    let s = text(b);
    if s == "NO NAME" { String::new() } else { s }
}

fn ntfs_cluster(b: &[u8]) -> u32 {
    let spc = b[13] as u32;
    let spc = if spc > 128 { 1u32 << (256 - spc).min(20) } else { spc };
    le16(b, 11) as u32 * spc
}

pub fn gpt_type(g: &[u8]) -> String {
    match (le32(g, 0), le16(g, 4)) {
        (0xC12A7328, _) => "System EFI",
        (0xE3C9E316, _) => "Zarezerwowana MS",
        (0xEBD0A0A2, _) => "Dane podstawowe",
        (0xDE94BBA4, _) => "Odzyskiwanie",
        (0x5808C8AA, _) | (0xAF9B60A0, _) => "Dysk dynamiczny",
        (0xE75CAF8F, _) => "Miejsca do magaz.",
        (0x0FC63DAF, _) => "Linux",
        (0x4F68BCE3, _) | (0x44479540, _) => "Linux root",
        (0x933AC7E1, _) => "Linux home",
        (0x0657FD6D, _) => "Linux swap",
        (0xE6D6D379, _) => "Linux LVM",
        (0xA19D880F, _) => "Linux RAID",
        (0xCA7D7CCB, _) => "Linux LUKS",
        (0x7C3457EF, _) => "Apple APFS",
        (0x48465300, _) => "Apple HFS+",
        (0x516E7CBA, _) | (0x6A898CC3, _) => "ZFS",
        (0x21686148, _) => "BIOS boot",
        _ => "Inna",
    }
    .into()
}

pub fn mbr_type(t: u8) -> String {
    match t {
        0x01 => "FAT12",
        0x04 | 0x06 | 0x0e => "FAT16",
        0x07 => "NTFS/exFAT",
        0x0b | 0x0c => "FAT32",
        0x27 => "Odzyskiwanie",
        0x42 => "Dysk dynamiczny",
        0x82 => "Linux swap",
        0x83 => "Linux",
        0x8e => "Linux LVM",
        0xaf => "Apple HFS+",
        0xee => "Ochronna GPT",
        0xef => "System EFI",
        0xfd => "Linux RAID",
        _ => return format!("Typ 0x{t:02X}"),
    }
    .into()
}

pub fn crc32(b: &[u8]) -> u32 {
    !b.iter().fold(!0u32, |mut c, &x| {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xEDB88320 } else { c >> 1 };
        }
        c
    })
}

struct Gpt {
    entries: Vec<u8>,
    esize: usize,
    alt: u64,
}

fn gpt(rd: &Rd, lba: u64, sec: u64) -> Result<Gpt, &'static str> {
    let mut h = rd(lba.checked_mul(sec).ok_or("zły adres")?, 512).ok_or("błąd odczytu")?;
    if &h[..8] != b"EFI PART" {
        return Err("brak nagłówka");
    }
    let (hs, crc) = (le32(&h, 12) as usize, le32(&h, 16) as u32);
    h[16..20].fill(0);
    if !(92..=512).contains(&hs) || crc32(&h[..hs]) != crc {
        return Err("zła suma CRC nagłówka");
    }
    let (n, es) = (le32(&h, 80) as usize, le32(&h, 84) as usize);
    if n > 1024 || !(128..=4096).contains(&es) {
        return Err("zły opis tablicy");
    }
    let e = rd(le64(&h, 72).saturating_mul(sec), n * es).ok_or("błąd odczytu tablicy")?;
    if crc32(&e) != le32(&h, 88) as u32 {
        return Err("zła suma CRC tablicy");
    }
    Ok(Gpt { entries: e, esize: es, alt: le64(&h, 32) })
}

/// Odczyt tablicy partycji z obrazu dysku.
pub fn table(rd: &Rd, size: u64) -> (String, Vec<Part>) {
    if let Ok(g) = gpt(rd, 1, 512) {
        let v = g.entries.chunks(g.esize).enumerate().filter(|(_, e)| e[..16].iter().any(|&x| x != 0));
        let v = v.filter_map(|(i, e)| {
            let nm: Vec<u16> = e[56..128].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            let (s, l) = (le64(e, 32), le64(e, 40));
            let ok = s <= l && l < size / 512;
            ok.then(|| Part {
                num: i as u32 + 1,
                start: s * 512,
                len: (l - s + 1) * 512,
                kind: gpt_type(&e[..16]),
                name: String::from_utf16_lossy(&nm),
                ..Default::default()
            })
        });
        return ("GPT".into(), v.collect());
    }
    let mut v = vec![];
    if let Some(b) = rd(0, 512).filter(|b| b[510] == 0x55 && b[511] == 0xAA) {
        for (i, e) in b[446..510].chunks(16).enumerate() {
            let (s, n) = (le32(e, 8) * 512, le32(e, 12) * 512);
            // sektor startowy FAT/NTFS też kończy się na 55AA – odrzucamy bezsensowne wpisy
            if !matches!(e[0], 0 | 0x80) || s + n > size {
                return ("brak".into(), vec![]);
            }
            if n > 0 && s > 0 && !matches!(e[4], 0 | 5 | 0x0f) {
                v.push(Part { num: i as u32 + 1, start: s, len: n, kind: mbr_type(e[4]), ..Default::default() });
            }
        }
    }
    (if v.is_empty() { "brak" } else { "MBR" }.into(), v)
}

/// Kontrola spójności tablicy partycji: (opis, poziom).
pub fn check_table(rd: &Rd, style: &str, size: u64, sec: u64) -> (String, u8) {
    match style {
        "GPT" => match (gpt(rd, 1, sec), gpt(rd, size / sec - 1, sec)) {
            (Ok(a), Ok(b)) if a.entries == b.entries => ("GPT: obie kopie zgodne, CRC poprawne".into(), 0),
            (Ok(a), Ok(_)) if a.alt == size / sec - 1 => ("GPT: kopie różnią się od siebie".into(), 1),
            (Ok(_), _) => ("GPT: kopia zapasowa uszkodzona lub przesunięta".into(), 1),
            (Err(e), Ok(_)) => (format!("GPT: główna uszkodzona ({e}), kopia dobra"), 2),
            (Err(e), Err(_)) => (format!("GPT: obie kopie uszkodzone ({e})"), 2),
        },
        "MBR" => match rd(0, 512) {
            Some(b) if b[510] == 0x55 && b[511] == 0xAA => ("MBR: sygnatura poprawna".into(), 0),
            Some(_) => ("MBR: brak sygnatury 55AA".into(), 2),
            None => ("MBR: błąd odczytu sektora 0".into(), 2),
        },
        _ => ("Nośnik bez tablicy partycji".into(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn det(b: Vec<u8>) -> Option<FsInfo> {
        detect(&move |o, n| b.get(o as usize..o as usize + n).map(|s| s.to_vec()))
    }

    #[test]
    fn signatures() {
        for (o, sig, name) in [
            (3usize, &b"NTFS    "[..], "NTFS"),
            (3, b"ReFS\0\0", "ReFS"),
            (3, b"EXFAT   ", "exFAT"),
            (3, b"-FVE-FS-", "BitLocker"),
            (0, b"XFSB", "XFS"),
            (32, b"NXSB", "APFS"),
            (1024, b"H+", "HFS+"),
            (65600, b"_BHRfS_M", "Btrfs"),
            (1024, &[0x10, 0x20, 0xF5, 0xF2], "F2FS"),
            (4086, b"SWAPSPACE2", "Linux swap"),
            (128 << 10, &[0x0c, 0xb1, 0xba, 0, 0, 0, 0, 0], "ZFS"),
            (32769, b"CD001", "ISO 9660"),
        ] {
            let mut b = vec![0u8; 256 << 10];
            b[o..o + sig.len()].copy_from_slice(sig);
            assert_eq!(det(b).expect(name).name, name);
        }
        assert!(det(vec![0; 256 << 10]).is_none());
        assert!(det(vec![0xff; 256 << 10]).is_none());
    }

    #[test]
    fn ext4_fields() {
        let mut b = vec![0u8; 256 << 10];
        let s = &mut b[1024..];
        s[56..58].copy_from_slice(&[0x53, 0xEF]);
        s[24] = 2;
        s[12..16].copy_from_slice(&1000u32.to_le_bytes());
        s[96] = 0x40;
        s[58] = 1;
        s[120..124].copy_from_slice(b"root");
        let x = det(b).unwrap();
        assert_eq!((x.name.as_str(), x.label.as_str(), x.free, x.cluster, x.dirty), ("ext4", "root", Some(4096000), 4096, Some(false)));
    }

    #[test]
    fn crc() {
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }
}
