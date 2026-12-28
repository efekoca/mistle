<#
.SYNOPSIS
Builds Mistle for x64 and ARM64 and packs an MSIX bundle for the Microsoft Store.

.DESCRIPTION
Builds the agent and home-win binaries in release mode for x86_64-pc-windows-msvc and
aarch64-pc-windows-msvc, stages each package (AppxManifest.xml, logo Assets, and a single
monolithic resources.pri generated before adding Mistle.exe, Helpers\Home.exe,
Helpers\Home\ui\, Helpers\Home\art\, optional Cat3D\, and exported Wallpapers), packs
per-architecture .msix files, and bundles them into an .msixbundle.

Pass -Wallpapers <dir> to point at exported sRGB JPEGs and JSON schedules (defaults to
target/windows-wallpapers), or -NoWallpapers for a quick local test without built-in scenes.
Pass -Store for the bundle that goes to Partner Center. It carries the app's real identity and
takes its version from Cargo.toml, and it refuses to leave out the cat, the wallpapers or an
architecture. The bundle is unsigned because Microsoft Store signs it after certification.
Pass -SelfSign to sign with a temporary test certificate for local sideloading.
#>
[CmdletBinding()]
param(
    [string]$IdentityName = "Mistle.Dev",
    [string]$Publisher = "CN=Mistle Dev",
    [string]$PublisherDisplayName = "Mistle Dev",
    [string]$Version = "",
    [string]$OutDir = "target/msix",
    [string]$Wallpapers = "target/windows-wallpapers",
    [ValidateSet("all", "x64", "arm64")]
    [string]$TargetArch = "all",
    [switch]$NoWallpapers,
    [switch]$SelfSign,
    [switch]$Store
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [Parameter(Mandatory = $true)][string[]]$Arguments
    )
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) {
        $argList = $Arguments -join ' '
        throw "Command failed with exit code ${LASTEXITCODE}: $Exe $argList"
    }
}

function Find-SdkTool {
    param([Parameter(Mandatory = $true)][string]$Name)

    $fromPath = Get-Command $Name -ErrorAction SilentlyContinue
    if ($fromPath) {
        return $fromPath.Source
    }

    $kitsBin = "C:\Program Files (x86)\Windows Kits\10\bin"
    if (Test-Path $kitsBin) {
        $archDirs = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { @("arm64", "x64") } else { @("x64", "arm64") }
        $versions = @(Get-ChildItem -Path $kitsBin -Directory | Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } | Sort-Object { [version]$_.Name } -Descending)
        foreach ($verDir in $versions) {
            foreach ($archDir in $archDirs) {
                $candidate = Join-Path (Join-Path $verDir.FullName $archDir) $Name
                if (Test-Path $candidate) {
                    return $candidate
                }
            }
        }
    }

    throw "Could not find Windows SDK tool '$Name'. Install the Windows 10/11 SDK or add it to PATH."
}

function Resolve-PackageVersion {
    param([string]$Requested)

    $resolved = $Requested
    if ([string]::IsNullOrWhiteSpace($resolved)) {
        $cargoToml = Get-Content -Path (Join-Path $RepoRoot "Cargo.toml") -Raw
        if ($cargoToml -match '(?ms)^\[workspace\.package\].*?^version\s*=\s*"(\d+\.\d+\.\d+)"') {
            $base = $Matches[1]
            if ($base -eq "0.0.0") {
                $resolved = "0.1.0.0"
                # Write to the information stream, not the output pipeline, so return value stays clean.
                Write-Information "[i] Cargo.toml version is 0.0.0; using MSIX version $resolved (0.0.0.0 is invalid for MSIX)." -InformationAction Continue
            }
            else {
                $resolved = "$base.0"
            }
        }
        else {
            $resolved = "0.1.0.0"
        }
    }

    if ($resolved -notmatch '^\d+\.\d+\.\d+\.\d+$') {
        throw "Invalid MSIX version '$resolved'. Expected four numeric parts (Major.Minor.Build.Revision)."
    }
    if ($resolved -eq "0.0.0.0") {
        throw "Invalid MSIX version '0.0.0.0'. MSIX packages require a non-zero version."
    }
    foreach ($part in $resolved.Split(".")) {
        $num = [int]$part
        if (($num -lt 0) -or ($num -gt 65535)) {
            throw "Invalid MSIX version '$resolved': each component must be between 0 and 65535."
        }
    }
    return $resolved
}

