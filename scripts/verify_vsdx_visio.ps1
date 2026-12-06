[CmdletBinding(DefaultParameterSetName = 'Single')]
param(
    [Parameter(Mandatory = $true, ParameterSetName = 'Single')]
    [string]$VsdxPath,

    [Parameter(ParameterSetName = 'Single')]
    [string]$ExportPngPath = "",

    [Parameter(ParameterSetName = 'Single')]
    [int]$MinShapes = 1,

    [Parameter(ParameterSetName = 'Single')]
    [int]$MinConnects = 0,

    [Parameter(ParameterSetName = 'Single')]
    [int]$MinPages = 1,

    [Parameter(Mandatory = $true, ParameterSetName = 'Batch')]
    [string]$BatchJsonPath
)

$ErrorActionPreference = "Stop"

$items = New-Object 'System.Collections.Generic.List[hashtable]'
if ($PSCmdlet.ParameterSetName -eq 'Batch') {
    if (-not (Test-Path -LiteralPath $BatchJsonPath)) {
        throw "Batch JSON file not found: $BatchJsonPath"
    }
    $parsed = Get-Content -LiteralPath $BatchJsonPath -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($entry in @($parsed)) {
        if ($null -eq $entry) { continue }
        $itemPath = if ($entry.PSObject.Properties['vsdxPath'] -and $null -ne $entry.vsdxPath) { [string]$entry.vsdxPath } else { "" }
        if ($itemPath -eq "") {
            throw "Batch entry is missing required 'vsdxPath' field in $BatchJsonPath"
        }
        $items.Add(@{
            VsdxPath      = $itemPath
            ExportPngPath = if ($entry.PSObject.Properties['exportPngPath'] -and $null -ne $entry.exportPngPath) { [string]$entry.exportPngPath } else { "" }
            MinShapes     = if ($entry.PSObject.Properties['minShapes'] -and $null -ne $entry.minShapes) { [int]$entry.minShapes } else { 1 }
            MinConnects   = if ($entry.PSObject.Properties['minConnects'] -and $null -ne $entry.minConnects) { [int]$entry.minConnects } else { 0 }
            MinPages      = if ($entry.PSObject.Properties['minPages'] -and $null -ne $entry.minPages) { [int]$entry.minPages } else { 1 }
        })
    }
} else {
    $items.Add(@{
        VsdxPath      = $VsdxPath
        ExportPngPath = $ExportPngPath
        MinShapes     = $MinShapes
        MinConnects   = $MinConnects
        MinPages      = $MinPages
    })
}

if ($items.Count -eq 0) {
    throw "No VSDX fixtures specified for verification."
}

foreach ($item in $items) {
    if (-not (Test-Path -LiteralPath $item.VsdxPath)) {
        throw "VSDX file not found: $($item.VsdxPath)"
    }
}

$tol = 0.05

