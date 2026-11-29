# 打包便携版：release exe + portable 标志文件打 zip
# 用法：先运行 pnpm tauri build，再执行本脚本
# 产物：src-tauri/target/release/bundle/portable/CodeMgr_<version>_x64-portable.zip

$ErrorActionPreference = "Stop"
$scriptPath = $MyInvocation.MyCommand.Path
if (-not $scriptPath) { $scriptPath = $PSCommandPath }
$scriptDir = Split-Path -Parent $scriptPath
$root = Split-Path -Parent $scriptDir      # 项目根目录
$exe = Join-Path $root "src-tauri\target\release\codemgr.exe"
if (-not (Test-Path $exe)) {
    Write-Error "未找到 release exe：$exe —— 请先运行 pnpm tauri build"
}

$version = (Get-Content (Join-Path $root "src-tauri\tauri.conf.json") -Raw |
    ConvertFrom-Json).version

$stage = Join-Path $root "src-tauri\target\release\bundle\portable\stage"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# exe 重命名为 productName
Copy-Item $exe (Join-Path $stage "CodeMgr.exe")
# portable 标志文件（空文件，存在即启用便携模式）
New-Item -ItemType File -Force -Path (Join-Path $stage "portable") | Out-Null
# 使用说明
$readme = @"
CodeMgr 便携版

- 数据保存在本目录的 data\ 文件夹中，随程序一起移动，不写入注册表/系统目录
- 删除 portable 文件可切换为标准模式（数据存于 %APPDATA%\com.lhfly.codemgr）
- git / svn 需本机已安装并可从 PATH 调用
"@
Set-Content -Path (Join-Path $stage "README.txt") -Value $readme -Encoding UTF8

$outDir = Split-Path -Parent $stage
$zip = Join-Path $outDir "CodeMgr_$version`_x64-portable.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -Force
Remove-Item $stage -Recurse -Force

Write-Host "便携版打包完成：$zip"
