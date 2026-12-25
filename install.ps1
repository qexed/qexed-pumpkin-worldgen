# 把 qexed-pumpkin-worldgen 安装为 qexed 的 plugins 目录插件。
# 用法：
#   .\install.ps1                         # 自动使用同级 qexed_r1（或 -QexedRoot 指定）
#   .\install.ps1 -QexedRoot E:\code\qexed_r1
#   .\install.ps1 -PluginsDir E:\srv\plugins -Build
# 安装后无需环境变量，直接启动 qexed_server 即自动启用。
param(
    [string]$QexedRoot = "",
    [string]$PluginsDir = "",
    [switch]$Build
)

$ErrorActionPreference = "Stop"
$repo = $PSScriptRoot
if (-not $QexedRoot) {
    $sibling = Join-Path (Split-Path $repo -Parent) "qexed_r1"
    if (Test-Path -LiteralPath $sibling) {
        $QexedRoot = $sibling
    } else {
        throw "未找到 qexed 根目录，请通过 -QexedRoot 指定（或直接通过 -PluginsDir 指定插件目录）。"
    }
}
if (-not $PluginsDir) {
    $PluginsDir = Join-Path $QexedRoot "plugins"
}

$suffix = if ($env:OS -eq "Windows_NT") { ".exe" } else { "" }
$binary = Join-Path $repo "target\release\qexed-pumpkin-worldgen$suffix"
if ($Build -or -not (Test-Path -LiteralPath $binary)) {
    cargo build --release -p qexed-pumpkin-worldgen --manifest-path (Join-Path $repo "Cargo.toml")
    if ($LASTEXITCODE -ne 0) {
        throw "qexed-pumpkin-worldgen 构建失败"
    }
}

$dest = Join-Path $PluginsDir "qexed-pumpkin-worldgen"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item -LiteralPath (Join-Path $repo "plugin\plugin.toml") -Destination (Join-Path $dest "plugin.toml") -Force
Copy-Item -LiteralPath $binary -Destination (Join-Path $dest "qexed-pumpkin-worldgen$suffix") -Force
Write-Host "已安装插件到 $dest"
Write-Host "直接启动 qexed_server 即可启用（无需环境变量）；删除该目录即可恢复默认原版世界生成。"
