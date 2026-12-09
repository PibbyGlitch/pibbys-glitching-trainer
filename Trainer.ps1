# Pibbys Glitching Trainer: puts the trainer into a larp folder, updates larp, or copies trainer edits back here.
#   -Do install   copy files\ into larp and add the hook lines (hooks.patch); safe to run again
#   -Do update    take the trainer out, pull larp's newest release, put the trainer back
#   -Do update-trainer   take the trainer out, pull the trainer's newest version, put it in
#   -Do export    copy the trainer's files and hook lines from larp back into this folder
#   -Larp <path>  the larp folder (default: the folder this one is in, Larp\trainer)
# larp's git is told to ignore this folder and the trainer's files (.git\info\exclude, never committed).
param([ValidateSet('install', 'update', 'update-trainer', 'export')][string]$Do = 'install', [string]$Larp = "$PSScriptRoot\..", [switch]$NoPause)

$files = "$PSScriptRoot\files"
$patch = "$PSScriptRoot\hooks.patch"

function Finish($text, $code) {
    Write-Host ''
    Write-Host $text
    if (-not $NoPause) { Read-Host 'Press Enter to close' | Out-Null }
    exit $code
}

# What building larp needs that this PC does not have: a line each, with where to get it.
function Missing {
    $cargo = (Get-Command cargo -ErrorAction SilentlyContinue) -or (Test-Path (Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'))
    if (-not $cargo) { '  Rust: https://rustup.rs (run rustup-init.exe, press Enter for the defaults)' }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $tools = if (Test-Path $vswhere) { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath }
    if (-not $tools) { '  Visual Studio C++ build tools: https://aka.ms/vs/17/release/vs_BuildTools.exe (tick "Desktop development with C++")' }
}

function Hooked {
    Get-Content $patch | Where-Object { $_ -match '^diff --git a/(\S+) ' } | ForEach-Object { $Matches[1] }
}

function Changes($text) {
    ($text -split "`n") | Where-Object { $_ -match '^[+-]' -and $_ -notmatch '^(\+\+\+|---) ' } | ForEach-Object { $_.TrimEnd("`r") }
}

function Ours {
    Get-ChildItem $files -Recurse -File | ForEach-Object { $_.FullName.Substring($files.Length + 1) }
}

# Whether the trainer in larp is what this folder holds (so taking it out loses nothing).
function Unchanged {
    foreach ($rel in Ours) {
        $there = Join-Path $Larp $rel
        if ((Test-Path $there) -and (Get-FileHash $there).Hash -ne (Get-FileHash "$files\$rel").Hash) { return $false }
    }
    $now = Changes ((git -C $Larp diff --no-color -- (Hooked)) -join "`n")
    $saved = Changes ([IO.File]::ReadAllText($patch))
    return (($now -join "`n") -eq ($saved -join "`n")) -or $now.Count -eq 0
}

function Hide {
    $exclude = "$Larp\.git\info\exclude"
    $have = if (Test-Path $exclude) { Get-Content $exclude } else { @() }
    $want = @(('/' + (Split-Path $PSScriptRoot -Leaf) + '/'), '/game-dir.txt', '/D3D12/', '/dlss/', '/Play-Test.exe') + (Ours | ForEach-Object { '/' + ($_ -replace '\\', '/') })
    $missing = $want | Where-Object { $have -notcontains $_ }
    if ($missing) { Add-Content $exclude $missing }
}

function TakeOut {
    if (-not (Unchanged)) { Finish 'The trainer in larp has edits not saved here. Run Export.cmd first. Nothing was changed.' 1 }
    git -C $Larp checkout -- (Hooked)
    foreach ($rel in Ours) { Remove-Item (Join-Path $Larp $rel) -ErrorAction SilentlyContinue }
}

# The game's folder, saved in larp's game-dir.txt for Play-Test.cmd (it becomes LARP_GAME_DIR): the one saved
# before, else next to the larp folder, else a *CYBERLEEK* folder on any drive (6 levels deep, Windows' own
# folders skipped), else asked for.
function FindGame {
    $exe = 'game_scarlett_master.exe'
    $saved = "$Larp\game-dir.txt"
    if ((Test-Path $saved) -and (Test-Path (Join-Path (Get-Content $saved -TotalCount 1).Trim() $exe))) { return }
    $found = Join-Path (Split-Path $Larp) $exe
    if (-not (Test-Path $found)) {
        $found = $null
        $skip = 'Windows', 'Program Files', 'Program Files (x86)', 'ProgramData', '$Recycle.Bin', 'System Volume Information'
        foreach ($drive in Get-PSDrive -PSProvider FileSystem | Where-Object { $null -ne $_.Used }) {
            Write-Host "Looking for the CYBERLEEK game folder on $($drive.Root) ..."
            $found = Get-ChildItem $drive.Root -Directory -Force -ErrorAction SilentlyContinue | Where-Object { $skip -notcontains $_.Name } |
                ForEach-Object { $_; Get-ChildItem $_.FullName -Directory -Recurse -Depth 4 -ErrorAction SilentlyContinue } |
                Where-Object { $_.Name -like '*CYBERLEEK*' } |
                ForEach-Object { Get-ChildItem $_.FullName -Filter $exe -File -Recurse -Depth 1 -ErrorAction SilentlyContinue } |
                Select-Object -First 1 -ExpandProperty FullName
            if ($found) { break }
        }
    }
    if (-not $found) {
        $found = (Read-Host "Game not found. Paste the folder that holds $exe").Trim().Trim('"')
        if ($found -and (Test-Path $found -PathType Container)) { $found = Join-Path $found $exe }
    }
    if (-not $found -or -not (Test-Path $found -PathType Leaf)) { Finish "No game at '$found'. Nothing was changed." 1 }
    Set-Content $saved (Split-Path $found) -Encoding Default
    Write-Host "Game: $found"
}

function Install {
    FindGame
    Hide
    git -C $Larp apply --reverse --check $patch 2>$null
    if ($LASTEXITCODE -ne 0) {
        git -C $Larp apply --check $patch
        if ($LASTEXITCODE -ne 0) { Finish 'larp changed where the trainer hooks in (see the lines above). Nothing was changed.' 1 }
        git -C $Larp apply $patch
        if ($LASTEXITCODE -ne 0) { Finish 'Adding the hook lines failed (see above).' 1 }
    }
    foreach ($rel in Ours) {
        $to = Join-Path $Larp $rel
        New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
        Copy-Item "$files\$rel" $to -Force
    }
    GetRuntime
}

# Throws, and deletes $file, unless $signer signed it.
function Signed($file, $signer) {
    $sig = Get-AuthenticodeSignature $file
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch $signer) {
        Remove-Item $file
        throw "$(Split-Path $file -Leaf) is not signed by $signer"
    }
}

# What larp.exe needs beside it, downloaded once into larp's D3D12\ and dlss\ (Play-Test.cmd copies them over):
# Microsoft's D3D12 runtime 1.620.2, the version larp asks for, from nuget.org, and NVIDIA's DLSS and DLSS frame
# generation from github.com/NVIDIA/DLSS.
function GetRuntime {
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    if (-not (Test-Path "$Larp\D3D12\D3D12Core.dll")) {
        Write-Host "Downloading Microsoft's D3D12 runtime 1.620.2 from nuget.org (35 MB)..."
        try {
            $pkg = Join-Path $env:TEMP 'microsoft.direct3d.d3d12.1.620.2.zip'
            Invoke-WebRequest 'https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg' -OutFile $pkg -UseBasicParsing
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $zip = [IO.Compression.ZipFile]::OpenRead($pkg)
            New-Item -ItemType Directory -Force "$Larp\D3D12" | Out-Null
            foreach ($entry in $zip.Entries | Where-Object { $_.FullName -match '^build/native/bin/x64/(D3D12Core|d3d12SDKLayers)\.dll$' }) {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, "$Larp\D3D12\$($entry.Name)", $true)
            }
            $zip.Dispose()
            Remove-Item $pkg
            Signed "$Larp\D3D12\D3D12Core.dll" 'Microsoft'
        } catch { Write-Host "  Could not get it ($($_.Exception.Message)). Put the D3D12 folder in $Larp yourself." }
    }
    foreach ($dll in 'nvngx_dlss.dll', 'nvngx_dlssg.dll') {
        $to = "$Larp\dlss\$dll"
        if (Test-Path $to) { continue }
        Write-Host "Downloading NVIDIA's $dll from github.com/NVIDIA/DLSS..."
        try {
            New-Item -ItemType Directory -Force "$Larp\dlss" | Out-Null
            Invoke-WebRequest "https://raw.githubusercontent.com/NVIDIA/DLSS/main/lib/Windows_x86_64/rel/$dll" -OutFile $to -UseBasicParsing
            Signed $to 'NVIDIA'
        } catch { Remove-Item $to -ErrorAction SilentlyContinue; Write-Host "  Could not get it ($($_.Exception.Message)). The game runs without it." }
    }
}