function Format-Manifest {
    param(
        [string]$Template,
        [string]$Arch,
        [string]$PkgVersion
    )
    $esc = { param($v) [System.Security.SecurityElement]::Escape($v) }
    $rendered = $Template
    $rendered = $rendered.Replace("{{IDENTITY_NAME}}", (& $esc $IdentityName))
    $rendered = $rendered.Replace("{{PUBLISHER}}", (& $esc $Publisher))
    $rendered = $rendered.Replace("{{PUBLISHER_DISPLAY_NAME}}", (& $esc $PublisherDisplayName))
    $rendered = $rendered.Replace("{{VERSION}}", (& $esc $PkgVersion))
    $rendered = $rendered.Replace("{{ARCH}}", (& $esc $Arch))
    if (($rendered.Contains("{{")) -or ($rendered.Contains("}}"))) {
        throw "Unreplaced placeholder remained in AppxManifest.xml for $Arch."
    }
    return $rendered
}

# Mistle reads the exact name, while PowerShell takes any case for the same.
function Test-JsonProperty {
    param($Object, [string]$Name)
    return @($Object.PSObject.Properties | Where-Object { $_.Name -ceq $Name }).Count -eq 1
}

function Get-ValidatedWallpapers {
    param([AllowEmptyString()][string]$Dir)

    if ([string]::IsNullOrWhiteSpace($Dir)) {
        throw "Wallpapers directory path is empty. Pass -Wallpapers <dir> or -NoWallpapers for a local test."
    }
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) {
        throw "Missing wallpapers directory: $Dir. Export frames on macOS with scripts/export-windows-wallpapers.sh, pass -Wallpapers <dir>, or pass -NoWallpapers for a local test."
    }

    $jsonFiles = @(Get-ChildItem -LiteralPath $Dir -File | Where-Object { $_.Name -clike "*.json" } | Sort-Object Name)
    $scenes = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    $filesToCopy = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $frameFiles = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $scheduleCount = 0

    foreach ($jsonFile in $jsonFiles) {
        if ($jsonFile.Name -cnotmatch '^(.+)-([0-9]+)x([0-9]+)\.json\z') {
            continue
        }
        $scene = $Matches[1]
        $width = [int]$Matches[2]
        $height = [int]$Matches[3]
        if (($width -le 0) -or ($height -le 0)) {
            throw "Invalid wallpaper schedule filename '$($jsonFile.Name)': dimensions must be positive."
        }
        if ($jsonFile.Length -le 0) {
            throw "Wallpaper schedule '$($jsonFile.FullName)' is empty."
        }

        try {
            # Mistle takes plain UTF-8 only. Get-Content would read other encodings too.
            $bytes = [System.IO.File]::ReadAllBytes($jsonFile.FullName)
            if ($bytes[0] -eq 0xEF) { throw "It starts with a byte order mark." }
            $text = [System.Text.UTF8Encoding]::new($false, $true).GetString($bytes)
            $schedule = $text | ConvertFrom-Json -NoEnumerate
        }
        catch {
            throw "Failed to parse wallpaper schedule '$($jsonFile.FullName)': $_"
        }

        # Mistle reads these types strictly, while PowerShell would convert them on the way.
        if (-not ($schedule -is [pscustomobject]) -or -not (Test-JsonProperty $schedule 'frames') -or -not ($schedule.frames -is [array])) {
            throw "Wallpaper schedule '$($jsonFile.FullName)' is missing a 'frames' array."
        }
        if ((Test-JsonProperty $schedule 'scene') -and ($null -ne $schedule.scene)) {
            if (-not ($schedule.scene -is [string]) -or ($schedule.scene -cne $scene)) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' declares scene '$($schedule.scene)' instead of '$scene'."
            }
        }
        foreach ($side in 'width', 'height') {
            $size = $null
            # The output of an if would lose the brackets of [1].
            if (Test-JsonProperty $schedule $side) { $size = $schedule.$side }
            if (($null -ne $size) -and (-not ($size -is [int] -or $size -is [long]) -or ($size -le 0) -or ($size -gt 4294967295))) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has a $side that is not a positive whole number."
            }
        }

        $frames = $schedule.frames
        if ($frames.Count -eq 0) {
            throw "Wallpaper schedule '$($jsonFile.FullName)' contains no frames."
        }

        $seenTimes = [System.Collections.Generic.HashSet[int]]::new()
        foreach ($frame in $frames) {
            if (-not ($frame -is [pscustomobject]) -or -not (Test-JsonProperty $frame 'file') -or -not (Test-JsonProperty $frame 'from')) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has a frame entry missing 'file' or 'from'."
            }
            if (-not ($frame.file -is [string]) -or -not ($frame.from -is [string])) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has a non-string 'file' or 'from' entry."
            }
            $fileName = $frame.file
            $fromTime = $frame.from
            if ([string]::IsNullOrEmpty($fileName) -or ($fileName -eq ".") -or ($fileName -eq "..") -or ($fileName -match '[\\/:\p{Cc}]')) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has invalid frame filename '$fileName'."
            }
            if ($fromTime -cnotmatch '^([0-9]{2}):([0-9]{2})(?::([0-9]{2}))?\z') {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has invalid time '$fromTime' (expected HH:MM or HH:MM:SS)."
            }
            $hour = [int]$Matches[1]
            $minute = [int]$Matches[2]
            $second = if ($Matches.ContainsKey(3) -and -not [string]::IsNullOrEmpty($Matches[3])) { [int]$Matches[3] } else { 0 }
            if (($hour -ge 24) -or ($minute -ge 60) -or ($second -ge 60)) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has out-of-range time '$fromTime'."
            }
            $totalSeconds = ($hour * 3600) + ($minute * 60) + $second
            if (-not $seenTimes.Add($totalSeconds)) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' has duplicate time '$fromTime'."
            }

            $framePath = Join-Path $Dir $fileName
            if (-not (Test-Path -LiteralPath $framePath -PathType Leaf)) {
                throw "Wallpaper schedule '$($jsonFile.FullName)' references missing frame '$fileName'."
            }
            $frameItem = Get-Item -LiteralPath $framePath
            if ($frameItem.Length -le 0) {
                throw "Wallpaper frame '$framePath' referenced by '$($jsonFile.Name)' is empty."
            }
            [void]$frameFiles.Add($frameItem.FullName)
            [void]$filesToCopy.Add($frameItem.FullName)
        }

        [void]$scenes.Add($scene)
        [void]$filesToCopy.Add($jsonFile.FullName)
        $scheduleCount += 1
    }

    if (($scheduleCount -eq 0) -or ($scenes.Count -eq 0)) {
        throw "No valid <scene>-<w>x<h>.json wallpaper schedules found in '$Dir'."
    }

    return @{
        Files         = @($filesToCopy | Sort-Object)
        Scenes        = @($scenes | Sort-Object)
        ScheduleCount = $scheduleCount
        FrameCount    = $frameFiles.Count
    }
}

