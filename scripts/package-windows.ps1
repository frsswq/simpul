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

if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Missing binary: $BinaryPath"
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).ProviderPath
$ResolvedVersion = Resolve-BuildVersion -RepoRoot $RepoRoot -ExplicitVersion $Version
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$ResolvedOut = (Resolve-Path -LiteralPath $OutDir).ProviderPath

$StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("simpul-stage-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

try {
    $ExeName = "simpul-$ResolvedVersion.exe"
    $ExeOut = Join-Path $ResolvedOut $ExeName
    Copy-Item -LiteralPath $BinaryPath -Destination $ExeOut -Force

    if (-not [string]::IsNullOrWhiteSpace($env:WINDOWS_CERT_PFX_PATH)) {
        if (-not (Test-Path -LiteralPath $env:WINDOWS_CERT_PFX_PATH)) {
            throw "WINDOWS_CERT_PFX_PATH is set but the file does not exist: $env:WINDOWS_CERT_PFX_PATH"
        }
        $SignToolPath = Find-SignTool
        if (-not $SignToolPath) {
            throw "A signing certificate was supplied but signtool.exe was not found. Install the Windows SDK."
        }
        & $SignToolPath sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f $env:WINDOWS_CERT_PFX_PATH /p $env:WINDOWS_CERT_PASSWORD $ExeOut
        if ($LASTEXITCODE -ne 0) {
            throw "Authenticode signing failed with exit code $LASTEXITCODE"
        }
        & $SignToolPath verify /pa $ExeOut
        if ($LASTEXITCODE -ne 0) {
            throw "Authenticode signature verification failed with exit code $LASTEXITCODE"
        }
    }

    Copy-Item -LiteralPath $ExeOut -Destination (Join-Path $StageDir "simpul.exe") -Force

    $InstallScript = @'
$ErrorActionPreference = "Stop"
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Simpul"
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
$SourceExe = Join-Path $PSScriptRoot "simpul.exe"
$TargetExe = Join-Path $InstallDir "simpul.exe"
Copy-Item -LiteralPath $SourceExe -Destination $TargetExe -Force

# Register Start Menu shortcut
$StartMenu = [Environment]::GetFolderPath("Programs")
$ShortcutPath = Join-Path $StartMenu "Simpul.lnk"
$WshShell = New-Object -ComObject WScript.Shell
$Shortcut = $WshShell.CreateShortcut($ShortcutPath)
$Shortcut.TargetPath = $TargetExe
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Description = "Simpul Swimlane Flowchart Editor"
$Shortcut.Save()

# Register per-user Open With capability for .vsdx and .drawio (no admin required)
$AppKey = "HKCU:\Software\Classes\Applications\simpul.exe\shell\open\command"
New-Item -Path $AppKey -Force | Out-Null
Set-ItemProperty -Path $AppKey -Name "(Default)" -Value "`"$TargetExe`" `"%1`""
foreach ($Ext in @(".vsdx", ".drawio")) {
    $OpenWithKey = "HKCU:\Software\Classes\$Ext\OpenWithList\simpul.exe"
    New-Item -Path $OpenWithKey -Force | Out-Null
}
Write-Host "Installed Simpul to $TargetExe and added Start Menu shortcut + Open With registration."
'@
    Set-Content -LiteralPath (Join-Path $StageDir "Install-Simpul.ps1") -Value $InstallScript -Encoding UTF8

    $FontLicense = Join-Path $RepoRoot "apps\desktop\assets\fonts\LICENSE.txt"
    if (Test-Path -LiteralPath $FontLicense) {
        Copy-Item -LiteralPath $FontLicense -Destination (Join-Path $StageDir "Inter-LICENSE.txt") -Force
    }

    $ZipName = "Simpul-$ResolvedVersion-windows-$Arch.zip"
    $ZipOut = Join-Path $ResolvedOut $ZipName
    if (Test-Path -LiteralPath $ZipOut) {
        Remove-Item -LiteralPath $ZipOut -Force
    }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipOut -CompressionLevel Optimal

    $ChecksumsPath = Join-Path $ResolvedOut "SHA256SUMS-windows-$Arch.txt"
    $Lines = foreach ($FileName in @($ExeName, $ZipName)) {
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
