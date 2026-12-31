# Runs the self-test as a normal user, to prove that no administrator is needed. Made for CI.
# Needs Windows 10 or 11: Windows Server does not let normal users change power settings.
param([string]$Program)
$ErrorActionPreference = 'Stop'
(Get-CimInstance Win32_OperatingSystem).Caption
$word = 'T' + [guid]::NewGuid().ToString('N').Substring(0, 20) + '!9'
$secret = ConvertTo-SecureString $word -AsPlainText -Force
New-LocalUser plain -Password $secret | Out-Null
Add-LocalGroupMember Users plain
$dir = 'C:\plain'; New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item $Program "$dir\Shutproof.exe"; icacls $dir /grant 'plain:(OI)(CI)F' | Out-Null
$login = New-Object pscredential "$env:COMPUTERNAME\plain", $secret
# Started this way, a program inherits our APPDATA, which is another user's folder. A real login sets its own.
Set-Content "$dir\run.cmd" @'
@echo off
whoami
net session >nul 2>&1 && echo this is an administrator && exit /b 9
set APPDATA=C:\plain\data
C:\plain\Shutproof.exe --self-test
'@
$test = Start-Process "$env:SystemRoot\System32\cmd.exe" "/c $dir\run.cmd" -Credential $login -LoadUserProfile -WorkingDirectory $dir -Wait -PassThru -RedirectStandardOutput "$dir\out.txt" -RedirectStandardError "$dir\err.txt"
Get-Content "$dir\out.txt", "$dir\err.txt"
if ($test.ExitCode) { throw "FAILED: works without administrator rights" }
if (-not (Select-String 'lower power: works' "$dir\out.txt")) { throw "FAILED: lowers the power without administrator rights" }
"ok: works without administrator rights"
