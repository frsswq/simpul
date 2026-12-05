param(
    [string]$OutDir = "",
    [int]$Fps = 15,
    [int]$PollMs = 200,
    [int]$DurationSec = 0,
    [switch]$NoVideo,
    [switch]$NoSaveVsdx
)

$ErrorActionPreference = "Stop"

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public struct VISIO_RECT {
    public int Left;
    public int Top;
    public int Right;
    public int Bottom;
}

public static class VisioRecWinApi {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out VISIO_RECT lpRect);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int nIndex);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out VISIO_RECT pvAttribute, int cbAttribute);
}
"@

[void][VisioRecWinApi]::SetProcessDPIAware()

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $OutDir = Join-Path ([System.IO.Path]::GetTempPath()) ("visio-ref\session-" + $stamp)
}
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

$tracePath = Join-Path $OutDir "trace.jsonl"
$videoPath = Join-Path $OutDir "visio_capture.mp4"
$summaryPath = Join-Path $OutDir "session_summary.json"
$ffmpegLogPath = Join-Path $OutDir "ffmpeg.log"

function Round-Num([double]$v) {
    return [math]::Round($v, 4)
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Write-JsonLine([string]$Path, [hashtable]$Obj) {
    $json = $Obj | ConvertTo-Json -Depth 10 -Compress
    [System.IO.File]::AppendAllText($Path, $json + [Environment]::NewLine, $utf8NoBom)
}

function Get-CaptureBounds([IntPtr]$Hwnd) {
    $vx = [VisioRecWinApi]::GetSystemMetrics(76)
    $vy = [VisioRecWinApi]::GetSystemMetrics(77)
    $vw = [VisioRecWinApi]::GetSystemMetrics(78)
    $vh = [VisioRecWinApi]::GetSystemMetrics(79)
    $vRight = $vx + $vw
    $vBottom = $vy + $vh

    $r = New-Object VISIO_RECT
    $ok = $false
    if ($Hwnd -ne [IntPtr]::Zero) {
        $hr = [VisioRecWinApi]::DwmGetWindowAttribute($Hwnd, 9, [ref]$r, [System.Runtime.InteropServices.Marshal]::SizeOf($r))
        if ($hr -eq 0 -and ($r.Right - $r.Left) -gt 100 -and ($r.Bottom - $r.Top) -gt 100) {
            $ok = $true
        } elseif ([VisioRecWinApi]::GetWindowRect($Hwnd, [ref]$r) -and ($r.Right - $r.Left) -gt 100 -and ($r.Bottom - $r.Top) -gt 100) {
            $ok = $true
        }
    }

    if (-not $ok) {
        $x = $vx; $y = $vy; $w = $vw; $h = $vh
    } else {
        $x = [math]::Max($vx, $r.Left)
        $y = [math]::Max($vy, $r.Top)
        $right = [math]::Min($vRight, $r.Right)
        $bottom = [math]::Min($vBottom, $r.Bottom)
        $w = [math]::Max(2, $right - $x)
        $h = [math]::Max(2, $bottom - $y)
    }

    # Ensure even dimensions for yuv420p / libx264
    $w = $w - ($w % 2)
    $h = $h - ($h % 2)
    return @{ x = $x; y = $y; w = $w; h = $h }
}

function Get-VisioSnapshot($Visio) {
    $doc = $Visio.ActiveDocument
    $page = $Visio.ActivePage
    $win = $Visio.ActiveWindow
    if ($null -eq $doc -or $null -eq $page) {
        return $null
    }

    $ps = $page.PageSheet
    $zoom = 1.0
    $viewRect = $null
    if ($null -ne $win) {
        try { $zoom = Round-Num $win.Zoom } catch {}
        try {
            $vl = 0.0; $vt = 0.0; $vw = 0.0; $vh = 0.0
            $win.GetViewRect([ref]$vl, [ref]$vt, [ref]$vw, [ref]$vh)
            $viewRect = @{
                left   = Round-Num $vl
                top    = Round-Num $vt
                width  = Round-Num $vw
                height = Round-Num $vh
            }
        } catch {}
    }

    $selIds = New-Object System.Collections.ArrayList
    $selItems = New-Object System.Collections.ArrayList
    if ($null -ne $win -and $null -ne $win.Selection) {
        try {
            foreach ($s in $win.Selection) {
                [void]$selIds.Add([int]$s.ID)
                $m = if ($s.Master) { $s.Master.NameU } else { "" }
                [void]$selItems.Add(@{
                    id     = [int]$s.ID
                    name   = $s.NameU
                    master = $m
                    text   = ($s.Text -replace "\r|\n", " ").Trim()
                })
            }
        } catch {}
    }

    $shapes = @{}
    foreach ($s in $page.Shapes) {
        $id = [int]$s.ID
        $idKey = "$id"
        $m = if ($s.Master) { $s.Master.NameU } else { "" }
        $struct = ""
        try {
            if ($s.CellExistsU("User.msvStructureType", 0)) {
                $struct = $s.CellsU("User.msvStructureType").ResultStr("")
            }
        } catch {}

        $oneD = ($s.OneD -ne 0)
        $item = [ordered]@{
            id     = $id
            name   = $s.NameU
            master = $m
            struct = $struct
            oneD   = $oneD
            pinX   = Round-Num $s.CellsU("PinX").ResultIU
            pinY   = Round-Num $s.CellsU("PinY").ResultIU
            width  = Round-Num $s.CellsU("Width").ResultIU
            height = Round-Num $s.CellsU("Height").ResultIU
            text   = ($s.Text -replace "\r|\n", " ").Trim()
        }

        if ($struct -eq "Container" -or $struct -eq "List") {
            try {
                $mIds = @($s.ContainerProperties.GetMemberShapes(0) | ForEach-Object { [int]$_ } | Sort-Object)
                $item["members"] = $mIds
            } catch {
                $item["members"] = @()
            }
        }

        if ($oneD) {
            try {
                $item["beginX"] = Round-Num $s.CellsU("BeginX").ResultIU
                $item["beginY"] = Round-Num $s.CellsU("BeginY").ResultIU
                $item["endX"]   = Round-Num $s.CellsU("EndX").ResultIU
                $item["endY"]   = Round-Num $s.CellsU("EndY").ResultIU
            } catch {}
            try {
                # Geometry 1 section = 10 (visSectionFirstComponent)
                if ($s.SectionExists(10, 0)) {
                    $rc = $s.RowCount(10)
                    $pts = New-Object System.Collections.ArrayList
                    for ($r = 1; $r -lt $rc; $r++) {
                        $gx = Round-Num $s.CellsSRC(10, $r, 0).ResultIU
                        $gy = Round-Num $s.CellsSRC(10, $r, 1).ResultIU
                        [void]$pts.Add(@($gx, $gy))
                    }
                    $item["geomLocal"] = @($pts)
                }
            } catch {}
        }

        $shapes[$idKey] = $item
    }

    $connects = New-Object System.Collections.ArrayList
    foreach ($c in $page.Connects) {
        try {
            [void]$connects.Add([ordered]@{
                fromId   = [int]$c.FromSheet.ID
                fromName = $c.FromSheet.NameU
                fromCell = $c.FromCell.Name
                toId     = [int]$c.ToSheet.ID
                toName   = $c.ToSheet.NameU
                toCell   = $c.ToCell.Name
            })
        } catch {}
    }

    return [ordered]@{
        docName    = $doc.Name
        pageName   = $page.Name
        pageWidth  = Round-Num $ps.CellsU("PageWidth").ResultIU
        pageHeight = Round-Num $ps.CellsU("PageHeight").ResultIU
        autoSize   = [bool]$page.AutoSize
        zoom       = $zoom
        viewRect   = $viewRect
        selIds     = @($selIds)
        selection  = @($selItems)
        shapes     = $shapes
        connects   = @($connects)
    }
}

function Compare-Snapshots($Prev, $Curr) {
    $diff = [ordered]@{}

    $pageChanges = [ordered]@{}
    foreach ($k in @("docName", "pageName", "pageWidth", "pageHeight", "autoSize", "zoom")) {
        if ("$($Prev[$k])" -ne "$($Curr[$k])") {
            $pageChanges[$k] = @{ before = $Prev[$k]; after = $Curr[$k] }
        }
    }
    if ($pageChanges.Count -gt 0) { $diff["page"] = $pageChanges }

    $prevSelKey = ($Prev.selIds -join ",")
    $currSelKey = ($Curr.selIds -join ",")
    if ($prevSelKey -ne $currSelKey) {
        $diff["selection"] = @{
            beforeIds = $Prev.selIds
            after     = $Curr.selection
        }
    }

    $added = New-Object System.Collections.ArrayList
    $removed = New-Object System.Collections.ArrayList
    $changed = New-Object System.Collections.ArrayList

    foreach ($k in $Curr.shapes.Keys) {
        if (-not $Prev.shapes.ContainsKey($k)) {
            [void]$added.Add($Curr.shapes[$k])
        } else {
            $a = $Prev.shapes[$k]
            $b = $Curr.shapes[$k]
            $ch = [ordered]@{}
            foreach ($f in @("pinX", "pinY", "width", "height", "text", "beginX", "beginY", "endX", "endY")) {
                if ($a.Contains($f) -or $b.Contains($f)) {
                    if ("$($a[$f])" -ne "$($b[$f])") {
                        $ch[$f] = @{ before = $a[$f]; after = $b[$f] }
                    }
                }
            }
            if ($a.Contains("members") -or $b.Contains("members")) {
                $am = ($a["members"] -join ",")
                $bm = ($b["members"] -join ",")
                if ($am -ne $bm) {
                    $ch["members"] = @{ before = $a["members"]; after = $b["members"] }
                }
            }
            if ($a.Contains("geomLocal") -or $b.Contains("geomLocal")) {
                $ag = ($a["geomLocal"] | ConvertTo-Json -Depth 4 -Compress)
                $bg = ($b["geomLocal"] | ConvertTo-Json -Depth 4 -Compress)
                if ($ag -ne $bg) {
                    $ch["geomLocal"] = @{ before = $a["geomLocal"]; after = $b["geomLocal"] }
                }
            }
            if ($ch.Count -gt 0) {
                [void]$changed.Add([ordered]@{
                    id      = $b.id
                    name    = $b.name
                    master  = $b.master
                    changes = $ch
                })
            }
        }
    }

    foreach ($k in $Prev.shapes.Keys) {
        if (-not $Curr.shapes.ContainsKey($k)) {
            [void]$removed.Add($Prev.shapes[$k])
        }
    }

    if ($added.Count -gt 0)   { $diff["added"] = @($added) }
    if ($removed.Count -gt 0) { $diff["removed"] = @($removed) }
    if ($changed.Count -gt 0) { $diff["changed"] = @($changed) }

    $prevConnJson = ($Prev.connects | ConvertTo-Json -Depth 5 -Compress)
    $currConnJson = ($Curr.connects | ConvertTo-Json -Depth 5 -Compress)
    if ($prevConnJson -ne $currConnJson) {
        $diff["connects"] = $Curr.connects
    }

    return $diff
}

# Attach to running Visio Desktop
$visio = $null
$ffmpegProc = $null
$ffmpegErrTask = $null
$eventCount = 0
$sw = [System.Diagnostics.Stopwatch]::StartNew()

try {
    try {
        $visio = [System.Runtime.InteropServices.Marshal]::GetActiveObject("Visio.Application")
    } catch {
        throw "Could not attach to a running Microsoft Visio desktop window. Open Visio with a blank/dummy Cross-Functional Flowchart first, then run this script again. ($($_.Exception.Message))"
    }

    if ($null -eq $visio.ActivePage) {
        throw "Visio is open, but no active diagram page was found. Create or open a Cross-Functional Flowchart first."
    }

    $hwnd = [IntPtr]::new([int64]$visio.WindowHandle32)
    $bounds = Get-CaptureBounds $hwnd

    Write-Host "Attached to Visio: doc=$($visio.ActiveDocument.Name), page=$($visio.ActivePage.Name), shapes=$($visio.ActivePage.Shapes.Count)"
    Write-Host "Capture region: x=$($bounds.x) y=$($bounds.y) size=$($bounds.w)x$($bounds.h) @ ${Fps}fps"
    Write-Host "Output folder : $OutDir"

    # Export initial page PNG
    $initPng = Join-Path $OutDir "initial_page.png"
    try { $visio.ActivePage.Export($initPng) } catch { Write-Warning "Initial PNG export failed: $($_.Exception.Message)" }

    $prevSnap = Get-VisioSnapshot $visio
    $sw.Restart()

    Write-JsonLine $tracePath @{
        t        = 0.0
        type     = "session_start"
        bounds   = $bounds
        fps      = $Fps
        pollMs   = $PollMs
        snapshot = $prevSnap
    }
    $eventCount++

    # Launch ffmpeg gdigrab if video is enabled
    if (-not $NoVideo) {
        $ffCmd = Get-Command ffmpeg -ErrorAction SilentlyContinue
        if ($null -eq $ffCmd) {
            throw "ffmpeg not found on Windows PATH. Re-run with -NoVideo or install ffmpeg."
        }
        $ffArgs = @(
            "-y",
            "-loglevel", "warning",
            "-f", "gdigrab",
            "-framerate", "$Fps",
            "-draw_mouse", "1",
            "-offset_x", "$($bounds.x)",
            "-offset_y", "$($bounds.y)",
            "-video_size", "$($bounds.w)x$($bounds.h)",
            "-i", "desktop",
            "-threads", "2",
            "-c:v", "libx264",
            "-preset", "ultrafast",
            "-crf", "23",
            "-pix_fmt", "yuv420p",
            "`"$videoPath`""
        ) -join " "

        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $ffCmd.Source
        $psi.Arguments = $ffArgs
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true
        $psi.RedirectStandardError = $true
        $psi.RedirectStandardOutput = $false

        $ffmpegProc = New-Object System.Diagnostics.Process
        $ffmpegProc.StartInfo = $psi
        [void]$ffmpegProc.Start()
        $ffmpegErrTask = $ffmpegProc.StandardError.ReadToEndAsync()
        Write-Host "Video recording STARTED -> $videoPath"
    }

    Write-Host ""
    Write-Host "Recording live Visio session..."
    Write-Host "  Press [m] to add a labeled marker"
    Write-Host "  Press [s] to save an instant PNG snapshot"
    Write-Host "  Press [q] (or Ctrl+C) to stop cleanly"
    Write-Host ""

    $inBusyState = $false
    $snapIdx = 0
    $stopRequested = $false

    while (-not $stopRequested) {
        $elapsed = Round-Num $sw.Elapsed.TotalSeconds
        if ($DurationSec -gt 0 -and $elapsed -ge $DurationSec) {
            $stopRequested = $true
            break
        }

        # Check keyboard commands if interactive console
        try {
            if (-not [Console]::IsInputRedirected -and [Console]::KeyAvailable) {
                $key = [Console]::ReadKey($true)
                if ($key.KeyChar -eq 'q' -or $key.KeyChar -eq 'Q') {
                    $stopRequested = $true
                    break
                } elseif ($key.KeyChar -eq 'm' -or $key.KeyChar -eq 'M') {
                    $markT = Round-Num $sw.Elapsed.TotalSeconds
                    Write-Host -NoNewline "[${markT}s] Marker label (Enter to save): "
                    $label = Read-Host
                    Write-JsonLine $tracePath @{
                        t     = $markT
                        type  = "marker"
                        label = $label
                    }
                    $eventCount++
                    Write-Host "  -> Saved marker at ${markT}s"
                } elseif ($key.KeyChar -eq 's' -or $key.KeyChar -eq 'S') {
                    $snapIdx++
                    $snapT = Round-Num $sw.Elapsed.TotalSeconds
                    $snapPng = Join-Path $OutDir ("snap_{0:D3}_{1}s.png" -f $snapIdx, ([int][math]::Floor($snapT)))
                    try {
                        $visio.ActivePage.Export($snapPng)
                        Write-JsonLine $tracePath @{
                            t        = $snapT
                            type     = "manual_snapshot"
                            png      = (Split-Path -Leaf $snapPng)
                            snapshot = $prevSnap
                        }
                        $eventCount++
                        Write-Host "  -> Saved snapshot $snapPng"
                    } catch {
                        Write-Host "  -> Snapshot skipped (Visio busy): $($_.Exception.Message)"
                    }
                }
            }
        } catch {}

        # Poll Visio COM state
        try {
            $currSnap = Get-VisioSnapshot $visio
            if ($inBusyState) {
                $inBusyState = $false
                Write-JsonLine $tracePath @{
                    t    = $elapsed
                    type = "interactive_drag_or_edit_end"
                }
                $eventCount++
            }
            if ($null -ne $currSnap -and $null -ne $prevSnap) {
                $diff = Compare-Snapshots $prevSnap $currSnap
                if ($diff.Count -gt 0) {
                    Write-JsonLine $tracePath @{
                        t    = $elapsed
                        type = "state_diff"
                        diff = $diff
                    }
                    $eventCount++
                    $tags = @($diff.Keys) -join ","
                    Write-Host ("[{0,6:N1}s] diff: {1}" -f $elapsed, $tags)
                    $prevSnap = $currSnap
                }
            }
        } catch {
            $hrHex = ""
            if ($_.Exception.HResult) {
                $hrHex = ("0x{0:X8}" -f ($_.Exception.HResult -band 0xFFFFFFFF))
            }
            if ($hrHex -eq "0x80010001" -or $_.Exception.Message -match "Call was rejected by callee") {
                if (-not $inBusyState) {
                    $inBusyState = $true
                    Write-JsonLine $tracePath @{
                        t    = $elapsed
                        type = "interactive_drag_or_edit_start"
                    }
                    $eventCount++
                    Write-Host ("[{0,6:N1}s] (Visio interactive drag/edit active...)" -f $elapsed)
                }
            } else {
                Write-JsonLine $tracePath @{
                    t       = $elapsed
                    type    = "poll_error"
                    hresult = $hrHex
                    message = $_.Exception.Message
                }
                $eventCount++
            }
        }

        Start-Sleep -Milliseconds $PollMs
    }
} finally {
    $finalElapsed = Round-Num $sw.Elapsed.TotalSeconds

    if ($null -ne $ffmpegProc) {
        try {
            if (-not $ffmpegProc.HasExited) {
                Write-Host "Stopping ffmpeg cleanly..."
                $ffmpegProc.StandardInput.WriteLine("q")
                $ffmpegProc.StandardInput.Flush()
                $ffmpegProc.StandardInput.Close()
                if (-not $ffmpegProc.WaitForExit(6000)) {
                    $ffmpegProc.Kill()
                }
            }
        } catch {}
    }

    if ($null -ne $ffmpegErrTask) {
        try {
            if ($ffmpegErrTask.Wait(2000) -and -not [string]::IsNullOrWhiteSpace($ffmpegErrTask.Result)) {
                [System.IO.File]::WriteAllText($ffmpegLogPath, $ffmpegErrTask.Result, $utf8NoBom)
            }
        } catch {}
    }

    $finalPng = Join-Path $OutDir "final_page.png"
    $finalVsdx = Join-Path $OutDir "final.vsdx"
    if ($null -ne $visio) {
        try {
            $endSnap = Get-VisioSnapshot $visio
            Write-JsonLine $tracePath @{
                t        = $finalElapsed
                type     = "session_end"
                snapshot = $endSnap
            }
            $eventCount++
        } catch {}
        try { $visio.ActivePage.Export($finalPng) } catch {}
        if (-not $NoSaveVsdx) {
            try { $visio.ActiveDocument.SaveAsEx($finalVsdx, 2) } catch {} # visSaveAsCopy = 2
        }
        try { [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($visio) } catch {}
    }

    $summary = [ordered]@{
        outDir       = $OutDir
        durationSec  = $finalElapsed
        eventCount   = $eventCount
        videoExists  = (Test-Path -LiteralPath $videoPath)
        videoBytes   = if (Test-Path -LiteralPath $videoPath) { (Get-Item -LiteralPath $videoPath).Length } else { 0 }
        tracePath    = $tracePath
        initialPng   = if (Test-Path -LiteralPath (Join-Path $OutDir "initial_page.png")) { Join-Path $OutDir "initial_page.png" } else { "" }
        finalPng     = if (Test-Path -LiteralPath $finalPng) { $finalPng } else { "" }
        finalVsdx    = if (Test-Path -LiteralPath $finalVsdx) { $finalVsdx } else { "" }
        ffmpegLog    = if (Test-Path -LiteralPath $ffmpegLogPath) { $ffmpegLogPath } else { "" }
    }
    [System.IO.File]::WriteAllText($summaryPath, ($summary | ConvertTo-Json -Depth 5), $utf8NoBom)

    Write-Host ""
    Write-Host "Recording finished (${finalElapsed}s, ${eventCount} trace events)."
    Write-Host "Artifacts saved in: $OutDir"
}

exit 0