function Check-PageGeometry {
    param(
        $TargetPage,
        [string]$Phase,
        [System.Collections.Generic.List[string]]$LayoutErrors
    )

    $pw = $TargetPage.PageSheet.CellsU("PageWidth").ResultIU
    $ph = $TargetPage.PageSheet.CellsU("PageHeight").ResultIU

    $laneCount = 0
    $dividerCount = 0
    $opcCount = 0
    $opcRefCount = 0
    $isSplitPage = $false
    $topLaneTop = -1.0
    $titleBorderBottom = -1.0

    foreach ($s in $TargetPage.Shapes) {
        $m = if ($s.Master) { $s.Master.NameU } else { "" }
        $w = $s.CellsU("Width").ResultIU
        $h = $s.CellsU("Height").ResultIU
        $role = if ($s.CellExistsU("Prop.SimpulRole", 0)) { $s.CellsU("Prop.SimpulRole").ResultStr("") } else { "" }

        if ($m -eq "CFF Container") {
            if ($s.CellExistsU("Prop.SimpulSplitPage", 0) -and $s.CellsU("Prop.SimpulSplitPage").ResultStr("") -eq "1") {
                $isSplitPage = $true
            }
            $body = $s.Shapes.Item(1)
            $title = $s.Shapes.Item(2)
            $bw = $body.CellsU("Width").ResultIU
            $bh = $body.CellsU("Height").ResultIU
            $tw = $title.CellsU("Width").ResultIU
            $ty = $title.CellsU("PinY").ResultIU
            $th = $title.CellsU("Height").ResultIU
            if ([Math]::Abs($bw - $w) -gt $tol -or [Math]::Abs($bh - $h) -gt $tol) {
                $LayoutErrors.Add("[$Phase] CFF body ($bw x $bh) != container ($w x $h)")
            }
            if ([Math]::Abs($tw - $w) -gt $tol) {
                $LayoutErrors.Add("[$Phase] CFF title width ($tw) != container width ($w)")
            }
            if ([Math]::Abs($ty - ($h - $th / 2.0)) -gt $tol) {
                $LayoutErrors.Add("[$Phase] CFF title PinY ($ty) != top ($($h - $th / 2.0))")
            }
            if (($pw - $w) -lt 0.40 -or ($ph - $h) -lt 0.40) {
                $LayoutErrors.Add("[$Phase] Page ($pw x $ph) missing 0.25in outer margin around CFF ($w x $h)")
            }
            $flowId = $s.CellsU("Prop.SimpulFlowId").ResultStr("")
            if ($flowId -eq "0" -or $flowId -eq "") {
                $LayoutErrors.Add("[$Phase] CFF Prop.SimpulFlowId corrupted: '$flowId'")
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
                $LayoutErrors.Add("[$Phase] Swimlane $($s.ID) body ($bw x $bh) != lane ($w x $h)")
            }
            if ($body.CellsU("LinePattern").ResultIU -ne 1) {
                $LayoutErrors.Add("[$Phase] Swimlane $($s.ID) body LinePattern != 1 (missing outer border)")
            }
            if ([Math]::Abs($hw - $h) -gt $tol) {
                $LayoutErrors.Add("[$Phase] Swimlane $($s.ID) header length ($hw) != lane height ($h)")
            }
            if ([Math]::Abs($hpx - $hh / 2.0) -gt $tol) {
                $LayoutErrors.Add("[$Phase] Swimlane $($s.ID) header PinX ($hpx) != headerWidth/2 ($($hh / 2.0))")
            }
        } elseif ($m -in @("Process", "Decision", "Subprocess", "Start/End", "Document")) {
            $l = 0.0; $b = 0.0; $r = 0.0; $t = 0.0
            # visBBoxExtents (4) measures actual drawn geometry extents, not just Width/Height cells.
            $s.BoundingBox(4, [ref]$l, [ref]$b, [ref]$r, [ref]$t)
            $bbw = $r - $l
            $bbh = $t - $b
            if ([Math]::Abs($bbw - $w) -gt $tol -or [Math]::Abs($bbh - $h) -gt $tol) {
                $LayoutErrors.Add("[$Phase] Shape $($s.ID) ($m) geometry extents ($bbw x $bbh) != Width/Height ($w x $h)")
            }
        } elseif ($role -eq "lane-divider") {
            $dividerCount += 1
            if ($s.CellsU("LinePattern").ResultIU -ne 2) {
                $LayoutErrors.Add("[$Phase] lane-divider $($s.ID) LinePattern != 2 (not dashed)")
            }
        } elseif ($role -eq "title-border") {
            if ($s.CellsU("LinePattern").ResultIU -ne 1) {
                $LayoutErrors.Add("[$Phase] title-border $($s.ID) LinePattern != 1")
            }
            $titleBorderBottom = $s.CellsU("PinY").ResultIU - $h / 2.0
        } elseif ($role -eq "number") {
            if ($s.CellsU("FillPattern").ResultIU -ne 1) {
                $LayoutErrors.Add("[$Phase] number badge $($s.ID) FillPattern != 1 (not opaque white)")
            }
        } elseif ($role -eq "off-page-connector") {
            $opcCount += 1
        } elseif ($role -eq "off-page-ref") {
            $opcRefCount += 1
        }
    }

    if ($isSplitPage -and ($opcCount -lt 1 -or $opcRefCount -lt 1)) {
        $LayoutErrors.Add("[$Phase] Split page missing off-page-connector ($opcCount) or off-page-ref ($opcRefCount)")
    }

    if ($dividerCount -ne $laneCount) {
        $LayoutErrors.Add("[$Phase] Expected $laneCount lane-divider shapes, found $dividerCount")
    }
    if ($titleBorderBottom -lt 0 -or $topLaneTop -lt 0) {
        $LayoutErrors.Add("[$Phase] Missing title-border or Swimlane for header-gap check")
    } elseif (($titleBorderBottom - $topLaneTop) -lt 0.08) {
        $LayoutErrors.Add("[$Phase] Title bar gap above lane 1 too small: $($titleBorderBottom - $topLaneTop) in")
    }
}

