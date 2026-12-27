# Puts a finished setup into the project on GitHub, where installed copies find
# it with Git. Nothing is released to anybody who can't see the project.
#   .\setup\publish.ps1 -Setup "Stowaway Setup 1.2.3.exe" [-Remote origin]
param([Parameter(Mandatory)][string]$Setup, [string]$Remote = 'origin')
$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Setup
$version = [regex]::Match($file.Name, '(\d+\.\d+\.\d+)\.exe$').Groups[1].Value
if (-not $version) { throw 'The name has to end with the version, such as 1.2.3.exe.' }
function Invoke-Git { $answer = & git -C $PSScriptRoot @args; if ($LASTEXITCODE) { throw "git $($args[0]) failed." }; $answer }
if (Invoke-Git ls-remote --refs $Remote "refs/setups/$version/*") { throw "There is a setup for $version already. Give the new one its own version." }
$sum = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLower()
$blob = Invoke-Git hash-object -w --no-filters $file.FullName
$list = New-TemporaryFile
try {
    # A commit of its own with only the setup in it, so that no branch grows.
    $env:GIT_INDEX_FILE = "$($list.FullName).index"
    Invoke-Git update-index --add --cacheinfo "100644,$blob,Stowaway-Setup.exe"
    $commit = Invoke-Git commit-tree (Invoke-Git write-tree) -m "Setup for $version"
} finally {
    Remove-Item -LiteralPath $list.FullName, "$($list.FullName).index" -ErrorAction SilentlyContinue
    Remove-Item Env:GIT_INDEX_FILE
}
Invoke-Git push --quiet $Remote "${commit}:refs/setups/$version/$($file.Length)/$sum"
"Installed copies can now update to $version."
