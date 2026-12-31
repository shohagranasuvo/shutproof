# Installs with the real installer and checks the real power settings. Made for CI.
param([string]$Version)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force pictures | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

# The two "Current ... Power Setting Index" lines: plugged in, on battery.
function Lid { Setting SUB_BUTTONS LIDACTION }
function Speed { Setting SUB_PROCESSOR PROCTHROTTLEMAX }
function Setting($group, $name) {
  $text = powercfg /qh SCHEME_CURRENT $group $name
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
$speed = Speed
Check 'test starts with sleep and hibernate' $before '0x00000001 0x00000002'

$setup = Start-Process "dist\Shutproof-$Version-windows-x64-setup.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
Check 'installer finishes' $setup.ExitCode 0
$exe = "$env:LOCALAPPDATA\Programs\Shutproof\Shutproof.exe"

$test = Start-Process $exe '--self-test' -Wait -PassThru -NoNewWindow -RedirectStandardOutput self.txt -RedirectStandardError self-err.txt
Get-Content self.txt, self-err.txt
Check 'self-test' $test.ExitCode 0
Check 'self-test leaves the lid setting alone' (Lid) $before
Check 'it can lower the power' ([bool](Select-String 'lower power: works' self.txt)) $true
Check 'self-test leaves the processor speed alone' (Speed) $speed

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
function Work { $a = (Get-Process Shutproof).CPU; Start-Sleep 12; [math]::Round((Get-Process Shutproof).CPU - $a, 2) }
# Several times, because a drawing loop that only starts now and then is easy to miss.
$open = 1..4 | ForEach-Object {
  $seconds = Work
  [Win]::Close(); Start-Sleep 2; Start-Process $exe; Start-Sleep 4
  $seconds
}
"processor time in 12 s with the window open: $open"
[Win]::Close(); Start-Sleep 3
$hidden = Work; "processor time in 12 s with the window closed: $hidden s"
# These machines have no graphics chip: Windows draws in software, 0.5 to 0.75 s for each picture.
# One picture per reading is 2 to 4 pictures, up to 3 s. Drawing twice per reading took 5.5 s or more.
Check 'the open window draws once per reading' (($open | Measure-Object -Maximum).Maximum -lt 4) $true
Check 'the closed window uses almost none' ($hidden -lt 0.3) $true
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
