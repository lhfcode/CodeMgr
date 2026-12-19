#requires -Version 5.1
# After pnpm tauri build, run this script to publish the portable archive.
# -DryRun prepares and validates the staging files but never creates a ZIP.
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = & node (Join-Path $PSScriptRoot 'check-versions.mjs')
if ($LASTEXITCODE -ne 0 -or -not $version) { throw 'Release version check failed.' }

$release = Join-Path $root 'src-tauri\target\release'
$exe = Join-Path $release 'codemgr.exe'
if (-not [IO.File]::Exists($exe) -or (Get-Item -LiteralPath $exe).Length -eq 0) {
    throw "Missing or empty release executable: $exe"
}
$outDir = Join-Path $release 'bundle\portable'
$zip = Join-Path $outDir "CodeMgr_${version}_x64-portable.zip"
# A private sibling workspace keeps publication on the destination volume.
$parent = if ($DryRun) { [IO.Path]::GetTempPath() } else { $outDir }
$work = Join-Path $parent ('codemgr-portable-' + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $work 'stage'
$candidate = Join-Path $work 'candidate.zip'
$readme = @"
CodeMgr 便携版

- 数据保存在本目录的 data\ 文件夹中，随程序一起移动，不写入注册表/系统目录
- 删除 portable 文件可切换为标准模式（数据存于 %APPDATA%\com.lhfly.codemgr）
- git / svn 需本机已安装并可从 PATH 调用
"@
try {
    [IO.Directory]::CreateDirectory($stage) | Out-Null
    [IO.File]::Copy($exe, (Join-Path $stage 'CodeMgr.exe'))
    [IO.File]::WriteAllBytes((Join-Path $stage 'portable'), [byte[]]@())
    [IO.File]::WriteAllText((Join-Path $stage 'README.txt'), $readme, [Text.Encoding]::UTF8)
    $names = @('CodeMgr.exe', 'portable', 'README.txt')
    $hashes = @{}
    foreach ($name in $names) {
        $path = Join-Path $stage $name
        $file = Get-Item -LiteralPath $path
        if ($file.PSIsContainer -or (($file.Length -eq 0) -ne ($name -eq 'portable'))) {
            throw "Invalid staging file: $name"
        }
        $hashes[$name] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    }
    if ($DryRun) { Write-Host "Validated portable staging for $version (dry run)."; return }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, $candidate)
    $archive = [IO.Compression.ZipFile]::OpenRead($candidate)
    try {
        if ($archive.Entries.Count -ne $names.Count) { throw 'Unexpected ZIP entries.' }
        foreach ($name in $names) {
            $entry = $archive.GetEntry($name)
            if ($null -eq $entry) { throw "Missing ZIP entry: $name" }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne $hashes[$name]) { throw "Invalid ZIP content: $name" }
        }
    } finally { $archive.Dispose() }

    # Never unlink the old ZIP first. Replace/Move either publishes the fully
    # checked sibling file or fails (e.g. locked destination) with the old ZIP intact.
    if ([IO.File]::Exists($zip)) { [IO.File]::Replace($candidate, $zip, [NullString]::Value) }
    else { [IO.File]::Move($candidate, $zip) }
    Write-Host "Portable archive published: $zip"
} finally {
    if ([IO.Directory]::Exists($work)) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction Continue }
}
