# Apaga do target do cargo o cache incremental que nenhum build usa ha dias.
# Uso: clean-target.cmd [-Days 7] [-Target <pasta>]   (padrao: CARGO_TARGET_DIR ou target do repositorio)
param([int]$Days = 7, [string]$Target = '')
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $Target) { $Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' } }
if (-not (Test-Path $Target)) { Write-Host "Nada a limpar: $Target nao existe"; exit 0 }

$cutoff = (Get-Date).AddDays(-$Days)
# Cargo keeps one incremental folder per crate and hash forever; a hash nobody builds anymore is dead weight.
$stale = Get-ChildItem -Path $Target -Directory -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName 'incremental' } |
    Where-Object { Test-Path $_ } |
    ForEach-Object { Get-ChildItem -Path $_ -Directory } |
    Where-Object { $_.LastWriteTime -lt $cutoff }

$count = 0
foreach ($dir in $stale) {
    cmd /c "rd /s /q `"$($dir.FullName)`"" 2>$null
    $count++
}
Write-Host "Removidas $count pastas incrementais sem uso ha mais de $Days dias em $Target"