function Get-ValidatedHomeUi {
    param([Parameter(Mandatory = $true)][string]$Dir)

    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) {
        throw "Missing Home UI directory: $Dir"
    }

    $indexPath = Join-Path $Dir "index.html"
    if (-not (Test-Path -LiteralPath $indexPath -PathType Leaf)) {
        throw "Missing required Home UI entry point: $indexPath"
    }
    $indexItem = Get-Item -LiteralPath $indexPath
    if ($indexItem.Length -le 0) {
        throw "Home UI entry point '$indexPath' is empty."
    }

    $allFiles = @(Get-ChildItem -LiteralPath $Dir -File -Recurse | Sort-Object FullName)
    if ($allFiles.Count -eq 0) {
        throw "Home UI directory '$Dir' contains no files."
    }

    return @{
        Dir       = (Get-Item -LiteralPath $Dir).FullName
        FileCount = $allFiles.Count
    }
}

function Get-ValidatedHomeArt {
    param([Parameter(Mandatory = $true)][string]$Dir)

    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) {
        throw "Missing Home art directory: $Dir"
    }

    $rootFileNames = @(
        "tokens.json",
        "Tree.png",
        "Gifts.png",
        "Snowman.png",
        "flakes.svg",
        "flakes.json"
    )

    $rootFiles = @()
    foreach ($name in $rootFileNames) {
        $filePath = Join-Path $Dir $name
        if (-not (Test-Path -LiteralPath $filePath -PathType Leaf)) {
            throw "Missing required Home art asset: $filePath"
        }
        $item = Get-Item -LiteralPath $filePath
        if ($item.Length -le 0) {
            throw "Home art asset '$filePath' is empty."
        }
        $rootFiles += $item.FullName
    }

    $iconsDir = Join-Path (Join-Path $Dir "ui") "icons"
    if (-not (Test-Path -LiteralPath $iconsDir -PathType Container)) {
        throw "Missing Home art icons directory: $iconsDir"
    }
    $iconFiles = @(Get-ChildItem -LiteralPath $iconsDir -File -Filter "*.svg" | Where-Object { $_.Name -clike "*.svg" } | Sort-Object Name)
    if ($iconFiles.Count -eq 0) {
        throw "No SVG icon files matching '*.svg' found in '$iconsDir'."
    }
    foreach ($icon in $iconFiles) {
        if ($icon.Length -le 0) {
            throw "Home art icon '$($icon.FullName)' is empty."
        }
    }

    $pngDir = Join-Path (Join-Path $Dir "ui") "png"
    if (-not (Test-Path -LiteralPath $pngDir -PathType Container)) {
        throw "Missing Home art PNG directory: $pngDir"
    }
    $eolinFiles = @(Get-ChildItem -LiteralPath $pngDir -File -Filter "eolin*.png" | Where-Object { $_.Name -clike "eolin*.png" } | Sort-Object Name)
    if ($eolinFiles.Count -eq 0) {
        throw "No Eolin brand PNG files matching 'eolin*.png' found in '$pngDir'."
    }
    foreach ($png in $eolinFiles) {
        if ($png.Length -le 0) {
            throw "Home art PNG '$($png.FullName)' is empty."
        }
    }

    return @{
        RootFiles  = @($rootFiles)
        IconFiles  = @($iconFiles | ForEach-Object { $_.FullName })
        EolinFiles = @($eolinFiles | ForEach-Object { $_.FullName })
    }
}

