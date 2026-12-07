# Signs the files given (Authenticode), where a certificate is given:
#   $env:WINDOWS_CERTIFICATE            a .pfx, base64
#   $env:WINDOWS_CERTIFICATE_PASSWORD   its password
# Without one it says so and ends well: an unsigned build is a build.
# The uninstaller inside the installer stays unsigned.
param([Parameter(Mandatory)][string[]]$Files)
$ErrorActionPreference = 'Stop'
if (-not $env:WINDOWS_CERTIFICATE) {
    Write-Host "no certificate: $($Files -join ', ') stay unsigned"
    exit 0
}
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter signtool.exe |
    Where-Object { $_.FullName -like '*\x64\*' } | Sort-Object FullName | Select-Object -Last 1
if (-not $signtool) { throw 'no signtool.exe in the Windows SDK' }
$pfx = Join-Path $env:RUNNER_TEMP 'sign.pfx'
try {
    [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE))
    foreach ($file in $Files) {
        & $signtool.FullName sign /fd SHA256 /f $pfx /p $env:WINDOWS_CERTIFICATE_PASSWORD `
            /tr http://timestamp.digicert.com /td SHA256 /d Schatter $file
        if ($LASTEXITCODE -ne 0) { throw "signtool failed on $file" }
    }
} finally {
    Remove-Item $pfx -Force -ErrorAction SilentlyContinue
}
