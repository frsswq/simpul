param(
    [Parameter(Mandatory = $true)]
    [string]$VsdxPath,

    [string]$ExportPngPath = "",

    [int]$MinShapes = 1,

    [int]$MinConnects = 0,

    [int]$MinPages = 1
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
    if ($pageCount -lt $MinPages) {
        throw "Expected at least $MinPages page(s) in Visio document, found $pageCount"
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

    $tol = 0.05
    $layoutErrors = @()

    function Check-PageGeometry($targetPage, $phase) {
        $pw = $targetPage.PageSheet.CellsU("PageWidth").ResultIU
        $ph = $targetPage.PageSheet.CellsU("PageHeight").ResultIU

        $laneCount = 0
        $dividerCount = 0
        $topLaneTop = -1.0
        $titleBorderBottom = -1.0

        foreach ($s in $targetPage.Shapes) {
            $m = if ($s.Master) { $s.Master.NameU } else { "" }
            $w = $s.CellsU("Width").ResultIU
            $h = $s.CellsU("Height").ResultIU
            $role = if ($s.CellExistsU("Prop.SimpulRole", 0)) { $s.CellsU("Prop.SimpulRole").ResultStr("") } else { "" }

            if ($m -eq "CFF Container") {
                $body = $s.Shapes.Item(1)
                $title = $s.Shapes.Item(2)
                $bw = $body.CellsU("Width").ResultIU
                $bh = $body.CellsU("Height").ResultIU
                $tw = $title.CellsU("Width").ResultIU
                $ty = $title.CellsU("PinY").ResultIU
                $th = $title.CellsU("Height").ResultIU
                if ([Math]::Abs($bw - $w) -gt $tol -or [Math]::Abs($bh - $h) -gt $tol) {
                    $script:layoutErrors += "[$phase] CFF body ($bw x $bh) != container ($w x $h)"
                }
                if ([Math]::Abs($tw - $w) -gt $tol) {
                    $script:layoutErrors += "[$phase] CFF title width ($tw) != container width ($w)"
                }
                if ([Math]::Abs($ty - ($h - $th / 2.0)) -gt $tol) {
                    $script:layoutErrors += "[$phase] CFF title PinY ($ty) != top ($($h - $th / 2.0))"
                }
                if (($pw - $w) -lt 0.40 -or ($ph - $h) -lt 0.40) {
                    $script:layoutErrors += "[$phase] Page ($pw x $ph) missing 0.25in outer margin around CFF ($w x $h)"
                }
                $flowId = $s.CellsU("Prop.SimpulFlowId").ResultStr("")
                if ($flowId -eq "0" -or $flowId -eq "") {
                    $script:layoutErrors += "[$phase] CFF Prop.SimpulFlowId corrupted: '$flowId'"
                }
            } elseif ($m -eq "Swimlane") {
                $laneCount += 1
                $laneTop = $s.CellsU("PinY").ResultIU + $h / 2.0
                if ($laneTop -gt $topLaneTop) { $topLaneTop = $laneTop }
                $body = $s.Shapes.Item(1)
                $hdr = $s.Shapes.Item(2)
                $bw = $body.CellsU("Width").ResultIU
                $bh = $body.CellsU("Height").ResultIU
                $hw = $hdr.CellsU("Width").ResultIU
                $hh = $hdr.CellsU("Height").ResultIU
                $hpx = $hdr.CellsU("PinX").ResultIU
                if ([Math]::Abs($bw - $w) -gt $tol -or [Math]::Abs($bh - $h) -gt $tol) {
                    $script:layoutErrors += "[$phase] Swimlane $($s.ID) body ($bw x $bh) != lane ($w x $h)"
                }
                if ($body.CellsU("LinePattern").ResultIU -ne 1) {
                    $script:layoutErrors += "[$phase] Swimlane $($s.ID) body LinePattern != 1 (missing outer border)"
                }
                if ([Math]::Abs($hw - $h) -gt $tol) {
                    $script:layoutErrors += "[$phase] Swimlane $($s.ID) header length ($hw) != lane height ($h)"
                }
                if ([Math]::Abs($hpx - $hh / 2.0) -gt $tol) {
                    $script:layoutErrors += "[$phase] Swimlane $($s.ID) header PinX ($hpx) != headerWidth/2 ($($hh / 2.0))"
                }
            } elseif ($m -in @("Process", "Decision", "Subprocess", "Start/End", "Document")) {
                $l = 0.0; $b = 0.0; $r = 0.0; $t = 0.0
                # visBBoxExtents (4) measures actual drawn geometry extents, not just Width/Height cells.
                $s.BoundingBox(4, [ref]$l, [ref]$b, [ref]$r, [ref]$t)
                $bbw = $r - $l
                $bbh = $t - $b
                if ([Math]::Abs($bbw - $w) -gt $tol -or [Math]::Abs($bbh - $h) -gt $tol) {
                    $script:layoutErrors += "[$phase] Shape $($s.ID) ($m) geometry extents ($bbw x $bbh) != Width/Height ($w x $h)"
                }
            } elseif ($role -eq "lane-divider") {
                $dividerCount += 1
                if ($s.CellsU("LinePattern").ResultIU -ne 2) {
                    $script:layoutErrors += "[$phase] lane-divider $($s.ID) LinePattern != 2 (not dashed)"
                }
            } elseif ($role -eq "title-border") {
                if ($s.CellsU("LinePattern").ResultIU -ne 1) {
                    $script:layoutErrors += "[$phase] title-border $($s.ID) LinePattern != 1"
                }
                $titleBorderBottom = $s.CellsU("PinY").ResultIU - $h / 2.0
            } elseif ($role -eq "number") {
                if ($s.CellsU("FillPattern").ResultIU -ne 1) {
                    $script:layoutErrors += "[$phase] number badge $($s.ID) FillPattern != 1 (not opaque white)"
                }
            }
        }

        if ($dividerCount -ne $laneCount) {
            $script:layoutErrors += "[$phase] Expected $laneCount lane-divider shapes, found $dividerCount"
        }
        if ($titleBorderBottom -lt 0 -or $topLaneTop -lt 0) {
            $script:layoutErrors += "[$phase] Missing title-border or Swimlane for header-gap check"
        } elseif (($titleBorderBottom - $topLaneTop) -lt 0.08) {
            $script:layoutErrors += "[$phase] Title bar gap above lane 1 too small: $($titleBorderBottom - $topLaneTop) in"
        }
    }

    for ($pi = 1; $pi -le $pageCount; $pi++) {
        $p = $doc.Pages.Item($pi)
        Check-PageGeometry $p "page${pi}-on-open"
    }

    if ($ExportPngPath -ne "") {
        $destDir = Split-Path -Parent $ExportPngPath
        if ($destDir -and -not (Test-Path -LiteralPath $destDir)) {
            New-Item -ItemType Directory -Path $destDir -Force | Out-Null
        }
        for ($pi = 1; $pi -le $pageCount; $pi++) {
            $p = $doc.Pages.Item($pi)
            $outPng = if ($pi -eq 1) {
                $ExportPngPath
            } else {
                $ExportPngPath -replace '\.png$', "_p${pi}.png"
            }
            if (Test-Path -LiteralPath $outPng) {
                Remove-Item -LiteralPath $outPng -Force
            }
            $p.Export($outPng)
        }
    }

    # Verify master shapes and containers keep their exact sizes after Visio recalculation.
    for ($pi = 1; $pi -le $pageCount; $pi++) {
        $p = $doc.Pages.Item($pi)
        $origSizes = @{}
        foreach ($s in $p.Shapes) {
            $m = if ($s.Master) { $s.Master.NameU } else { "" }
            if ($m -in @("CFF Container", "Swimlane", "Process", "Decision", "Subprocess", "Start/End", "Document")) {
                $origSizes[$s.ID] = @($s.CellsU("Width").ResultIU, $s.CellsU("Height").ResultIU, $m)
            }
        }
        foreach ($s in $p.Shapes) {
            $s.CellsU("Width").Trigger()
            $s.CellsU("Height").Trigger()
            foreach ($sub in $s.Shapes) {
                $sub.CellsU("Width").Trigger()
                $sub.CellsU("Height").Trigger()
            }
        }
        foreach ($id in $origSizes.Keys) {
            $s = $p.Shapes.ItemFromID($id)
            $ow = $origSizes[$id][0]; $oh = $origSizes[$id][1]; $m = $origSizes[$id][2]
            $nw = $s.CellsU("Width").ResultIU; $nh = $s.CellsU("Height").ResultIU
            if ([Math]::Abs($nw - $ow) -gt $tol -or [Math]::Abs($nh - $oh) -gt $tol) {
                $layoutErrors += "[page${pi}-post-recalc] Shape $id ($m) resized from ($ow x $oh) to ($nw x $nh)"
            }
        }
        Check-PageGeometry $p "page${pi}-post-recalc"
    }

    if ($layoutErrors.Count -gt 0) {
        throw "Visio layout check failed ($($layoutErrors.Count) errors):`n$($layoutErrors -join "`n")"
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
