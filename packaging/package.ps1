<#
.SYNOPSIS
  Builds Lumacut and packages it with a bundled FFmpeg (BtbN "gpl-shared" build)
  into a Windows installer and a portable zip.

.DESCRIPTION
  1. cargo build --release
  2. downloads the FFmpeg shared build (cached) and verifies its SHA-256
  3. stages  Lumacut\{lumacut,lumacut-mcp}.exe + ffmpeg\bin\{ffmpeg,ffprobe,*.dll} + licenses
  4. writes  dist\Lumacut-<ver>-win64-portable.zip
  5. compiles dist\Lumacut-<ver>-win64-setup.exe with Inno Setup 6 (ISCC.exe)
  6. writes  dist\Lumacut-<ver>.mcpb (Claude Desktop extension for the MCP server)

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File packaging\package.ps1
.EXAMPLE
  packaging\package.ps1 -SkipBuild -RefreshFfmpeg
#>
[CmdletBinding()]
param(
    # Asset name (without .zip) from https://github.com/BtbN/FFmpeg-Builds/releases/tag/latest
    [string]$FfmpegBuild = "ffmpeg-n9.1-latest-win64-gpl-shared-9.1",
    [string]$FfmpegReleaseUrl = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest",
    [switch]$SkipBuild,
    [switch]$RefreshFfmpeg,
    [switch]$NoInstaller,
    [switch]$NoZip,
    [switch]$NoMcpb
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"   # Invoke-WebRequest is very slow with the progress bar
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Root = Split-Path -Parent $PSScriptRoot
$Work = Join-Path $Root "target\packaging"
$Download = Join-Path $Work "download"
$Extract = Join-Path $Work "extract"
$Stage = Join-Path $Work "stage\Lumacut"
$Dist = Join-Path $Root "dist"

function Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
function Invoke-Checked([string]$exe, [string[]]$arguments) {
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "$exe failed with exit code $LASTEXITCODE" }
}

# Version from the workspace Cargo.toml.
$cargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "No version in Cargo.toml" }
$Version = $Matches[1]
Step "Lumacut $Version"

# 1. Build -------------------------------------------------------------------
if (-not $SkipBuild) {
    Step "Building release binary"
    Push-Location $Root
    try {
        Invoke-Checked "cargo" @("build", "--release", "-p", "lumacut-app", "-p", "lumacut-mcp")
        Invoke-Checked "cargo" @("build", "--release", "-p", "lumacut-app", "--example", "icon_png")
    } finally { Pop-Location }
}
$Exe = Join-Path $Root "target\release\lumacut.exe"
$McpExe = Join-Path $Root "target\release\lumacut-mcp.exe"
$IconPngTool = Join-Path $Root "target\release\examples\icon_png.exe"
foreach ($f in $Exe, $McpExe) { if (-not (Test-Path $f)) { throw "Missing $f (build first or drop -SkipBuild)" } }
$Icon = Get-ChildItem (Join-Path $Root "target\release\build") -Recurse -Filter lumacut.ico -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1

# 2. FFmpeg -------------------------------------------------------------------
New-Item -ItemType Directory -Force $Download | Out-Null
$Zip = Join-Path $Download "$FfmpegBuild.zip"
$Sums = Join-Path $Download "checksums.sha256"
if ($RefreshFfmpeg -or -not (Test-Path $Zip) -or -not (Test-Path $Sums)) {
    Step "Downloading $FfmpegBuild.zip"
    Invoke-WebRequest "$FfmpegReleaseUrl/checksums.sha256" -OutFile $Sums -UseBasicParsing
    Invoke-WebRequest "$FfmpegReleaseUrl/$FfmpegBuild.zip" -OutFile $Zip -UseBasicParsing
}
Step "Verifying SHA-256"
$line = Select-String -Path $Sums -Pattern ([regex]::Escape("$FfmpegBuild.zip")) | Select-Object -First 1
if (-not $line) { throw "$FfmpegBuild.zip is not listed in checksums.sha256" }
$expected = ($line.Line -split '\s+')[0].ToLower()
$actual = (Get-FileHash $Zip -Algorithm SHA256).Hash.ToLower()
if ($expected -ne $actual) {
    throw "Checksum mismatch for $FfmpegBuild.zip (expected $expected, got $actual). Re-run with -RefreshFfmpeg."
}

$FfDir = Join-Path $Extract $FfmpegBuild
if ($RefreshFfmpeg -or -not (Test-Path (Join-Path $FfDir "bin\ffmpeg.exe"))) {
    Step "Extracting"
    if (Test-Path $Extract) { Remove-Item $Extract -Recurse -Force }
    Expand-Archive $Zip -DestinationPath $Extract -Force
}

# 3. Stage --------------------------------------------------------------------
Step "Staging $Stage"
if (Test-Path $Stage) { Remove-Item $Stage -Recurse -Force }
$StageBin = Join-Path $Stage "ffmpeg\bin"
$StageLic = Join-Path $Stage "licenses"
New-Item -ItemType Directory -Force $StageBin, $StageLic | Out-Null
Copy-Item $Exe, $McpExe $Stage
# ffplay is not used by Lumacut.
Copy-Item (Join-Path $FfDir "bin\ffmpeg.exe"), (Join-Path $FfDir "bin\ffprobe.exe") $StageBin
Copy-Item (Join-Path $FfDir "bin\*.dll") $StageBin
Copy-Item (Join-Path $FfDir "LICENSE.txt") (Join-Path $StageLic "FFmpeg-LICENSE.txt")
Copy-Item (Join-Path $Root "LICENSE") (Join-Path $StageLic "Lumacut-LICENSE.txt")