function Get-ValidatedCat3D {
    param([Parameter(Mandatory = $true)][string]$Dir)

    if (-not (Test-Path -LiteralPath $Dir)) {
        return $null
    }
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) {
        throw "Expected 3D cat assets directory at '$Dir', but found a non-directory entry."
    }

    $coats = @("ginger", "grey", "black", "white")
    $expectedFiles = @($coats | ForEach-Object { "$($_).mcat" })
    $missing = @()
    foreach ($fileName in $expectedFiles) {
        $filePath = Join-Path $Dir $fileName
        if (-not (Test-Path -LiteralPath $filePath -PathType Leaf)) {
            $missing += $fileName
        }
    }
    if ($missing.Count -gt 0) {
        throw "Incomplete 3D cat asset set in '$Dir': missing $($missing -join ', '). Expected all four coats ($($expectedFiles -join ', ')), or remove '$Dir' to package without the cat."
    }

    $expectedMagic = "MCAT3D19"
    $magicLength = $expectedMagic.Length
    $files = @()
    foreach ($fileName in $expectedFiles) {
        $filePath = Join-Path $Dir $fileName
        $item = Get-Item -LiteralPath $filePath
        if ($item.Length -le 0) {
            throw "3D cat asset '$filePath' is empty."
        }
        if ($item.Length -lt $magicLength) {
            throw "Invalid 3D cat asset '$filePath': expected $magicLength-byte $expectedMagic signature, found $($item.Length) byte(s)."
        }

        $header = [byte[]]::new($magicLength)
        $bytesRead = 0
        $stream = [System.IO.File]::OpenRead($item.FullName)
        try {
            while ($bytesRead -lt $magicLength) {
                $n = $stream.Read($header, $bytesRead, $magicLength - $bytesRead)
                if ($n -le 0) {
                    break
                }
                $bytesRead += $n
            }
        }
        finally {
            $stream.Dispose()
        }

        $signature = if ($bytesRead -eq $magicLength) {
            [System.Text.Encoding]::ASCII.GetString($header, 0, $magicLength)
        }
        else {
            ""
        }
        if ($signature -cne $expectedMagic) {
            throw "Invalid 3D cat asset '$filePath': expected $expectedMagic signature."
        }

        $files += [pscustomobject]@{
            FileName = $fileName
            FullName = $item.FullName
            Length   = $item.Length
        }
    }

    return @{
        Dir   = (Get-Item -LiteralPath $Dir).FullName
        Files = @($files)
    }
}

