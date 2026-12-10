<#
.SYNOPSIS
    Live-reload dev loop for the native GPUI client (src/ui/gpui).
.DESCRIPTION
    The GPUI counterpart of 'cargo tauri dev': builds fancy-gpui, starts it,
    and on every change under src/ or config/ rebuilds and restarts it.

    Everything the view shows (icons, fonts, locales, themes) is compiled
    in, so every change is a rebuild. The watcher is deliberately broad and
    lets cargo decide: the app restarts only when the binary really changed.

    The app runs from a copy of the exe (target/<profile>/gpui-dev/), so
    cargo can relink while the old window stays up; a failed build leaves
    the running app alone.

    Keys while running:  r = rebuild and restart   q = quit
.EXAMPLE
    .\scripts\gpui-dev.ps1                 # real engine, debug build
.EXAMPLE
    .\scripts\gpui-dev.ps1 -Demo           # in-memory demo engine
.EXAMPLE
    .\scripts\gpui-dev.ps1 -Demo -DataDir $env:TEMP\gpui-dev   # throwaway data
.EXAMPLE
    $env:FANCY_GPUI_OPEN = 'settings:appearance'; .\scripts\gpui-dev.ps1 -Demo
    # any FANCY_GPUI_* variable set beforehand reaches every restart
#>
param(
    # Build with the release profile (slow: thin LTO, one codegen unit; and
    # a release build has no console, so its log goes to the data dir only).
    [switch]$Release,
    # FANCY_GPUI_ENGINE=demo: the engine that exists only in memory.
    [switch]$Demo,
    # FANCY_GPUI_DATA_DIR: keep this run's files apart from the real ones.
    [string]$DataDir,
    # Quiet time after the last change before a build starts.
    # Long enough that a multi-file save or a git checkout is one build.
    [int]$DebounceMs = 1500,
    # Extra arguments for cargo build, e.g. -CargoArgs '--features','x11'.
    [string[]]$CargoArgs = @()
)

$ErrorActionPreference = "Continue"

$repoRoot = Split-Path $PSScriptRoot -Parent
$gpuiDir  = Join-Path $repoRoot "src\ui\gpui"
$manifest = Join-Path $gpuiDir "Cargo.toml"
$profileDir = if ($Release) { "release" } else { "debug" }
$builtExe = Join-Path $gpuiDir "target\$profileDir\fancy-gpui.exe"
$runDir   = Join-Path $gpuiDir "target\$profileDir\gpui-dev"
$runExe   = Join-Path $runDir "fancy-gpui.exe"

# Changes under these directories are watched...
$watchRoots = @(
    (Join-Path $repoRoot "src"),
    (Join-Path $repoRoot "config")
)
# ...except inside these path parts (build output, the web UI's packages,
# the Qt view, which fancy-gpui never builds).
$ignoreParts = @(
    "\target\", "\node_modules\", "\.git\", "\dist\", "\gen\",
    "\src\ui\qt6\", "\.vite\"
)
$watchExtensions = @(
    ".rs", ".toml", ".lock", ".json", ".svg", ".ttf", ".otf",
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".rc", ".css"
)

function Write-Tag {
    param([string]$Tag, [ConsoleColor]$Color, [string]$Message)
    $time = Get-Date -Format "HH:mm:ss"
    Write-Host "$time " -ForegroundColor DarkGray -NoNewline
    Write-Host "[$Tag] " -ForegroundColor $Color -NoNewline
    Write-Host $Message
}

