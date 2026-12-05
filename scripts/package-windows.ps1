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
    Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $StageDir $ExeName) -Force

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
