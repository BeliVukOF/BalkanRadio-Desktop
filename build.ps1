# Tests, builds and packages the app: dist\BalkanRadio-Setup-<version>.exe
$ErrorActionPreference = 'Stop'

function Find-Tool($Name, $Candidates, $Hint) {
    $cmd = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    $hit = Get-Item $Candidates -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $hit) { throw "$Name not found. $Hint" }
    $hit.FullName
}

function Invoke-Tool($Exe) {
    # Windows PowerShell 5.1 turns redirected native stderr into errors; only the exit code counts.
    $ErrorActionPreference = 'Continue'
    & $Exe @args
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path $Exe -Leaf) $($args[0]) failed with exit code $LASTEXITCODE" }
}

# Licenses of everything linked into the exe. Returns the crates that ship no license file.
function Write-Notices($Cargo, $Gcc, $Out) {
    $sysroot = Invoke-Tool "$(Split-Path $Cargo)\rustc.exe" --print sysroot
    $packages = @{}
    (Invoke-Tool $Cargo metadata --format-version 1 --locked | ConvertFrom-Json).packages | ForEach-Object { $packages["$($_.name) v$($_.version)"] = $_ }
    # cargo tree, because metadata also lists crates that only other platforms' features enable.
    $linked = Invoke-Tool $Cargo tree --locked --target x86_64-pc-windows-gnu --edges 'normal,no-proc-macro' --prefix none |
        ForEach-Object { ($_ -split ' \(')[0].Trim() } | Where-Object { $_ -and $_ -notlike 'balkan-radio v*' } | Sort-Object -Unique

    $entries = @(foreach ($p in $linked | ForEach-Object { $packages[$_] }) {
        $dir = Split-Path $p.manifest_path
        $files = @(Get-ChildItem $dir -File | Where-Object Name -match '^(un)?licen[sc]e|^copying|^notice|^copyright')
        if ($p.name -eq 'epaint_default_fonts') { $files += Get-ChildItem "$dir\fonts\*.txt" }
        @{ Title = "$($p.name) $($p.version)"; License = $p.license; Source = $p.repository; Files = $files }
    })
    $missing = $entries | Where-Object { -not $_.Files }

    $doc = "$sysroot\share\doc"
    $include = "$(Split-Path (Split-Path $Gcc))\x86_64-w64-mingw32\include"
    $entries += @{ Title = 'GCC runtime library (libgcc)'; License = 'GPL-3.0-or-later WITH GCC-exception-3.1'; Source = 'https://gcc.gnu.org'
        Files = Get-Item "$doc\COPYING.RUNTIME", "$doc\COPYING3" }
    # The toolchain has no MinGW-w64 license file, so these notices come from its own headers.
    $entries += @{ Title = 'MinGW-w64 runtime and winpthreads'; License = 'see the notices'; Source = 'https://www.mingw-w64.org'
        Files = Get-Item "$include\_mingw.h", "$include\pthread.h" }

    $numbers = @{}; $texts = @()
    $list = foreach ($e in $entries) {
        $refs = foreach ($f in $e.Files) {
            $text = [IO.File]::ReadAllText($f.FullName).Replace("`r", '').Trim()
            if ($f.Extension -eq '.h') { $text = [regex]::Match($text, '(?s)^(/\*.*?\*/\s*)+').Value }
            if (-not $numbers[$text]) { $texts += $text; $numbers[$text] = $texts.Count }
            $numbers[$text]
        }
        $where = if ($refs) { "Text: $(($refs | Select-Object -Unique) -join ', ')" } else { 'The package contains no license file; see its source.' }
        "$($e.Title)`n  License: $($e.License)`n  Source: $($e.Source)`n  $where"
    }
    $body = 0..($texts.Count - 1) | ForEach-Object { "$('=' * 80)`nText $($_ + 1)`n$('=' * 80)`n`n$($texts[$_])" }
    $intro = "Balkan Radio contains the software listed here. The numbers refer to the license texts below the list.`nThe Rust standard library is covered by RUST-LIBRARY-NOTICES.html."

    New-Item -ItemType Directory -Force $Out | Out-Null
    [IO.File]::WriteAllText("$Out\THIRD-PARTY-NOTICES.txt", ((@($intro) + $list + $body) -join "`n`n").Replace("`n", "`r`n"), [Text.Encoding]::UTF8)
    Copy-Item "$doc\rust\COPYRIGHT-library.html" "$Out\RUST-LIBRARY-NOTICES.html"
    $missing | ForEach-Object { "$($_.Title) ($($_.License), $($_.Source))" }
}

$savedPath = $env:Path
$savedFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location $PSScriptRoot
try {
    $cargo = Find-Tool 'cargo.exe' "$env:USERPROFILE\.cargo\bin\cargo.exe" 'Install Rust from https://rustup.rs (x86_64-pc-windows-gnu toolchain).'
    $gcc = Find-Tool 'gcc.exe' "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT*\mingw64\bin\gcc.exe" 'Install it with: winget install BrechtSanders.WinLibs.POSIX.UCRT'
    $iscc = Find-Tool 'ISCC.exe' "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe" 'Install Inno Setup 6 from https://jrsoftware.org/isdl.php'
    $env:Path = "$(Split-Path $cargo);$(Split-Path $gcc);$env:Path"

    $meta = Invoke-Tool $cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
    $version = ($meta.packages | Where-Object name -eq 'balkan-radio').version

    # Keeps the builder's folder names out of the published exe.
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$PSScriptRoot=app", "--remap-path-prefix=$env:USERPROFILE=home" -join [char]0x1f
    Invoke-Tool $cargo test --locked
    Invoke-Tool $cargo build --release --locked
    $notices = "$($meta.target_directory)\notices"
    $unlicensed = Write-Notices $cargo $gcc $notices
    if ($unlicensed) { Write-Host "No license file in: $($unlicensed -join '; ')" }
    Invoke-Tool $iscc /Qp "/DAppVersion=$version" "/DAppExe=$($meta.target_directory)\release\balkan-radio.exe" "/DNotices=$notices" installer\balkan-radio.iss

    $setup = Get-Item "dist\BalkanRadio-Setup-$version.exe"
    Write-Host "`n$($setup.FullName)"
    Write-Host ('Size:   {0:N1} MB' -f ($setup.Length / 1MB))
    Write-Host "SHA256: $((Get-FileHash $setup -Algorithm SHA256).Hash)"
} catch {
    Write-Host "BUILD FAILED: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
} finally {
    Pop-Location
    $env:Path = $savedPath
    $env:CARGO_ENCODED_RUSTFLAGS = $savedFlags
}
