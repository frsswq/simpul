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

    # Open the source path directly. Do not copy it to a temp file in this
    # PowerShell session: Visio blocks forever when asked to open a .vsdx that
    # was created after this same process started (reproduced on this host).
    $doc = $visio.Documents.OpenEx($VsdxPath, $openFlags)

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
        $destDir = Split-Path -Parent $ExportPngPath
        if ($destDir -and -not (Test-Path -LiteralPath $destDir)) {
            New-Item -ItemType Directory -Path $destDir -Force | Out-Null
        }
        if (Test-Path -LiteralPath $ExportPngPath) {
            Remove-Item -LiteralPath $ExportPngPath -Force
        }
        $page.Export($ExportPngPath)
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
}
