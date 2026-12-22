<#
.SYNOPSIS
  Prueba, compila, firma y, con -Publicar, sube una versión nueva a GitHub.
.EXAMPLE
  .\publicar.ps1              # solo crea y firma el instalador en dist\
  .\publicar.ps1 -Publicar    # además lo publica; antes cambia la versión en Cargo.toml y haz commit
#>
param([switch]$Publicar)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Invoke-Tool([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program terminó con el código $LASTEXITCODE" }
}

$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
$tag = "v$version"
$key = Join-Path $HOME '.taskbar-sensors\update.key'
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $version) { throw 'No se encontró la versión en Cargo.toml' }
if (-not (Test-Path $key)) { throw "Falta la clave de firma: $key" }
if (-not $iscc) { throw 'Falta Inno Setup 6' }

if ($Publicar) {
    if (git status --porcelain) { throw 'Hay cambios sin guardar en git' }
    if (git tag --list $tag) { throw "La versión $version ya existe. Cambia el número en Cargo.toml" }
}

Invoke-Tool cargo @('test', '--locked', '--quiet')
Invoke-Tool cargo @('build', '--release', '--locked')
Invoke-Tool $iscc @('/Qp', "/DVersion=$version", 'installer\taskbar-sensors.iss')

$setup = 'dist\TaskbarSensors-Setup-x64.exe'
Invoke-Tool rsign @('sign', '-W', '-s', $key, '-x', "$setup.minisig", '-t', "taskbar-sensors $version", $setup)
Invoke-Tool rsign @('verify', '-p', 'assets\update.pub', '-x', "$setup.minisig", $setup)

if ($Publicar) {
    Invoke-Tool git @('tag', $tag)
    Invoke-Tool git @('push', 'origin', 'HEAD', $tag)
    Invoke-Tool gh @('release', 'create', $tag, $setup, "$setup.minisig", '--title', "Taskbar Sensors $version", '--generate-notes', '--verify-tag')
}
Write-Host "Listo: $setup ($version)"