function Copy-DirectoryContents {
    param(
        [Parameter(Mandatory = $true)][string]$SourceDir,
        [Parameter(Mandatory = $true)][string]$DestinationDir
    )

    New-Item -ItemType Directory -Path $DestinationDir -Force | Out-Null
    $entries = @(Get-ChildItem -LiteralPath $SourceDir)
    foreach ($entry in $entries) {
        if ($entry -is [System.IO.DirectoryInfo]) {
            Copy-Item -LiteralPath $entry.FullName -Destination $DestinationDir -Recurse -Force
        }
        else {
            Copy-Item -LiteralPath $entry.FullName -Destination $DestinationDir -Force
        }
    }
}

if ($NoWallpapers -and $PSBoundParameters.ContainsKey("Wallpapers")) {
    throw "Cannot combine -Wallpapers and -NoWallpapers."
}
if ($Store) {
    foreach ($name in "IdentityName", "Publisher", "PublisherDisplayName", "Version", "TargetArch", "NoWallpapers", "SelfSign") {
        if ($PSBoundParameters.ContainsKey($name)) {
            throw "Cannot combine -Store and -$name."
        }
    }
    # Partner Center > Mistle > Product identity. Installed copies only update while these stay the same.
    $IdentityName = "EfeKoca.Mistle"
    $Publisher = "CN=EB05CDF7-86FD-4F5D-9537-E97124C23461"
    $PublisherDisplayName = "Efe Koca"
}

$makeAppx = Find-SdkTool "makeappx.exe"
$makePri = Find-SdkTool "makepri.exe"
$signTool = if ($SelfSign) { Find-SdkTool "signtool.exe" } else { "" }

$pkgVersion = Resolve-PackageVersion -Requested $Version
if ($Store -and $pkgVersion.StartsWith("0.")) {
    throw "Microsoft Store refuses versions below 1.0.0. Set the version in Cargo.toml first."
}
$resolvedOut = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
$manifestTemplatePath = Join-Path (Join-Path (Join-Path $RepoRoot "packaging") "windows") "AppxManifest.xml"
$assetsSource = Join-Path (Join-Path (Join-Path $RepoRoot "packaging") "windows") "Assets"
$homeUiSource = Join-Path (Join-Path (Join-Path $RepoRoot "crates") "home-win") "ui"
$homeArtSource = Join-Path (Join-Path $RepoRoot "assets") "art"
$cat3dSource = Join-Path $homeArtSource "cat-3d"

if (-not (Test-Path $manifestTemplatePath)) {
    throw "Missing manifest template: $manifestTemplatePath"
}
if (-not (Test-Path $assetsSource)) {
    throw "Missing Windows logo assets directory: $assetsSource"
}

