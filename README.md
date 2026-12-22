# ScanDisk 2k

Skaner powierzchni dysków HDD/SSD dla Windows 10/11 w stylu ScanDiska z MS-DOS. Rust, bez instalacji.

    cargo build --release      ->  target\release\scandisk2k.exe
    cargo test                 ->  testy; zrzuty ekranów w target\shots

| Uruchomienie | Działanie |
|---|---|
| `scandisk2k.exe` | dyski fizyczne (skan wymaga administratora, program sam o to zapyta) |
| `scandisk2k.exe --image plik.img` | skan surowego obrazu dysku |
| `scandisk2k.exe --demo` | zmyślony dysk z błędami |

Program tylko czyta: nie naprawia i nie zapisuje niczego na badanym dysku. Raport trafia do `Dokumenty`.

Mapa pokazuje stan każdego fragmentu dysku, ekran „Więcej" profil prędkości i rozkład czasów odpowiedzi, a ekran „SMART" indeks kondycji (własna heurystyka programu, 0-100).

**Testy** (ok. 30 s, tylko odczyt): odczyt ciągły w trzech strefach, losowy 4K z kolejką 1 i 32, ruch głowicy (HDD), stabilność pod obciążeniem, spójność danych czytanych dwukrotnie.

Klawisze `+` i `-` zmieniają wielkość tekstu, a z nią dokładność mapy.

Klawisz `K` przełącza motyw: klasyczny (niebiesko-szary ScanDisk) lub nocny (czarne tło, w stylu btop). Wybór jest zapisywany w `%APPDATA%\ScanDisk2k.cfg`.

Kod: `win.rs` (dyski, S.M.A.R.T.), `fs.rs` (partycje, systemy plików), `scan.rs` (skan), `bench.rs` (testy), `gfx.rs` (ekran tekstowy), `ui.rs` (logika), `draw.rs` (wygląd).
Font: zrzut IBM VGA 8x16 z pakietu neovision-core (MIT, `assets/VGA-FONT-LICENCE.txt`), polskie znaki dorysowane w `gfx.rs`.
