# Makes "Stowaway Setup <version>.exe" from a finished release build.
#   .\setup\build.ps1 -Bin <folder with stowaway.exe> -Out <folder> [-Inno <ISCC.exe>] [-Try]
param(
    [string]$Bin = "$PSScriptRoot\..\target\release",
    [string]$Out = "$PSScriptRoot\..\target\setup",
    [string]$Inno = 'ISCC.exe',
    [switch]$Try
)
$ErrorActionPreference = 'Stop'
$Bin = (Resolve-Path $Bin).Path
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$version = [regex]::Match((Get-Content "$PSScriptRoot\..\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
$built = (Get-Item "$Bin\stowaway.exe").VersionInfo.ProductVersion
if ($built -notlike "$version*") { throw "stowaway.exe is $built but Cargo.toml says $version. Build it again." }
$options = "/DVersion=$version", "/DBin=$Bin", "/DOut=$Out"
if ($Try) { $options += '/DTry' }
& $Inno /Qp @options "$PSScriptRoot\setup.iss"
if ($LASTEXITCODE) { throw 'Inno Setup failed.' }