function Test-Ignored {
    param([string]$Path)
    foreach ($part in $ignoreParts) {
        if ($Path.IndexOf($part, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
    }
    return $false
}

function Test-Relevant {
    param([string]$Path)
    if (Test-Ignored $Path) { return $false }
    $ext = [System.IO.Path]::GetExtension($Path)
    return $watchExtensions -contains $ext.ToLowerInvariant()
}

# What each watched file held when last seen. A file counts as changed only
# when its content did: git, formatters and editors rewrite files with the
# same bytes, which would otherwise start a build each time.
$script:hashes = @{}
$script:md5 = [System.Security.Cryptography.MD5]::Create()

function Get-ContentHash {
    param([string]$Path)
    try {
        $bytes = [System.IO.File]::ReadAllBytes($Path)
        return [BitConverter]::ToString($script:md5.ComputeHash($bytes))
    } catch {
        return $null   # being written right now: its next event settles it
    }
}

# Walks the roots without descending into ignored directories (target/ alone
# holds hundreds of thousands of files).
function Initialize-Hashes {
    $stack = New-Object System.Collections.Stack
    foreach ($root in $watchRoots) { if (Test-Path $root) { $stack.Push($root) } }
    while ($stack.Count -gt 0) {
        $dir = $stack.Pop()
        foreach ($sub in [System.IO.Directory]::EnumerateDirectories($dir)) {
            if (Test-Ignored ($sub + "\")) { continue }
            $stack.Push($sub)
        }
        foreach ($file in [System.IO.Directory]::EnumerateFiles($dir)) {
            if (Test-Relevant $file) { $script:hashes[$file] = Get-ContentHash $file }
        }
    }
}

function Test-ContentChanged {
    param([string]$Path)
    if (-not [System.IO.File]::Exists($Path)) {
        if ($script:hashes.ContainsKey($Path)) { $script:hashes.Remove($Path); return $true }
        return $false
    }
    $hash = Get-ContentHash $Path
    if ($null -eq $hash) { return $false }
    if ($script:hashes[$Path] -eq $hash) { return $false }
    $script:hashes[$Path] = $hash
    return $true
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Tag "ERR" Red "cargo not found. Is Rust installed?"
    exit 1
}

if ($Demo)    { $env:FANCY_GPUI_ENGINE = "demo" }
if ($DataDir) { $env:FANCY_GPUI_DATA_DIR = $DataDir }

$script:app = $null
$script:launchedStamp = $null

function Stop-App {
    if ($script:app -and -not $script:app.HasExited) {
        Write-Tag "APP" Magenta "Stopping (pid $($script:app.Id))"
        try { $script:app.Kill(); $null = $script:app.WaitForExit(5000) } catch {}
    }
    $script:app = $null
}

function Start-App {
    Stop-App
    if (-not (Test-Path $runDir)) { $null = New-Item -ItemType Directory -Force $runDir }
    Copy-Item -Force $builtExe $runExe
    $script:launchedStamp = (Get-Item $builtExe).LastWriteTimeUtc
    $script:app = Start-Process -FilePath $runExe -WorkingDirectory $gpuiDir `
        -NoNewWindow -PassThru
    Write-Tag "APP" Magenta "Started (pid $($script:app.Id))"
}

# Returns $true when the build succeeded.
function Invoke-Build {
    $cargoArgv = @("build", "--manifest-path", $manifest)
    if ($Release) { $cargoArgv += "--release" }
    $cargoArgv += $CargoArgs
    Write-Tag "BUILD" Cyan "cargo $($cargoArgv -join ' ')"
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & cargo @cargoArgv | Out-Host
    $ok = ($LASTEXITCODE -eq 0)
    $secs = [math]::Round($sw.Elapsed.TotalSeconds, 1)
    if ($ok) { Write-Tag "BUILD" Green "OK in ${secs}s" }
    else     { Write-Tag "BUILD" Red "Failed after ${secs}s; the running app (if any) is left alone" }
    return $ok
}

function Update-App {
    param([switch]$Force)
    if (-not (Invoke-Build)) { return }
    $stamp = (Get-Item $builtExe).LastWriteTimeUtc
    $running = $script:app -and -not $script:app.HasExited
    if ($Force -or -not $running -or $stamp -ne $script:launchedStamp) {
        Start-App
    } else {
        Write-Tag "WATCH" DarkGray "Binary unchanged; app keeps running"
    }
}

# -------------------------------------------------------------------
# Watchers
# -------------------------------------------------------------------
$watchers = @()
$sourceIds = @()
$i = 0
foreach ($root in $watchRoots) {
    if (-not (Test-Path $root)) { continue }
    $w = New-Object System.IO.FileSystemWatcher $root
    $w.IncludeSubdirectories = $true
    $w.NotifyFilter = [System.IO.NotifyFilters]'FileName, LastWrite, DirectoryName'
    $w.InternalBufferSize = 65536
    foreach ($evName in @("Changed", "Created", "Deleted", "Renamed")) {
        $id = "gpui-dev-$i-$evName"
        $null = Register-ObjectEvent -InputObject $w -EventName $evName -SourceIdentifier $id
        $sourceIds += $id
    }
    $w.EnableRaisingEvents = $true
    $watchers += $w
    $i++
}

$keysAvailable = $true
try { $null = [Console]::KeyAvailable } catch { $keysAvailable = $false }

try {
    Write-Tag "DEV" Cyan "Watching $($watchRoots -join ', ')"
    if ($keysAvailable) { Write-Tag "DEV" Cyan "Keys: r = rebuild and restart, p = pause/resume watching, q = quit" }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    Initialize-Hashes
    Write-Tag "DEV" Cyan "Hashed $($script:hashes.Count) files in $([math]::Round($sw.Elapsed.TotalSeconds, 1))s"
    Update-App -Force

    $changed = New-Object System.Collections.Generic.List[string]
    $lastChange = [DateTime]::MinValue
    $appWasRunning = $true
    $paused = $false

    while ($true) {
        Start-Sleep -Milliseconds 150

        foreach ($ev in @(Get-Event)) {
            if ($sourceIds -notcontains $ev.SourceIdentifier) { continue }
            $paths = @($ev.SourceEventArgs.FullPath)
            if ($ev.SourceEventArgs -is [System.IO.RenamedEventArgs]) { $paths += $ev.SourceEventArgs.OldFullPath }
            Remove-Event -EventIdentifier $ev.EventIdentifier
            foreach ($path in $paths) {
                if ($path -and (Test-Relevant $path) -and (Test-ContentChanged $path)) {
                    $rel = $path.Substring($repoRoot.Length).TrimStart('\')
                    if (-not $changed.Contains($rel)) { $changed.Add($rel) }
                    $lastChange = Get-Date
                }
            }
        }

        if ($keysAvailable) {
            while ([Console]::KeyAvailable) {
                $key = [Console]::ReadKey($true)
                switch ($key.KeyChar) {
                    'r' { Write-Tag "DEV" Cyan "Rebuild requested"; $changed.Clear(); Update-App -Force }
                    'p' {
                        $paused = -not $paused
                        if ($paused) { Write-Tag "DEV" Yellow "Paused: changes are collected, nothing builds ('p' resumes, 'r' builds now)" }
                        else         { Write-Tag "DEV" Cyan "Resumed" }
                    }
                    'q' { return }
                }
            }
        }

        if (-not $paused -and $changed.Count -gt 0 -and
            ((Get-Date) - $lastChange).TotalMilliseconds -ge $DebounceMs) {
            $shown = ($changed | Select-Object -First 5) -join ", "
            if ($changed.Count -gt 5) { $shown += " and $($changed.Count - 5) more" }
            Write-Tag "WATCH" Yellow "Changed: $shown"
            $changed.Clear()
            Update-App
        }

        $running = $script:app -and -not $script:app.HasExited
        if ($appWasRunning -and -not $running -and $script:app) {
            Write-Tag "APP" Magenta "Exited (code $($script:app.ExitCode)); next change or 'r' starts it again"
        }
        $appWasRunning = $running
    }
}
finally {
    Stop-App
    foreach ($id in $sourceIds) { Unregister-Event -SourceIdentifier $id -ErrorAction SilentlyContinue }
    Get-Event | Where-Object { $sourceIds -contains $_.SourceIdentifier } | Remove-Event
    foreach ($w in $watchers) { $w.EnableRaisingEvents = $false; $w.Dispose() }
    Write-Tag "DEV" Cyan "Stopped"
}
