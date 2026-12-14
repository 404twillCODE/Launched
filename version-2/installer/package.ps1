<#
Builds the release assets for one Launched 2 version from an already built launched.exe.

  launched-<version>-x64.exe            the program alone; Launched 1 and 2 update to this
  Launched-<version>-portable-x64.zip   launched.exe, portable.flag, LICENSE, README.md
  Launched-<version>-setup-x64.exe      the installer (skipped with -SkipInstaller)
  SHA256SUMS.txt                        "<sha256>  <name>" for every file above

These names and the checksum format are read by the Launched 1 updater already on
people's PCs. Do not change them.

Example:
  .\package.ps1 -Version 1.9.0 -Iscc "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
#>
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Exe = (Join-Path $PSScriptRoot "..\target\release\launched.exe"),
    [string]$OutDir = (Join-Path $PSScriptRoot "..\dist"),
    [string]$Iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    [switch]$SkipInstaller
)

$ErrorActionPreference = "Stop"
$MaxDownload = 150MB

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be major.minor.patch with no pre-release part (got '$Version')"
}
$Exe = (Resolve-Path $Exe).Path
$size = (Get-Item $Exe).Length
if ($size -lt 2 -or $size -gt $MaxDownload) { throw "launched.exe is $size bytes; the updater accepts 2 to $MaxDownload" }
$stream = [IO.File]::OpenRead($Exe)
try { $magic = New-Object byte[] 2; [void]$stream.Read($magic, 0, 2) } finally { $stream.Dispose() }
if ($magic[0] -ne 0x4D -or $magic[1] -ne 0x5A) { throw "launched.exe is not a Windows executable" }

if (Test-Path $OutDir) { Remove-Item -Recurse -Force $OutDir }
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path

# The program alone.
$program = "launched-$Version-x64.exe"
Copy-Item $Exe (Join-Path $OutDir $program)

# Portable zip: portable.flag tells both versions to keep data beside the program.
$stage = Join-Path $OutDir "portable-stage"
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $Exe (Join-Path $stage "launched.exe")
Copy-Item (Join-Path $repo "LICENSE"), (Join-Path $repo "README.md") $stage
New-Item -ItemType File (Join-Path $stage "portable.flag") | Out-Null
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath (Join-Path $OutDir "Launched-$Version-portable-x64.zip")
Remove-Item -Recurse -Force $stage

# Installer.
if (-not $SkipInstaller) {
    if (-not (Test-Path $Iscc)) { throw "Inno Setup compiler not found at $Iscc" }
    $script = Join-Path $PSScriptRoot "launched.iss"
    $output = Join-Path $PSScriptRoot "Output"
    if (Test-Path $output) { Remove-Item -Recurse -Force $output }
    & $Iscc "/DAppVersion=$Version" "/DAppExe=$Exe" $script
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
    Move-Item (Join-Path $output "Launched-$Version-setup-x64.exe") $OutDir
}

# Checksums: lowercase hex, two spaces, file name. UTF-8 without a byte order mark.
$lines = Get-ChildItem $OutDir -File | Where-Object { $_.Extension -in ".exe", ".zip" } | Sort-Object Name | ForEach-Object {
    "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant())  $($_.Name)"
}
$sums = Join-Path $OutDir "SHA256SUMS.txt"
[IO.File]::WriteAllLines($sums, [string[]]$lines, (New-Object Text.UTF8Encoding($false)))

# Read it back the way the updater does.
$listed = $null
foreach ($line in [IO.File]::ReadAllLines($sums)) {
    $fields = $line -split '\s+'
    if ($fields.Count -ge 2 -and $fields[1] -eq $program -and $fields[0] -match '^[0-9a-f]{64}$') { $listed = $fields[0]; break }
}
if (-not $listed) { throw "SHA256SUMS.txt has no entry for $program" }
if ($listed -ne (Get-FileHash (Join-Path $OutDir $program) -Algorithm SHA256).Hash.ToLowerInvariant()) {
    throw "SHA256SUMS.txt does not match $program"
}
Get-ChildItem $OutDir | Format-Table Name, Length -AutoSize | Out-String | Write-Host
