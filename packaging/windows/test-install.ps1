# Installs with the real installer and checks the real power settings. Made for CI.
param([string]$Version)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force pictures | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Lid {
  # The two "Current ... Power Setting Index" lines: plugged in, on battery.
  $text = powercfg /qh SCHEME_CURRENT SUB_BUTTONS LIDACTION
  (($text | Select-String '0x[0-9a-f]{8}$').Matches.Value | Select-Object -Last 2) -join ' '
}
function Check($name, $got, $want) {
  if ("$got" -ne "$want") { throw "FAILED: $name (wanted '$want', got '$got')" }
  "ok: $name"
}
function Picture($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $image = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($image).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $image.Save("$PWD\pictures\windows-$name.png")
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string kind, string title);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr a, IntPtr b);
  public static int Visible() { var w = FindWindowW(null, "Shutproof"); return w != IntPtr.Zero && IsWindowVisible(w) ? 1 : 0; }
  public static void Close() { PostMessageW(FindWindowW(null, "Shutproof"), 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
'@
function Window { [Win]::Visible() }

$nothing = '0x00000000 0x00000000'
powercfg /setacvalueindex SCHEME_CURRENT SUB_BUTTONS LIDACTION 1
powercfg /setdcvalueindex SCHEME_CURRENT SUB_BUTTONS LIDACTION 2
powercfg /setactive SCHEME_CURRENT
$before = Lid
Check 'test starts with sleep and hibernate' $before '0x00000001 0x00000002'

$setup = Start-Process "dist\Shutproof-$Version-windows-x64-setup.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
Check 'installer finishes' $setup.ExitCode 0
$exe = "$env:LOCALAPPDATA\Programs\Shutproof\Shutproof.exe"

$test = Start-Process $exe '--self-test' -Wait -PassThru -NoNewWindow -RedirectStandardOutput self.txt -RedirectStandardError self-err.txt
Get-Content self.txt, self-err.txt
Check 'self-test' $test.ExitCode 0
Check 'self-test leaves the lid setting alone' (Lid) $before

Start-Process $exe
Start-Sleep 8
Check 'running: closing the lid does nothing' (Lid) $nothing
Check 'window is open' (Window) 1
Picture 'open'
[Win]::Close()
Start-Sleep 3
Picture 'closed'
Check 'closing the window keeps it running' (Get-Process Shutproof | Measure-Object).Count 1
Check 'window is hidden' (Window) 0
Check 'still protected with the window closed' (Lid) $nothing
Start-Process $exe
Start-Sleep 4
Check 'opening it again does not start a second copy' (Get-Process Shutproof | Measure-Object).Count 1
Check 'opening it again shows the window' (Window) 1
Picture 'reopened'
$run = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').Shutproof
Check 'starts at login' ($run -like '*Shutproof.exe*--background*') $true
$cpu = (Get-Process Shutproof).CPU; Start-Sleep 10
"processor time used in 10 s: {0:n2} s" -f ((Get-Process Shutproof).CPU - $cpu)
"memory: {0:n0} MB" -f ((Get-Process Shutproof).WorkingSet64 / 1MB)

Stop-Process -Name Shutproof -Force
Start-Sleep 1
Check 'after a crash the setting is still changed' (Lid) $nothing
Start-Process $exe '--restore' -Wait
Check 'and restore puts it back' (Lid) $before

Start-Process $exe '--background'
Start-Sleep 5
Check 'starts hidden at login' (Window) 0
Check 'and protects' (Lid) $nothing
Start-Process "$env:LOCALAPPDATA\Programs\Shutproof\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES' -Wait
Start-Sleep 5
Check 'uninstall puts the lid setting back' (Lid) $before
Check 'uninstall removes the program' (Test-Path $exe) $false
$run = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').Shutproof
Check 'uninstall removes start at login' ([string]::IsNullOrEmpty($run)) $true

# The same self-test as a normal user, to prove that no administrator is needed.
$word = 'T' + [guid]::NewGuid().ToString('N').Substring(0, 20) + '!9'
$secret = ConvertTo-SecureString $word -AsPlainText -Force
New-LocalUser plain -Password $secret | Out-Null
Add-LocalGroupMember Users plain
$dir = 'C:\plain'; New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item dist\Shutproof.exe $dir; icacls $dir /grant 'plain:(OI)(CI)F' | Out-Null
$login = New-Object pscredential "$env:COMPUTERNAME\plain", $secret
# Started this way, a program inherits our APPDATA, which is another user's folder. A real login sets its own.
Set-Content "$dir\run.cmd" @'
@echo off
whoami
echo inherited %APPDATA%
net session >nul 2>&1 && echo is an administrator && exit /b 9
set APPDATA=C:\plain\data
C:\plain\Shutproof.exe --self-test
'@
$test = Start-Process "$env:SystemRoot\System32\cmd.exe" "/c $dir\run.cmd" -Credential $login -LoadUserProfile -WorkingDirectory $dir -Wait -PassThru -RedirectStandardOutput "$dir\out.txt" -RedirectStandardError "$dir\err.txt"
Get-Content "$dir\out.txt", "$dir\err.txt"
Check 'works without administrator rights' $test.ExitCode 0
