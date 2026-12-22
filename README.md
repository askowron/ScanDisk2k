**Polski** | [English](README.en.md)

# ScanDisk 2k

Skaner powierzchni dysków HDD i SSD dla Windows 10/11 w stylu ScanDiska z MS-DOS. Sprawdza każdy sektor i niczego nie zapisuje na badanym dysku.

[**Pobierz najnowszą wersję**](https://github.com/askowron/ScanDisk2k/releases/latest/download/scandisk2k-win-x64.zip) | [Strona programu](https://askowron.github.io/ScanDisk2k/) | [Zmiany](CHANGELOG.md)

![Skan powierzchni: mapa dysku z uszkodzonymi sektorami](docs/img/skan.png)

## Co potrafi

- **Skan powierzchni** w trybie pełnym (każdy sektor), zajętym (bez wolnego miejsca) lub szybkim (8000 próbek, może przeoczyć pojedyncze błędy).
- **Dowolny system plików**: czyta sektory poniżej niego, więc działa z NTFS, ReFS, FAT, ext, Btrfs, XFS, ZFS, APFS, BitLockerem.
- **S.M.A.R.T.** z indeksem kondycji 0-100 (własna heurystyka programu, nie wynik producenta).
- **Testy** (ok. 30 s, tylko odczyt): odczyt ciągły w trzech strefach, losowy 4K z kolejką 1 i 32, ruch głowicy (HDD), stabilność pod obciążeniem, spójność danych czytanych dwukrotnie.
- **Raport** tekstowy w `Dokumentach`, z listą złych sektorów i leżących na nich plików.

| Profil prędkości (motyw nocny) | Wynik skanu |
|---|---|
| ![Profil prędkości i czasy odpowiedzi](docs/img/profil-noc.png) | ![Wynik skanowania](docs/img/wynik.png) |
| **Kondycja S.M.A.R.T.** | **Testy** |
| ![Kondycja dysku](docs/img/smart.png) | ![Testy wydajności i stabilności](docs/img/testy.png) |

Zrzuty pokazują dysk z trybu `--demo`.

> Program nie naprawia dysku. Jeśli znajdzie błędy, najpierw zrób kopię danych, potem użyj np. `chkdsk X: /r` (NTFS) lub `fsck` (Linux) albo wymień dysk.

## Uruchamianie

Rozpakuj zip i uruchom `scandisk2k.exe`. Exe nie jest podpisany, więc SmartScreen może pokazać ostrzeżenie; sumę SHA-256 znajdziesz przy każdym wydaniu.

| Polecenie | Działanie |
|---|---|
| `scandisk2k.exe` | dyski fizyczne (skan wymaga administratora, program sam o to zapyta) |
| `scandisk2k.exe --image plik.img` | skan surowego obrazu dysku |
| `scandisk2k.exe --demo` | zmyślony dysk z błędami |

Klawisze: strzałki, Enter, Esc i podświetlone litery. `+` i `-` zmieniają wielkość tekstu, a z nią dokładność mapy. `K` przełącza motyw klasyczny i nocny (wybór zapisuje się w `%APPDATA%\ScanDisk2k.cfg`).

## Budowanie

    cargo build --release      ->  target\release\scandisk2k.exe
    cargo test                 ->  testy; zrzuty ekranów w target\shots

Kod: `win.rs` (dyski, S.M.A.R.T.), `fs.rs` (partycje, systemy plików), `scan.rs` (skan), `bench.rs` (testy), `gfx.rs` (ekran tekstowy), `ui.rs` (logika), `draw.rs` (wygląd). Strona programu jest w `docs`.

Nowe wydanie: dopisz sekcję `## X.Y.Z` w `CHANGELOG.md` i uruchom `scripts\release.ps1` (`-Bump minor`, `-Version 1.0.0`, `-DryRun` dla próby bez publikacji).

## Licencja

[MIT](LICENSE) © 2026 Adam Skowroński. Font to zrzut IBM VGA 8x16 z pakietu neovision-core (MIT), polskie znaki dorysowane w `gfx.rs`. Licencje składników: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

ScanDisk 2k nie jest produktem firmy Microsoft.