$homeUiSet = Get-ValidatedHomeUi -Dir $homeUiSource
Write-Output "[i] Validated Home UI in ${homeUiSource}: $($homeUiSet.FileCount) file(s)."
$homeArtSet = Get-ValidatedHomeArt -Dir $homeArtSource
Write-Output "[i] Validated Home art in ${homeArtSource}: $($homeArtSet.RootFiles.Count) root file(s), $($homeArtSet.IconFiles.Count) icon SVG(s), $($homeArtSet.EolinFiles.Count) Eolin PNG(s)."
$cat3dSet = Get-ValidatedCat3D -Dir $cat3dSource
if ($null -ne $cat3dSet) {
    $cat3dNames = ($cat3dSet.Files | ForEach-Object { $_.FileName }) -join ", "
    Write-Output "[i] Validated 3D cat assets in ${cat3dSource}: $($cat3dSet.Files.Count) coat(s) ($cat3dNames)."
}
elseif ($Store) {
    throw "Missing 3D cat assets: $cat3dSource. Render them with npm run build:desktop in tools/cat-rig."
}
else {
    Write-Output "[i] Optional 3D cat assets directory not found at ${cat3dSource}; packaging without the cat."
}

$wallpaperSet = $null
if ($NoWallpapers) {
    Write-Output "[!] Skipping wallpapers (-NoWallpapers); packaged build will have no built-in wallpaper scenes."
}
else {
    $resolvedWallpapers = if ([string]::IsNullOrWhiteSpace($Wallpapers)) {
        ""
    }
    elseif ([System.IO.Path]::IsPathRooted($Wallpapers)) {
        $Wallpapers
    }
    else {
        Join-Path $RepoRoot $Wallpapers
    }
    $wallpaperSet = Get-ValidatedWallpapers -Dir $resolvedWallpapers
    Write-Output "[i] Validated wallpapers in ${resolvedWallpapers}: $($wallpaperSet.Scenes.Count) scene(s) ($($wallpaperSet.Scenes -join ', ')), $($wallpaperSet.ScheduleCount) schedule(s), $($wallpaperSet.FrameCount) frame(s)."
}

$manifestTemplate = Get-Content -Path $manifestTemplatePath -Raw
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

New-Item -ItemType Directory -Path $resolvedOut -Force | Out-Null
$staging = Join-Path $resolvedOut (".staging-" + [System.Guid]::NewGuid().ToString("N"))
$packagesDir = Join-Path $staging "packages"
New-Item -ItemType Directory -Path $packagesDir -Force | Out-Null

$allTargets = @(
    @{ RustTarget = "x86_64-pc-windows-msvc"; Arch = "x64" },
    @{ RustTarget = "aarch64-pc-windows-msvc"; Arch = "arm64" }
)
$targets = @(if ($TargetArch -eq "all") {
    $allTargets
}
else {
    $allTargets | Where-Object { $_.Arch -eq $TargetArch }
})

$outputName = if ($targets.Count -gt 1) {
    "Mistle_${pkgVersion}_x64_arm64.msixbundle"
}
else {
    "Mistle_${pkgVersion}_$($targets[0].Arch).msix"
}
$outputPath = Join-Path $resolvedOut $outputName