if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    Finish 'Git is not installed. Get it from https://git-scm.com/download/win (the defaults are fine), then open a new window and run this again.' 1
}
if (-not (Test-Path "$Larp\crates\larp-loader")) {
    Finish "$Larp is not larp's source code. The trainer is built into larp, so it needs a git clone of larp, not a downloaded release: git clone https://github.com/larpcity/larp Larp, then put this folder in it as Larp\trainer." 1
}
$Larp = (Resolve-Path $Larp).Path

switch ($Do) {
    'install' {
        Install
        $missing = @(Missing)
        if ($missing.Count -gt 0) {
            Finish ("Trainer installed in $Larp, but this PC cannot build it yet. Install:`n" + ($missing -join "`n") + "`nThen open a new window and run Build.cmd there.") 1
        }
        Finish "Trainer installed in $Larp. Run Build.cmd there, then Play-Test.cmd." 0
    }
    'update-trainer' {
        TakeOut
        git -C $PSScriptRoot pull --ff-only
        $pulled = $LASTEXITCODE -eq 0
        Install
        if (-not $pulled) { Finish 'The trainer could not update (see above). The version you had is back in.' 1 }
        Finish "Trainer updated to $(git -C $PSScriptRoot log --oneline -1). Run Build.cmd in $Larp." 0
    }
    'update' {
        TakeOut
        git -C $Larp pull --ff-only
        if ($LASTEXITCODE -ne 0) { Finish 'larp could not update (see above). The trainer is out; run Install.cmd to put it back.' 1 }
        Install
        Finish "larp updated to $(git -C $Larp log --oneline -1) and the trainer put back. Run Build.cmd in $Larp." 0
    }
    'export' {
        foreach ($rel in Ours) { Copy-Item (Join-Path $Larp $rel) "$files\$rel" -Force }
        git -C $Larp diff --no-color "--output=$patch" -- (Hooked)
        Finish "Trainer files and hook lines copied from $Larp into $PSScriptRoot." 0
    }
}
