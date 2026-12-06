param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    [string]$Arch = "x64",
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

function Resolve-BuildVersion {
    param(
        [string]$RepoRoot,
        [string]$ExplicitVersion
    )

    if (-not [string]::IsNullOrWhiteSpace($ExplicitVersion)) {
        return $ExplicitVersion.Trim()
    }

    $BaseVersion = "0.1.0"
    $CargoToml = Join-Path $RepoRoot "Cargo.toml"
    if (Test-Path -LiteralPath $CargoToml) {
        $Match = Select-String -LiteralPath $CargoToml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
        if ($Match) {
            $BaseVersion = $Match.Matches[0].Groups[1].Value
        }
    }

    $PrevPref = $ErrorActionPreference
    try {
        $ErrorActionPreference = "Continue"
        $global:LASTEXITCODE = 0
        $TagOut = @(& git -C $RepoRoot describe --tags --exact-match HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $TagOut.Count -gt 0 -and $TagOut[0].Trim() -match '^v(.+)$') {
            return $Matches[1].Trim()
        }

        $global:LASTEXITCODE = 0
        $CountOut = @(& git -C $RepoRoot rev-list --count HEAD 2>$null)
        $CountOk = ($LASTEXITCODE -eq 0 -and $CountOut.Count -gt 0)

        $global:LASTEXITCODE = 0
        $ShaOut = @(& git -C $RepoRoot rev-parse --short=7 HEAD 2>$null)
        $ShaOk = ($LASTEXITCODE -eq 0 -and $ShaOut.Count -gt 0)

        if ($CountOk -and $ShaOk) {
            return "$BaseVersion-b$($CountOut[0].Trim())-$($ShaOut[0].Trim())"
        }
    }
    finally {
        $ErrorActionPreference = $PrevPref
    }

    return $BaseVersion
}

function Resolve-NumericVersion {
    param([string]$SemVer)

    $Major = 0
    $Minor = 1
    $Patch = 0
    $Build = 0
    if ($SemVer -match '^(\d+)\.(\d+)\.(\d+)') {
        $Major = [Math]::Min([int]$Matches[1], 65535)
        $Minor = [Math]::Min([int]$Matches[2], 65535)
        $Patch = [Math]::Min([int]$Matches[3], 65535)
    }
    if ($SemVer -match '-b(\d+)') {
        $Build = [Math]::Min([int]$Matches[1], 65535)
    }
    return "$Major.$Minor.$Patch.$Build"
}

function Find-SignTool {
    $OnPath = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($OnPath) {
        return $OnPath.Source
    }

    # The Windows SDK installs signtool.exe under a versioned folder that is not on PATH.
    $KitsBin = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    if (-not (Test-Path -LiteralPath $KitsBin)) {
        return $null
    }
    $Candidate = Get-ChildItem -LiteralPath $KitsBin -Directory |
        Where-Object { $_.Name -match '^\d+(\.\d+)+$' } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName "x64\signtool.exe" } |
        Where-Object { Test-Path -LiteralPath $_ } |
        Select-Object -First 1
    return $Candidate
}

function Find-InnoSetupCompiler {
    $OnPath = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if ($OnPath) {
        return $OnPath.Source
    }

    $Candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe"),
        (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    )
    foreach ($Path in $Candidates) {
        if (-not [string]::IsNullOrWhiteSpace($Path) -and (Test-Path -LiteralPath $Path)) {
            return $Path
        }
    }
    return $null
}

function Invoke-AuthenticodeSign {
    param(
        [string]$SignToolPath,
        [string]$TargetPath
    )

    & $SignToolPath sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f $env:WINDOWS_CERT_PFX_PATH /p $env:WINDOWS_CERT_PASSWORD $TargetPath
    if ($LASTEXITCODE -ne 0) {
        throw "Authenticode signing failed for $TargetPath with exit code $LASTEXITCODE"
    }
    & $SignToolPath verify /pa $TargetPath
    if ($LASTEXITCODE -ne 0) {
        throw "Authenticode signature verification failed for $TargetPath with exit code $LASTEXITCODE"
    }
}

