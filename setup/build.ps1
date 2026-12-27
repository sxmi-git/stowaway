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
# A program can hold the full paths of the code it was made from.
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$Bin\stowaway.exe"))
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$code = (Resolve-Path "$PSScriptRoot\..").Path
foreach ($own in $cargo, $code, $env:USERPROFILE) {
    foreach ($way in $own.Replace('/', '\'), $own.Replace('\', '/')) {
        if ($text.IndexOf($way, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "stowaway.exe has $way in it. Build it again with RUSTFLAGS set to: --remap-path-prefix=$cargo= --remap-path-prefix=$code=stowaway"
        }
    }
}
$options = "/DVersion=$version", "/DBin=$Bin", "/DOut=$Out"
if ($Try) { $options += '/DTry' }
& $Inno /Qp @options "$PSScriptRoot\setup.iss"
if ($LASTEXITCODE) { throw 'Inno Setup failed.' }
