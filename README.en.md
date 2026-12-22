[Polski](README.md) | **English**

# ScanDisk 2k

An HDD and SSD surface scanner for Windows 10/11, styled after ScanDisk from MS-DOS. It checks every sector and writes nothing to the disk being scanned. The interface is in Polish.

[**Download the latest version**](https://github.com/askowron/ScanDisk2k/releases/latest/download/scandisk2k-win-x64.zip) | [Website](https://askowron.github.io/ScanDisk2k/en/) | [Changelog](CHANGELOG.md)

![Surface scan: disk map with damaged sectors](docs/img/skan.png)

## What it does

- **Surface scan** in full (every sector), used (skips free space) or quick mode (8000 samples, can miss isolated errors).
- **Any file system**: it reads sectors below it, so it works with NTFS, ReFS, FAT, ext, Btrfs, XFS, ZFS, APFS and BitLocker.
- **S.M.A.R.T.** with a 0-100 health index (the program's own heuristic, not a manufacturer's figure).
- **Tests** (about 30 s, read-only): sequential reads in three zones, random 4K at queue depth 1 and 32, head movement (HDD), stability under load, consistency of data read twice.
- **Plain-text report** in `Documents`, listing bad sectors and the files on them.

| Speed profile (night theme) | Scan result |
|---|---|
| ![Speed profile and response times](docs/img/profil-noc.png) | ![Scan result](docs/img/wynik.png) |
| **S.M.A.R.T. health** | **Tests** |
| ![Disk health](docs/img/smart.png) | ![Performance and stability tests](docs/img/testy.png) |

Screenshots show the made-up disk from `--demo` mode.

> The program does not repair disks. If it finds errors, back up your data first, then use a tool such as `chkdsk X: /r` (NTFS) or `fsck` (Linux), or replace the disk.

## Running

Unpack the zip and run `scandisk2k.exe`. The exe is not signed, so SmartScreen may show a warning; every release lists its SHA-256 checksum.

| Command | What it does |
|---|---|
| `scandisk2k.exe` | physical disks (scanning needs administrator rights, the program asks for them) |
| `scandisk2k.exe --image file.img` | scans a raw disk image |
| `scandisk2k.exe --demo` | a made-up disk with errors |

Keys: arrows, Enter, Esc and the highlighted letters. `+` and `-` change the text size and, with it, the map resolution. `K` switches between the classic and night themes.

## Building

    cargo build --release      ->  target\release\scandisk2k.exe
    cargo test                 ->  tests; screenshots go to target\shots

To publish a release, add a `## X.Y.Z` section to `CHANGELOG.md` and run `scripts\release.ps1` (`-DryRun` builds the package without publishing).

## Licence

[MIT](LICENSE) © 2026 Adam Skowroński. The font is an IBM VGA 8x16 dump from the neovision-core package (MIT). Component licences: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

ScanDisk 2k is not a Microsoft product.
