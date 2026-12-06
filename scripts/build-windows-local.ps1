param(
    [ValidateSet("dev-fast", "release-thin")]
    [string]$Profile = "release-thin",
    [string]$OutDir = "",
    [string]$TargetDir = "",
    [switch]$CopyToDownloads
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).ProviderPath
if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $env:LOCALAPPDATA "simpul-target"
}
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:LOCALAPPDATA "simpul-dist"
}

$Cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $Cargo) {
    throw @"
Native Windows Rust (cargo.exe) is not installed yet.
Run these two commands in an elevated Windows PowerShell once:
  winget install --id Rustlang.Rustup -e
  winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
Then open a new PowerShell window and re-run this script.
"@
}

$Fxc = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Recurse -Filter fxc.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if ($Profile -eq "release-thin" -and -not $Fxc) {
    throw @"
Windows SDK HLSL compiler (fxc.exe) was not found.
GPUI release builds on Windows compile HLSL shaders with fxc.exe.
Install Visual Studio 2022 Build Tools with the C++ desktop workload (includes the Windows SDK):
  winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
Or use -Profile dev-fast for local development builds.
"@
}

New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

$PrevTargetDir = $env:CARGO_TARGET_DIR
try {
    # Keep target/ on native NTFS for fast incremental builds even when the repo lives in WSL.
    $env:CARGO_TARGET_DIR = $TargetDir

    Write-Host "Building simpul ($Profile) with CARGO_TARGET_DIR=$TargetDir ..."
    & cargo build --manifest-path (Join-Path $RepoRoot "Cargo.toml") --locked --profile $Profile -p simpul-desktop --bin simpul
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }

    $BinaryPath = Join-Path $TargetDir "$Profile\simpul.exe"
    if (-not (Test-Path -LiteralPath $BinaryPath)) {
        throw "Expected built binary not found at $BinaryPath"
    }

    & (Join-Path $PSScriptRoot "package-windows.ps1") -BinaryPath $BinaryPath -OutDir $OutDir -Arch x64
    $BuiltSetup = Get-ChildItem -LiteralPath $OutDir -Filter "Simpul-*-setup.exe" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    $BuiltExe = Get-ChildItem -LiteralPath $OutDir -Filter "simpul-*.exe" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $BuiltExe -and -not $BuiltSetup) {
        throw "Packaged Windows executables not found in $OutDir"
    }

    $Deliverables = @($BuiltSetup, $BuiltExe) | Where-Object { $null -ne $_ }
    foreach ($Artifact in $Deliverables) {
        Write-Host "Built: $($Artifact.FullName)"
    }
    if ($CopyToDownloads) {
        $Downloads = Join-Path $env:USERPROFILE "Downloads"
        New-Item -ItemType Directory -Path $Downloads -Force | Out-Null
        foreach ($Artifact in $Deliverables) {
            $Dest = Join-Path $Downloads $Artifact.Name
            Copy-Item -LiteralPath $Artifact.FullName -Destination $Dest -Force
            $SrcHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Artifact.FullName).Hash.ToLowerInvariant()
            $DstHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Dest).Hash.ToLowerInvariant()
            if ($SrcHash -ne $DstHash) {
                throw "SHA-256 mismatch after copy ($SrcHash != $DstHash)"
            }
            Write-Host "Copied to: $Dest (SHA-256: $DstHash)"
        }
    }
}
finally {
    if ($null -eq $PrevTargetDir) {
        Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
    } else {
        $env:CARGO_TARGET_DIR = $PrevTargetDir
    }
}