if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Missing binary: $BinaryPath"
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).ProviderPath
$ResolvedVersion = Resolve-BuildVersion -RepoRoot $RepoRoot -ExplicitVersion $Version
$NumericVersion = Resolve-NumericVersion -SemVer $ResolvedVersion
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$ResolvedOut = (Resolve-Path -LiteralPath $OutDir).ProviderPath

$SignToolPath = $null
if (-not [string]::IsNullOrWhiteSpace($env:WINDOWS_CERT_PFX_PATH)) {
    if (-not (Test-Path -LiteralPath $env:WINDOWS_CERT_PFX_PATH)) {
        throw "WINDOWS_CERT_PFX_PATH is set but the file does not exist: $env:WINDOWS_CERT_PFX_PATH"
    }
    $SignToolPath = Find-SignTool
    if (-not $SignToolPath) {
        throw "A signing certificate was supplied but signtool.exe was not found. Install the Windows SDK."
    }
}

$IsccPath = Find-InnoSetupCompiler
if (-not $IsccPath) {
    throw "Inno Setup compiler (ISCC.exe) was not found. Install Inno Setup 6 or ensure iscc.exe is on PATH."
}

$IssPath = Join-Path $PSScriptRoot "simpul.iss"
if (-not (Test-Path -LiteralPath $IssPath)) {
    throw "Missing Inno Setup script: $IssPath"
}

$IconPath = Join-Path $RepoRoot "apps\desktop\assets\icons\simpul.ico"
if (-not (Test-Path -LiteralPath $IconPath)) {
    throw "Missing Windows icon: $IconPath"
}

$StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("simpul-stage-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

try {
    # 1. Stage and optionally Authenticode-sign the standalone portable binary first.
    $ExeName = "simpul-$ResolvedVersion.exe"
    $ExeOut = Join-Path $ResolvedOut $ExeName
    Copy-Item -LiteralPath $BinaryPath -Destination $ExeOut -Force

    if ($SignToolPath) {
        Invoke-AuthenticodeSign -SignToolPath $SignToolPath -TargetPath $ExeOut
    }

    Copy-Item -LiteralPath $ExeOut -Destination (Join-Path $StageDir "simpul.exe") -Force

    $FontLicense = Join-Path $RepoRoot "apps\desktop\assets\fonts\LICENSE.txt"
    if (Test-Path -LiteralPath $FontLicense) {
        Copy-Item -LiteralPath $FontLicense -Destination (Join-Path $StageDir "Inter-LICENSE.txt") -Force
    }

    # 2. Compile the native per-user Inno Setup wizard installer.
    $SetupName = "Simpul-$ResolvedVersion-windows-$Arch-setup.exe"
    $SetupOut = Join-Path $ResolvedOut $SetupName
    if (Test-Path -LiteralPath $SetupOut) {
        Remove-Item -LiteralPath $SetupOut -Force
    }

    & $IsccPath `
        "/DMyAppVersion=$ResolvedVersion" `
        "/DMyAppNumericVersion=$NumericVersion" `
        "/DMyAppArch=$Arch" `
        "/DMyStageDir=$StageDir" `
        "/DMyOutputDir=$ResolvedOut" `
        "/DMySetupIcon=$IconPath" `
        $IssPath
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compilation failed with exit code $LASTEXITCODE"
    }
    if (-not (Test-Path -LiteralPath $SetupOut)) {
        throw "Expected installer was not produced: $SetupOut"
    }

    # 3. Sign the generated setup wizard executable as well when a certificate is configured.
    if ($SignToolPath) {
        Invoke-AuthenticodeSign -SignToolPath $SignToolPath -TargetPath $SetupOut
    }

    # 4. Write SHA-256 checksums for both the setup installer and the portable executable.
    $ChecksumsPath = Join-Path $ResolvedOut "SHA256SUMS-windows-$Arch.txt"
    $Lines = foreach ($FileName in @($SetupName, $ExeName)) {
        $Full = Join-Path $ResolvedOut $FileName
        $Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Full).Hash.ToLowerInvariant()
        "$Hash  $FileName"
    }
    Set-Content -LiteralPath $ChecksumsPath -Value $Lines -Encoding Ascii
}
finally {
    if (Test-Path -LiteralPath $StageDir) {
        Remove-Item -LiteralPath $StageDir -Recurse -Force
    }
}