# Smoke test the staged FFmpeg (catches a missing DLL) and record its exact version.
$ffOut = @(& (Join-Path $StageBin "ffmpeg.exe") -hide_banner -version)   # read all output: a cut pipe kills ffmpeg
if ($LASTEXITCODE -ne 0 -or $ffOut.Count -eq 0) { throw "Staged ffmpeg.exe does not run" }
$ffVersion = $ffOut[0]
& (Join-Path $StageBin "ffprobe.exe") -hide_banner -version | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Staged ffprobe.exe does not run" }
$commit = if ($ffVersion -match '-g([0-9a-f]{7,40})') { $Matches[1] } else { "" }
$source = if ($commit) { "https://git.ffmpeg.org/gitweb/ffmpeg.git/commit/$commit" } else { "https://ffmpeg.org/download.html#get-sources" }

@"
Lumacut $Version - third-party software
======================================

FFmpeg
------
Lumacut runs FFmpeg as separate programs (ffmpeg\bin\ffmpeg.exe and
ffprobe.exe); it does not link against FFmpeg's libraries.

  Version : $ffVersion
  Build   : $FfmpegBuild (https://github.com/BtbN/FFmpeg-Builds)
  License : GNU General Public License v3 or later; see licenses\FFmpeg-LICENSE.txt.
            This build includes GPL components such as x264 and x265.
  Source  : $source
            Build scripts for this exact binary: https://github.com/BtbN/FFmpeg-Builds

FFmpeg is a trademark of Fabrice Bellard, originator of the FFmpeg project.
"@ | Set-Content (Join-Path $Stage "THIRD-PARTY-NOTICES.txt") -Encoding UTF8

$size = (Get-ChildItem $Stage -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
Step ("Staged {0:N0} MB" -f $size)

New-Item -ItemType Directory -Force $Dist | Out-Null

# 4. Portable zip -------------------------------------------------------------
if (-not $NoZip) {
    $PortableZip = Join-Path $Dist "Lumacut-$Version-win64-portable.zip"
    Step "Writing $PortableZip"
    if (Test-Path $PortableZip) { Remove-Item $PortableZip -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($Stage, $PortableZip, [IO.Compression.CompressionLevel]::Optimal, $true)
}

# 5. Installer ----------------------------------------------------------------
if (-not $NoInstaller) {
    $iscc = @(
        (Get-Command iscc.exe -ErrorAction SilentlyContinue | ForEach-Object Source),
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $iscc) { throw "Inno Setup 6 not found. Install it with: winget install JRSoftware.InnoSetup" }
    Step "Compiling installer with $iscc"
    $isccArgs = @("/Q", "/DAppVersion=$Version", "/DStageDir=$Stage", "/DOutputDir=$Dist")
    if ($Icon) { $isccArgs += "/DIconFile=$($Icon.FullName)" }
    $isccArgs += (Join-Path $PSScriptRoot "lumacut.iss")
    Invoke-Checked $iscc $isccArgs
}

# 6. Claude Desktop extension (.mcpb) ---------------------------------------
if (-not $NoMcpb) {
    $Mcpb = Join-Path $Dist "Lumacut-$Version.mcpb"
    Step "Writing $Mcpb"
    $McpbDir = Join-Path $Work "mcpb"
    if (Test-Path $McpbDir) { Remove-Item $McpbDir -Recurse -Force }
    New-Item -ItemType Directory -Force (Join-Path $McpbDir "server") | Out-Null
    Copy-Item $McpExe (Join-Path $McpbDir "server")
    Copy-Item (Join-Path $Root "LICENSE") $McpbDir
    $manifest = (Get-Content (Join-Path $PSScriptRoot "mcpb-manifest.json") -Raw).Replace("@VERSION@", $Version)
    [IO.File]::WriteAllText((Join-Path $McpbDir "manifest.json"), $manifest, (New-Object Text.UTF8Encoding $false))
    $null = $manifest | ConvertFrom-Json   # fail early on a broken manifest
    if (Test-Path $IconPngTool) {
        $env:LUMACUT_FFMPEG_DIR = $StageBin
        Invoke-Checked $IconPngTool @((Join-Path $McpbDir "icon.png"), "256")
        Remove-Item Env:LUMACUT_FFMPEG_DIR
    } else {
        Write-Warning "icon_png tool missing; the extension will have no icon"
        $j = $manifest | ConvertFrom-Json; $j.PSObject.Properties.Remove("icon")
        [IO.File]::WriteAllText((Join-Path $McpbDir "manifest.json"), ($j | ConvertTo-Json -Depth 10), (New-Object Text.UTF8Encoding $false))
    }
    if (Test-Path $Mcpb) { Remove-Item $Mcpb -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    # A .mcpb is a zip with manifest.json at its root.
    [IO.Compression.ZipFile]::CreateFromDirectory($McpbDir, $Mcpb, [IO.Compression.CompressionLevel]::Optimal, $false)
}

Step "Done"
Get-ChildItem $Dist -File | ForEach-Object { "{0,-45} {1,8:N1} MB" -f $_.Name, ($_.Length / 1MB) }