Push-Location $RepoRoot
try {
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
    foreach ($t in $targets) {
        $rustTarget = $t.RustTarget
        $arch = $t.Arch

        Write-Output "[...] Building agent and home-win ($rustTarget)..."
        Invoke-Checked "cargo" @("build", "--locked", "--release", "-p", "agent", "--bin", "agent", "-p", "home-win", "--bin", "home-win", "--target-dir", $targetDir, "--target", $rustTarget)

        $releaseDir = Join-Path (Join-Path $targetDir $rustTarget) "release"
        $agentExePath = Join-Path $releaseDir "agent.exe"
        if (-not (Test-Path -LiteralPath $agentExePath -PathType Leaf)) {
            throw "Expected release binary at $agentExePath"
        }
        $homeExePath = Join-Path $releaseDir "home-win.exe"
        if (-not (Test-Path -LiteralPath $homeExePath -PathType Leaf)) {
            throw "Expected release binary at $homeExePath"
        }

        # Stage only AppxManifest.xml and Assets\*.png before makepri so resources.pri
        # indexes only manifest logos (never Helpers\Home\art @2x/@3x PNGs, UI, or Wallpapers).
        $layout = Join-Path $staging "layout-$arch"
        $layoutAssets = Join-Path $layout "Assets"
        New-Item -ItemType Directory -Path $layoutAssets -Force | Out-Null
        Copy-Item -Path (Join-Path $assetsSource "*.png") -Destination $layoutAssets

        $manifestPath = Join-Path $layout "AppxManifest.xml"
        $manifestText = Format-Manifest -Template $manifestTemplate -Arch $arch -PkgVersion $pkgVersion
        [System.IO.File]::WriteAllText($manifestPath, $manifestText, $utf8NoBom)

        $priConfig = Join-Path $staging "priconfig-$arch.xml"
        $priOut = Join-Path $layout "resources.pri"
        Invoke-Checked $makePri @("createconfig", "/cf", $priConfig, "/dq", "lang-en-US_scale-200", "/pv", "10.0.0", "/o")

        # Keep all scale assets in one resources.pri instead of split resources.scale-*.pri files.
        $priXml = [xml]::new()
        $priXml.Load($priConfig)
        $resourcesNode = $priXml.SelectSingleNode("/resources")
        if ($null -eq $resourcesNode) {
            throw "Generated PRI config '$priConfig' is missing a <resources> root element."
        }
        foreach ($packagingNode in @($resourcesNode.SelectNodes("packaging"))) {
            if ($null -ne $packagingNode) {
                [void]$resourcesNode.RemoveChild($packagingNode)
            }
        }
        $writerSettings = [System.Xml.XmlWriterSettings]::new()
        $writerSettings.Encoding = $utf8NoBom
        $writerSettings.Indent = $true
        $priWriter = [System.Xml.XmlWriter]::Create($priConfig, $writerSettings)
        try {
            $priXml.Save($priWriter)
        }
        finally {
            $priWriter.Dispose()
        }

        Invoke-Checked $makePri @("new", "/pr", $layout, "/cf", $priConfig, "/mn", $manifestPath, "/of", $priOut, "/o")

        $priFiles = @(Get-ChildItem -LiteralPath $layout -File -Filter "*.pri" | Sort-Object Name)
        if (($priFiles.Count -ne 1) -or ($priFiles[0].Name -ne "resources.pri")) {
            $found = if ($priFiles.Count -eq 0) { "(none)" } else { ($priFiles | ForEach-Object { $_.Name }) -join ", " }
            throw "Expected only 'resources.pri' in '$layout', found: $found"
        }

        # Stage binaries, Home UI, Home art assets, optional 3D cat assets, and wallpapers AFTER makepri new.
        Copy-Item -LiteralPath $agentExePath -Destination (Join-Path $layout "Mistle.exe")
        Copy-Item -LiteralPath (Join-Path $RepoRoot "LICENSE") -Destination $layout
        Copy-Item -LiteralPath (Join-Path $RepoRoot "THIRD-PARTY-NOTICES.txt") -Destination $layout
        Copy-Item -LiteralPath (Join-Path $RepoRoot "assets/LICENSE.md") -Destination (Join-Path $layout "Art-LICENSE.md")

        $layoutHelpers = Join-Path $layout "Helpers"
        $layoutHome = Join-Path $layoutHelpers "Home"
        $layoutHomeUi = Join-Path $layoutHome "ui"
        $layoutHomeArt = Join-Path $layoutHome "art"
        $layoutHomeArtUi = Join-Path $layoutHomeArt "ui"
        $layoutHomeArtIcons = Join-Path $layoutHomeArtUi "icons"
        $layoutHomeArtPng = Join-Path $layoutHomeArtUi "png"

        New-Item -ItemType Directory -Path $layoutHelpers -Force | Out-Null
        Copy-Item -LiteralPath $homeExePath -Destination (Join-Path $layoutHelpers "Home.exe")

        Copy-DirectoryContents -SourceDir $homeUiSet.Dir -DestinationDir $layoutHomeUi
        $stagedIndexPath = Join-Path $layoutHomeUi "index.html"
        if (-not (Test-Path -LiteralPath $stagedIndexPath -PathType Leaf)) {
            throw "Expected staged Home UI entry point at $stagedIndexPath"
        }

        New-Item -ItemType Directory -Path $layoutHomeArt -Force | Out-Null
        foreach ($artFile in $homeArtSet.RootFiles) {
            Copy-Item -LiteralPath $artFile -Destination $layoutHomeArt
        }

        New-Item -ItemType Directory -Path $layoutHomeArtIcons -Force | Out-Null
        foreach ($iconFile in $homeArtSet.IconFiles) {
            Copy-Item -LiteralPath $iconFile -Destination $layoutHomeArtIcons
        }

        New-Item -ItemType Directory -Path $layoutHomeArtPng -Force | Out-Null
        foreach ($eolinFile in $homeArtSet.EolinFiles) {
            Copy-Item -LiteralPath $eolinFile -Destination $layoutHomeArtPng
        }

        if ($null -ne $cat3dSet) {
            $layoutCat3d = Join-Path $layout "Cat3D"
            New-Item -ItemType Directory -Path $layoutCat3d -Force | Out-Null
            foreach ($catFile in $cat3dSet.Files) {
                $stagedCatPath = Join-Path $layoutCat3d $catFile.FileName
                Copy-Item -LiteralPath $catFile.FullName -Destination $stagedCatPath -Force
                if (-not (Test-Path -LiteralPath $stagedCatPath -PathType Leaf)) {
                    throw "Expected staged 3D cat asset at $stagedCatPath"
                }
                $stagedCatItem = Get-Item -LiteralPath $stagedCatPath
                if ($stagedCatItem.Length -ne $catFile.Length) {
                    throw "Staged 3D cat asset '$stagedCatPath' size mismatch (expected $($catFile.Length) byte(s), got $($stagedCatItem.Length))."
                }
            }
            $verifiedCat3d = Get-ValidatedCat3D -Dir $layoutCat3d
            if (($null -eq $verifiedCat3d) -or ($verifiedCat3d.Files.Count -ne $cat3dSet.Files.Count)) {
                throw "Expected $($cat3dSet.Files.Count) verified 3D cat asset(s) in '$layoutCat3d'."
            }
        }

        if ($null -ne $wallpaperSet) {
            $layoutWallpapers = Join-Path $layout "Wallpapers"
            New-Item -ItemType Directory -Path $layoutWallpapers -Force | Out-Null
            foreach ($wallpaperFile in $wallpaperSet.Files) {
                Copy-Item -LiteralPath $wallpaperFile -Destination $layoutWallpapers
            }
        }

        $msixPath = Join-Path $packagesDir "Mistle_${pkgVersion}_${arch}.msix"
        Write-Output "[...] Packing $arch MSIX..."
        Invoke-Checked $makeAppx @("pack", "/d", $layout, "/p", $msixPath, "/o")
    }

    if ($targets.Count -gt 1) {
        Write-Output "[...] Bundling x64 + arm64 MSIX packages..."
        Invoke-Checked $makeAppx @("bundle", "/d", $packagesDir, "/p", $outputPath, "/bv", $pkgVersion, "/o")
    }
    else {
        $singleMsix = Join-Path $packagesDir $outputName
        Copy-Item -LiteralPath $singleMsix -Destination $outputPath -Force
    }

    if ($SelfSign) {
        Write-Output "[...] Creating temporary self-signed certificate for local sideloading..."
        $cert = New-SelfSignedCertificate `
            -Type Custom `
            -Subject $Publisher `
            -KeyUsage DigitalSignature `
            -FriendlyName "Mistle Local Test" `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
        try {
            $cerPath = Join-Path $resolvedOut "Mistle-test.cer"
            Export-Certificate -Cert $cert -FilePath $cerPath -Force | Out-Null
            Invoke-Checked $signTool @("sign", "/fd", "SHA256", "/sha1", $cert.Thumbprint, $outputPath)
            Write-Output "[OK] Signed package with temporary certificate: $cerPath"
            Write-Output "[i] To sideload locally, import $cerPath into LocalMachine\TrustedPeople."
        }
        finally {
            Remove-Item -Path (Join-Path "Cert:\CurrentUser\My" $cert.Thumbprint) -ErrorAction SilentlyContinue
        }
    }

    Write-Output "[OK] MSIX package written to: $outputPath"
}
finally {
    Pop-Location
    if (Test-Path $staging) {
        Remove-Item -Path $staging -Recurse -Force -ErrorAction SilentlyContinue
    }
}