$visio = $null
$doc = $null
$startedNew = $false
$failures = New-Object 'System.Collections.Generic.List[string]'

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

    foreach ($item in $items) {
        $itemPath = $item.VsdxPath
        $itemPng = $item.ExportPngPath
        $itemMinShapes = $item.MinShapes
        $itemMinConnects = $item.MinConnects
        $itemMinPages = $item.MinPages

        try {
            # Open the source path directly. Do not copy it to a temp file in this
            # PowerShell session: Visio blocks forever when asked to open a .vsdx that
            # was created after this same process started (reproduced on this host).
            $doc = $visio.Documents.OpenEx($itemPath, $openFlags)

            $pageCount = $doc.Pages.Count
            if ($pageCount -lt $itemMinPages) {
                throw "Expected at least $itemMinPages page(s) in Visio document, found $pageCount"
            }

            $page = $doc.Pages.Item(1)
            $shapeCount = $page.Shapes.Count
            $connectCount = $page.Connects.Count

            if ($shapeCount -lt $itemMinShapes) {
                throw "Expected at least $itemMinShapes shapes on page 1, found $shapeCount"
            }
            if ($connectCount -lt $itemMinConnects) {
                throw "Expected at least $itemMinConnects connects on page 1, found $connectCount"
            }

            $layoutErrors = New-Object 'System.Collections.Generic.List[string]'

            for ($pi = 1; $pi -le $pageCount; $pi++) {
                $p = $doc.Pages.Item($pi)
                Check-PageGeometry -TargetPage $p -Phase "page${pi}-on-open" -LayoutErrors $layoutErrors
            }

            if ($itemPng -ne "") {
                $destDir = Split-Path -Parent $itemPng
                if ($destDir -and -not (Test-Path -LiteralPath $destDir)) {
                    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
                }
                for ($pi = 1; $pi -le $pageCount; $pi++) {
                    $p = $doc.Pages.Item($pi)
                    $outPng = if ($pi -eq 1) {
                        $itemPng
                    } else {
                        $itemPng -replace '\.png$', "_p${pi}.png"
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
                        $layoutErrors.Add("[page${pi}-post-recalc] Shape $id ($m) resized from ($ow x $oh) to ($nw x $nh)")
                    }
                }
                Check-PageGeometry -TargetPage $p -Phase "page${pi}-post-recalc" -LayoutErrors $layoutErrors

                # Verify dashed lane-divider shapes dynamically follow their Swimlane when resized in Visio.
                $firstLane = $null
                foreach ($s in $p.Shapes) {
                    if ($s.Master -and $s.Master.NameU -eq "Swimlane") {
                        $firstLane = $s
                        break
                    }
                }
                if ($null -ne $firstLane) {
                    $firstDiv = $null
                    foreach ($s in $p.Shapes) {
                        $role = if ($s.CellExistsU("Prop.SimpulRole", 0)) { $s.CellsU("Prop.SimpulRole").ResultStr("") } else { "" }
                        if ($role -eq "lane-divider") {
                            $firstDiv = $s
                            break
                        }
                    }
                    if ($null -ne $firstDiv) {
                        $origH = $firstLane.CellsU("Height").ResultIU
                        $origW = $firstLane.CellsU("Width").ResultIU
                        $hdrW = $firstLane.Shapes.Item(2).CellsU("Height").ResultIU
                        $firstLane.CellsU("Height").ResultIU = $origH + 1.25
                        $firstLane.CellsU("Width").ResultIU = $origW + 1.50
                        $expectedTop = $firstLane.CellsU("PinY").ResultIU + $firstLane.CellsU("Height").ResultIU / 2.0
                        $expectedDivW = $firstLane.CellsU("Width").ResultIU - $hdrW
                        $divY = $firstDiv.CellsU("PinY").ResultIU
                        $divW = $firstDiv.CellsU("Width").ResultIU
                        if ([Math]::Abs($divY - $expectedTop) -gt $tol) {
                            $layoutErrors.Add("[page${pi}-post-resize] lane-divider PinY ($divY) did not follow resized Swimlane top ($expectedTop)")
                        }
                        if ([Math]::Abs($divW - $expectedDivW) -gt $tol) {
                            $layoutErrors.Add("[page${pi}-post-resize] lane-divider Width ($divW) did not follow resized Swimlane body width ($expectedDivW)")
                        }

                        # Verify multi-lane (cross-lane) shapes use soft formulas (no GUARD), stretch when
                        # their top/bottom swimlane resizes, and keep badge + document callouts anchored.
                        foreach ($ms in $p.Shapes) {
                            if ($ms.CellExistsU("Prop.SimpulEndLane", 0) -eq 0) { continue }
                            $endLaneVal = $ms.CellsU("Prop.SimpulEndLane").ResultStr("")
                            if ($endLaneVal -eq "") { continue }
                            $hFormula = $ms.CellsU("Height").FormulaU
                            $yFormula = $ms.CellsU("PinY").FormulaU
                            if ($hFormula -match "GUARD\(" -or $yFormula -match "GUARD\(") {
                                $layoutErrors.Add("[page${pi}-multilane] Shape $($ms.ID) formula must be soft (no GUARD): H=$hFormula Y=$yFormula")
                            }
                            $stepId = if ($ms.CellExistsU("Prop.StepId", 0)) { $ms.CellsU("Prop.StepId").ResultStr("") } else { "" }
                            $startLaneVal = if ($ms.CellExistsU("Prop.SimpulLane", 0)) { $ms.CellsU("Prop.SimpulLane").ResultStr("") } else { "" }
                            $firstLaneId = if ($firstLane.CellExistsU("Prop.LaneId", 0)) { $firstLane.CellsU("Prop.LaneId").ResultStr("") } else { "" }
                            if ($startLaneVal -eq $firstLaneId -and $origSizes.ContainsKey($ms.ID)) {
                                $prevH = $origSizes[$ms.ID][1]
                                $newH = $ms.CellsU("Height").ResultIU
                                if (($newH - $prevH) -lt 0.50) {
                                    $layoutErrors.Add("[page${pi}-multilane] Cross-lane shape $($ms.ID) ($stepId) did not stretch on Swimlane resize (was $prevH, now $newH)")
                                }
                            }
                            # Verify attached badge (top-left) and document (bottom-right) stayed anchored to the resized step.
                            $msLeft = $ms.CellsU("PinX").ResultIU - $ms.CellsU("Width").ResultIU / 2.0
                            $msRight = $ms.CellsU("PinX").ResultIU + $ms.CellsU("Width").ResultIU / 2.0
                            $msTop = $ms.CellsU("PinY").ResultIU + $ms.CellsU("Height").ResultIU / 2.0
                            $msBot = $ms.CellsU("PinY").ResultIU - $ms.CellsU("Height").ResultIU / 2.0
                            foreach ($cs in $p.Shapes) {
                                if ($cs.CellExistsU("Prop.ParentStepId", 0) -eq 0) { continue }
                                if ($cs.CellsU("Prop.ParentStepId").ResultStr("") -ne $stepId) { continue }
                                $cRole = if ($cs.CellExistsU("Prop.SimpulRole", 0)) { $cs.CellsU("Prop.SimpulRole").ResultStr("") } else { "" }
                                if ($cRole -eq "number") {
                                    $bLeft = $cs.CellsU("PinX").ResultIU - $cs.CellsU("Width").ResultIU / 2.0
                                    $bTop = $cs.CellsU("PinY").ResultIU + $cs.CellsU("Height").ResultIU / 2.0
                                    if ([Math]::Abs($bLeft - $msLeft) -gt $tol -or [Math]::Abs($bTop - $msTop) -gt $tol) {
                                        $layoutErrors.Add("[page${pi}-multilane] Number badge $($cs.ID) drifted from cross-lane shape $($ms.ID) top-left")
                                    }
                                } elseif ($cRole -eq "document") {
                                    $dPinY = $cs.CellsU("PinY").ResultIU
                                    $dLeft = $cs.CellsU("PinX").ResultIU - $cs.CellsU("Width").ResultIU / 2.0
                                    $expectedDocLeft = $msRight - $cs.CellsU("Width").ResultIU / 3.0
                                    if ([Math]::Abs($dPinY - $msBot) -gt $tol -or [Math]::Abs($dLeft - $expectedDocLeft) -gt $tol) {
                                        $layoutErrors.Add("[page${pi}-multilane] Document callout $($cs.ID) drifted from cross-lane shape $($ms.ID) bottom-right")
                                    }
                                }
                            }
                            # Verify soft formula allows manual user override in Visio.
                            $overrideTarget = $ms.CellsU("Height").ResultIU + 0.25
                            $ms.CellsU("Height").ResultIU = $overrideTarget
                            if ([Math]::Abs($ms.CellsU("Height").ResultIU - $overrideTarget) -gt $tol) {
                                $layoutErrors.Add("[page${pi}-multilane] Cross-lane shape $($ms.ID) blocked manual Height override (expected $overrideTarget, got $($ms.CellsU('Height').ResultIU))")
                            }
                        }
                    }
                }
            }

            if ($layoutErrors.Count -gt 0) {
                throw "Visio layout check failed ($($layoutErrors.Count) errors):`n$($layoutErrors -join "`n")"
            }

            Write-Output "Visio COM check PASSED: pages=$pageCount shapes=$shapeCount connects=$connectCount file=$itemPath"
        } catch {
            $failures.Add("[$itemPath] $($_.Exception.Message)")
        } finally {
            if ($null -ne $doc) {
                try {
                    $doc.Saved = $true
                    $doc.Close()
                } catch {
                    # Ignore close errors during cleanup
                }
                [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc)
                $doc = $null
            }
        }
    }

    if ($failures.Count -gt 0) {
        throw "Visio COM verification failed ($($failures.Count) fixture(s)):`n$($failures -join "`n")"
    }
} finally {
    if ($null -ne $doc) {
        try {
            $doc.Saved = $true
            $doc.Close()
        } catch {
            # Ignore close errors during cleanup
        }
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc)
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
    if ($null -ne $visio) {
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($visio)
    }
}
