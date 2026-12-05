param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    [string]$Arch = "x64"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Missing binary: $BinaryPath"
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).ProviderPath
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$ResolvedOut = (Resolve-Path -LiteralPath $OutDir).ProviderPath

$StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("simpul-stage-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

try {
    $ExeOut = Join-Path $ResolvedOut "simpul.exe"
    Copy-Item -LiteralPath $BinaryPath -Destination $ExeOut -Force
    Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $StageDir "simpul.exe") -Force

    $FontLicense = Join-Path $RepoRoot "crates\flow-app\assets\fonts\LICENSE.txt"
    if (Test-Path -LiteralPath $FontLicense) {
        Copy-Item -LiteralPath $FontLicense -Destination (Join-Path $StageDir "Inter-LICENSE.txt") -Force
    }

    $ZipName = "Simpul-windows-$Arch.zip"
    $ZipOut = Join-Path $ResolvedOut $ZipName
    if (Test-Path -LiteralPath $ZipOut) {
        Remove-Item -LiteralPath $ZipOut -Force
    }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipOut -CompressionLevel Optimal

    $ChecksumsPath = Join-Path $ResolvedOut "SHA256SUMS-windows-$Arch.txt"
    $Lines = foreach ($FileName in @("simpul.exe", $ZipName)) {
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
