<#
.SYNOPSIS
  Wydaje nową wersję ScanDisk 2k na GitHubie.

.DESCRIPTION
  Podbija wersję w Cargo.toml, uruchamia testy, buduje exe, pakuje zip z licencjami
  i sumą SHA-256, tworzy commit i tag, wypycha je i publikuje wydanie.
  Opis wydania pochodzi z sekcji "## X.Y.Z" w CHANGELOG.md: dopisz ją przed uruchomieniem.
  Plik CHANGELOG.md może być niezacommitowany, reszta drzewa musi być czysta.

.EXAMPLE
  .\scripts\release.ps1                 # 0.1.1 -> 0.1.2
  .\scripts\release.ps1 -Bump minor     # 0.1.1 -> 0.2.0
  .\scripts\release.ps1 -DryRun         # tylko testy i paczka w target\dist
#>
param(
    [ValidateSet('patch', 'minor', 'major')][string]$Bump = 'patch',
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$utf8 = New-Object Text.UTF8Encoding $false
$root = (Get-Location).Path

function Invoke-Native([string]$Exe, [string[]]$Arguments) {
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Błąd ($LASTEXITCODE): $Exe $Arguments" }
}

# --- wersja i opis ---
$cargo = [IO.File]::ReadAllText("$root\Cargo.toml", $utf8)
$lock = [IO.File]::ReadAllText("$root\Cargo.lock", $utf8)
$current = [regex]::Match($cargo, '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $current) { throw 'Nie znaleziono wersji w Cargo.toml.' }
if (-not $Version) {
    $a, $b, $c = $current.Split('.') | ForEach-Object { [int]$_ }
    $Version = switch ($Bump) {
        'major' { "$($a + 1).0.0" }
        'minor' { "$a.$($b + 1).0" }
        'patch' { "$a.$b.$($c + 1)" }
    }
}
$tag = "v$Version"
Write-Host "ScanDisk 2k $current -> $Version"

$log = [IO.File]::ReadAllText("$root\CHANGELOG.md", $utf8)
$notes = [regex]::Match($log, "(?ms)^## $([regex]::Escape($Version))[ \t]*\r?\n(.*?)(?=^## |\z)").Groups[1].Value.Trim()
if (-not $notes) { throw "Brak sekcji '## $Version' w CHANGELOG.md." }

if (-not $DryRun) {
    if ((git branch --show-current) -ne 'main') { throw 'Wydania robimy z gałęzi main.' }
    if (git status --porcelain | Where-Object { $_ -notmatch 'CHANGELOG\.md$' }) { throw 'Są niezacommitowane zmiany.' }
    Invoke-Native git @('fetch', '--quiet', '--tags', 'origin')
    if ([int](git rev-list --count HEAD..origin/main)) { throw 'origin/main ma nowsze commity: najpierw git pull.' }
    if (git tag --list $tag) { throw "Tag $tag już istnieje." }
    Invoke-Native gh @('auth', 'status')
}

# --- budowanie ---
$done = $false
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    [IO.File]::WriteAllText("$root\Cargo.toml", ([regex]'(?m)^version = "[^"]+"').Replace($cargo, "version = `"$Version`"", 1), $utf8)
    # biblioteka C w środku exe (bez VCRUNTIME140.dll) i bez ścieżek z tego komputera
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        '-Ctarget-feature=+crt-static'
        "--remap-path-prefix=$env:USERPROFILE=~"
        "--remap-path-prefix=$root=."
    ) -join [char]0x1f
    Invoke-Native cargo @('update', '--offline', '--package', 'scandisk2k')
    Invoke-Native cargo @('test', '--release', '--locked')
    Invoke-Native cargo @('build', '--release', '--locked')

    $exe = "$root\target\release\scandisk2k.exe"
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
    if ($text -match '(?i)vcruntime\d+\.dll') { throw 'Exe wymaga bibliotek Visual C++.' }
    if ($text.Contains($env:USERPROFILE)) { throw 'Exe zawiera ścieżkę profilu użytkownika.' }
    if (-not (Get-Item $exe).VersionInfo.FileVersion.StartsWith($Version)) { throw 'Zła wersja w exe.' }

    # --- paczka ---
    $dist = "$root\target\dist"
    if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
    New-Item -ItemType Directory $dist | Out-Null
    # stała nazwa, żeby działał link releases/latest/download
    $zip = "$dist\scandisk2k-win-x64.zip"
    Compress-Archive -Path $exe, LICENSE, THIRD-PARTY-LICENSES.txt -DestinationPath $zip
    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText("$zip.sha256", "$hash  scandisk2k-win-x64.zip`n", $utf8)
    [IO.File]::WriteAllText("$dist\notes.md", "$notes`n`nSHA-256: ``$hash```n", $utf8)

    if ($DryRun) {
        Write-Host "Próba udana, paczka: $zip"
        return
    }

    # --- publikacja ---
    Invoke-Native git @('add', 'Cargo.toml', 'Cargo.lock', 'CHANGELOG.md')
    Invoke-Native git @('commit', '-m', "Wydanie $Version")
    $done = $true
    Invoke-Native git @('tag', '-a', $tag, '-m', "ScanDisk 2k $Version")
    Invoke-Native git @('push', '--atomic', 'origin', 'main', $tag)
    Invoke-Native gh @('release', 'create', $tag, $zip, "$zip.sha256", '--verify-tag', '--title', "ScanDisk 2k $Version", '--notes-file', "$dist\notes.md")
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
    if (-not $done) {
        # próba lub błąd przed commitem: wersja wraca do poprzedniej
        [IO.File]::WriteAllText("$root\Cargo.toml", $cargo, $utf8)
        [IO.File]::WriteAllText("$root\Cargo.lock", $lock, $utf8)
    }
}
