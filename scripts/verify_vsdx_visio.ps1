param(
    [Parameter(Mandatory = $true)]
    [string]$VsdxPath,

    [string]$ExportPngPath = "",

    [int]$MinShapes = 1,

    [int]$MinConnects = 0
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $VsdxPath)) {
    throw "VSDX file not found: $VsdxPath"
}

$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("flowchart-visio-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null
$localVsdx = Join-Path $tempDir ([System.IO.Path]::GetFileName($VsdxPath))
[System.IO.File]::WriteAllBytes($localVsdx, [System.IO.File]::ReadAllBytes($VsdxPath))
Unblock-File -LiteralPath $localVsdx -ErrorAction SilentlyContinue

$visio = $null
$doc = $null
$startedNew = $false

try {
    try {
        $visio = New-Object -ComObject Visio.InvisibleApp
        $startedNew = $true
    } catch {
        throw "Microsoft Visio COM automation (Visio.InvisibleApp) is not available: $($_.Exception.Message)"
    }

    # Prevent modal prompts from blocking non-interactive automation.
    $visio.AlertResponse = 1

    # visOpenRO (2) | visOpenDontList (128) | visOpenNoWorkspace (256) | visOpenMacrosDisabled (1024)
    $openFlags = 2 -bor 128 -bor 256 -bor 1024
    $doc = $visio.Documents.OpenEx($localVsdx, $openFlags)

    $pageCount = $doc.Pages.Count
    if ($pageCount -lt 1) {
        throw "Expected at least 1 page in Visio document, found $pageCount"
    }

    $page = $doc.Pages.Item(1)
    $shapeCount = $page.Shapes.Count
    $connectCount = $page.Connects.Count

    if ($shapeCount -lt $MinShapes) {
        throw "Expected at least $MinShapes shapes on page 1, found $shapeCount"
    }
    if ($connectCount -lt $MinConnects) {
        throw "Expected at least $MinConnects connects on page 1, found $connectCount"
    }

    if ($ExportPngPath -ne "") {
        $localPng = Join-Path $tempDir "page1.png"
        $page.Export($localPng)
        $destDir = Split-Path -Parent $ExportPngPath
        if ($destDir -and -not (Test-Path -LiteralPath $destDir)) {
            New-Item -ItemType Directory -Path $destDir -Force | Out-Null
        }
        [System.IO.File]::WriteAllBytes($ExportPngPath, [System.IO.File]::ReadAllBytes($localPng))
    }

    Write-Output "Visio COM check PASSED: pages=$pageCount shapes=$shapeCount connects=$connectCount file=$VsdxPath"
} finally {
    if ($null -ne $doc) {
        try {
            $doc.Saved = $true
            $doc.Close()
        } catch {
            # Ignore close errors during cleanup
        }
    }
    if ($null -ne $visio -and $startedNew) {
        try {
            if ($visio.Documents.Count -eq 0) {
                $visio.Quit()
            }
        } catch {
            # Ignore quit errors during cleanup
        }
    }
    if ($null -ne $doc) {
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc)
    }
    if ($null -ne $visio) {
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($visio)
    }
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
