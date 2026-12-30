# The sidebar in its own window, on a real desktop: held at an edge, floating, resized, and
# opening folders in Arke's window.
param([string]$Arke, [string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class U {
  public struct R { public int L, T, Rr, B; }
  public class W { public IntPtr H; public string Title, Class; public bool Tool, Top; public R Seen; }
  delegate bool E(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int n);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, uint b, ref R r, uint f);
  public static List<W> Of(HashSet<uint> pids) {
    var l = new List<W>();
    EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p);
      if (pids.Contains(p) && IsWindowVisible(h)) {
        var t = new StringBuilder(300); GetWindowText(h, t, 300); var c = new StringBuilder(300); GetClassName(h, c, 300);
        R r; DwmGetWindowAttribute(h, 9, out r, 16); int x = GetWindowLong(h, -20);
        l.Add(new W { H = h, Title = t.ToString(), Class = c.ToString(), Tool = (x & 0x80) != 0, Top = (x & 8) != 0, Seen = r }); }
      return true; }, IntPtr.Zero);
    return l; }
}
'@
[void][U]::SetProcessDPIAware()
function Shot($n) {
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($i); try { $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size) } catch {}
  $i.Save("$Out\$n.png")
}
function Glide($x, $y) {
  $c = [Windows.Forms.Cursor]::Position
  1..25 | ForEach-Object { [void][U]::SetCursorPos($c.X + ($x - $c.X) * $_ / 25, $c.Y + ($y - $c.Y) * $_ / 25); [U]::mouse_event(1, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 14 }
}
function Down { [U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 250 }
function Up { [U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 900 }
function Click($x, $y) { Glide $x $y; Start-Sleep -Milliseconds 150; Down; Up }
function Wins { $s = New-Object 'Collections.Generic.HashSet[uint32]'; Get-Process arke -ErrorAction SilentlyContinue | ForEach-Object { [void]$s.Add([uint32]$_.Id) }; [U]::Of($s) }
# What is seen of it: at an edge a part of the window is past the screen.
function Panel {
  $w = Wins | Where-Object { $_.Tool -and $_.Title -eq 'Arke' } | Select-Object -First 1
  if ($w) { $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $r = $w.Seen; $r.L = [Math]::Max($r.L, 0); $r.Rr = [Math]::Min($r.Rr, $b.Width); $w.Seen = $r }
  $w
}
function Main { Wins | Where-Object { -not $_.Tool -and $_.Class -notmatch 'tooltip' -and $_.Title } | Select-Object -First 1 }
function Say($w) { "$($w.Title) [$($w.Class)] $($w.Seen.L),$($w.Seen.T) - $($w.Seen.Rr),$($w.Seen.B) tool=$($w.Tool) top=$($w.Top)" }
function Api($json) { $json | & $Arke --api - | Out-String | ConvertFrom-Json }
# Asked of Windows itself: .NET keeps what it read first.
function Work { $r = New-Object U+R; [void][U]::SystemParametersInfo(0x30, 0, [ref]$r, 0); [Drawing.Rectangle]::FromLTRB($r.L, $r.T, $r.Rr, $r.B) }
$bad = 0
function Check($what, $ok) { "{0}  {1}" -f $(if ($ok) { 'OK  ' } else { 'FAIL' }), $what; if (-not $ok) { $script:bad++ } }

$OutputEncoding = New-Object Text.UTF8Encoding $false
$dir = "$env:APPDATA\Arke"; New-Item -ItemType Directory -Force $dir | Out-Null
$fav = "$env:TEMP\Panel test"; New-Item -ItemType Directory -Force $fav | Out-Null
$j = $fav.Replace('\', '\\')
[IO.File]::WriteAllText("$dir\settings.json", "{`"onboarding_done`":true,`"onboarding_offered`":true,`"update_auto`":false,`"side_panel`":true,`"side_panel_icons`":false,`"side_panel_width`":240,`"favorites`":[`"$j`"],`"start_location`":`"home`",`"language`":`"vi`"}")
# Bright on the left, dark on the right.
Add-Type @'
using System.Runtime.InteropServices;
public static class Wp { [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SystemParametersInfo(uint a, uint b, string s, uint f); }
'@
function Wall($left, $right) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height; $g = [Drawing.Graphics]::FromImage($i)
  $g.Clear([Drawing.Color]::FromArgb($right, $right, $right)); $g.FillRectangle((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb($left, $left, $left))), 0, 0, $b.Width / 2, $b.Height)
  $f = "$env:TEMP\wall-$left-$right.png"; $i.Save($f); [void][Wp]::SystemParametersInfo(20, 0, $f, 3)
}
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' EnableTransparency 1
Wall 200 25; Start-Sleep 2
$full = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $before = Work
"screen $full, work $before"
Start-Process $Arke; Start-Sleep 14; Shot '1-left'; Wins | ForEach-Object { Say $_ }
$p = Panel
Check 'the panel is there, over the others and off the taskbar' ($p -and $p.Top)
if (-not $p) { Get-Content "$env:LOCALAPPDATA\Arke\arke.log" -Tail 40; exit 1 }
Check 'it is at the left edge, 240 wide' ($p.Seen.L -eq 0 -and [Math]::Abs($p.Seen.Rr - 240) -le 2)
Check 'other windows keep off it' ((Work).X -eq $p.Seen.Rr)
$m = Main; Check 'Arke has its window too' ($null -ne $m)

# A click on a place opens it in the window.
$st = Api '{"v":1,"cmd":"state","selection":false}'; $st.windows | ConvertTo-Json -Depth 9 -Compress
Check 'the panel is no window of the session' (@($st.windows).Count -eq 1)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [Windows.Automation.AutomationElement]::FromHandle($p.H)
$all = $root.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)
$all | ForEach-Object { "  $($_.Current.Name) @ $($_.Current.BoundingRectangle)" } | Select-Object -First 45
# The rows give no names: a favorite is the only one as tall.
$t = $all | Where-Object { $_.Current.BoundingRectangle.Height -gt 48 -and $_.Current.BoundingRectangle.Height -lt 80 } | Select-Object -First 1
if ($t) {
  $r = $t.Current.BoundingRectangle; Click ($r.X + $r.Width / 2) ($r.Y + $r.Height / 2); Start-Sleep 2; Shot '2-opened'
  $now = (Api '{"v":1,"cmd":"state","selection":false}').windows[0].tabs | ConvertTo-Json -Depth 9 -Compress; $now
  Check 'a favorite opens in the window' ($now -match 'Panel test')
} else { Check 'the favorite is listed' $false }

Glide 700 500; Start-Sleep 1; $q = (Panel).Seen; $r = $t.Current.BoundingRectangle; Glide ($r.X + 20) ($r.Y + 20); Start-Sleep 2; Shot '2-tip'
$tip = Wins | Where-Object { $_.Class -match 'tooltip' }; if ($tip) { Say $tip }
Check 'a long name is said whole beside the wide panel' ($tip -and $tip.Seen.L -ge $q.Rr)

# Dragged by its grip: floating, then at the other edge.
$g = (Panel).Seen; Glide (($g.L + $g.Rr) / 2) ($g.T + 7); Down; Glide 700 260; Up; Start-Sleep 1; Shot '3-floating'
$f = Panel; Say $f
Check 'let go in the middle it floats' ($f.Seen.L -gt 300 -and $f.Seen.L -lt 700)
Check 'and gives the edge back' ((Work).X -eq $before.X)
$g = $f.Seen; Glide (($g.L + $g.Rr) / 2) ($g.T + 7); Down; Glide ($full.Width - 4) 300; Up; Start-Sleep 1; Shot '4-right'
$q = Panel; Say $q
Check 'let go at the right edge it stays there' ([Math]::Abs($q.Seen.Rr - $full.Width) -le 1 -and [Math]::Abs(($q.Seen.Rr - $q.Seen.L) - 240) -le 3)
Check 'other windows keep off that edge' ((Work).Right -eq $q.Seen.L)

# Its inner edge resizes it; narrow enough it is icons, with their names beside it.
Glide ($q.Seen.L - 2) 420; Down; Glide ($q.Seen.L - 82) 420; Up; Start-Sleep 1; Shot '5-wider'
$w = Panel; Say $w; Check 'dragged wider it is wider' ([Math]::Abs(($w.Seen.Rr - $w.Seen.L) - 320) -le 6)
Glide ($w.Seen.L - 2) 420; Down; Glide ($full.Width - 60) 420; Up; Start-Sleep 1
$i = Panel; Say $i; Check 'dragged narrow it is a column of icons' ([Math]::Abs(($i.Seen.Rr - $i.Seen.L) - 52) -le 1 -and $i.Seen.Rr -le $full.Width)
Check 'and Windows keeps only that free' ((Work).Right -eq $i.Seen.L)
Glide ($i.Seen.L + 26) ($i.Seen.T + 100); Start-Sleep 2; Shot '6-icons'
$tip = Wins | Where-Object { $_.Class -match 'tooltip' }; if ($tip) { Say $tip }
Check 'pointed at, an icon says its name beside the panel' ($tip -and $tip.Seen.Rr -le $i.Seen.L)
Glide 500 500; Start-Sleep 1
Check 'and is quiet again' (-not (Wins | Where-Object { $_.Class -match 'tooltip' }))
$stuck = 0
1..6 | ForEach-Object {
  Glide ($i.Seen.L + 26) ($i.Seen.T + 60 + 34 * $_); Start-Sleep -Milliseconds (300 + 200 * $_); Glide 500 500; Start-Sleep 1
  if (Wins | Where-Object { $_.Class -match 'tooltip' }) { $stuck++ }
}
Check "every time it leaves ($stuck stuck)" ($stuck -eq 0)

# Its menu has room beside the column of icons.
$n = @(Wins).Count
Glide ($i.Seen.L + 26) ($i.Seen.T + 430); [U]::mouse_event(8, 0, 0, 0, [UIntPtr]::Zero); [U]::mouse_event(16, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep 2; Shot '6-menu'; Wins | ForEach-Object { Say $_ }
Check 'a right click opens the menu outside the column' (@(Wins | Where-Object { ($_.Seen.Rr - $_.Seen.L) -gt 120 -and $_.Seen.Rr -gt 700 -and $_.H -ne (Main).H }).Count -gt 0)
$menu = Wins | Where-Object { $_.Class -match 'Popup' } | Select-Object -First 1
if ($menu) { Click ($menu.Seen.L + 90) ($menu.Seen.T + 24); Start-Sleep 1 }
$i = Panel; Say $i; Shot '6-to-left'
Check 'its first row takes the panel to the left' ($i.Seen.L -eq 0 -and $i.Seen.Rr -eq 52 -and (Work).X -eq 52 -and (Work).Right -eq $before.Right)
Glide 26 7; [U]::mouse_event(8, 0, 0, 0, [UIntPtr]::Zero); [U]::mouse_event(16, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep 2; Shot '6-grip'
Check 'the grip has the same menu' (@(Wins | Where-Object { $_.Class -match 'Popup' }).Count -gt 0)
[Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1

# It comes back where it was, and leaves the edge as it goes.
Start-Process $Arke -ArgumentList '--quit' -Wait; Start-Sleep 4
Check 'gone, the edge is free' ((Work).Right -eq $before.Right -and (Work).X -eq $before.X)
Start-Process $Arke; Start-Sleep 9; $z = Panel; if ($z) { Say $z }
Check 'started again it is where it was' ($z -and $z.Seen.L -eq $i.Seen.L -and $z.Seen.Rr -eq $i.Seen.Rr)
Shot '7-again'
# Nearly clear, its words are light over a dark picture and dark over a bright one.
Start-Process $Arke -ArgumentList '--quit' -Wait; Start-Sleep 3
$f = "$dir\settings.json"; $j = [IO.File]::ReadAllText($f) -replace '"side_panel_clear":\s*\d+', '"side_panel_clear": 85' -replace '"side_panel_icons":\s*true', '"side_panel_icons": false'
if ($j -notmatch 'side_panel_clear') { $j = ([regex]'\{').Replace($j, '{ "side_panel_clear": 85,', 1) }
[IO.File]::WriteAllText($f, $j)
Start-Process $Arke; Start-Sleep 9
# Of the first rows, by their middle: what most of them is, and how much is much lighter or darker.
function Marks($n) {
  $i = New-Object Drawing.Bitmap 260, 400; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save("$Out\$n.png")
  $v = for ($x = 40; $x -lt 200; $x++) { for ($y = 78; $y -lt 135; $y++) { [int]$i.GetPixel($x, $y).G } }
  $m = ($v | Sort-Object)[[int]($v.Count / 2)]
  [pscustomobject]@{ Most = $m; Lighter = @($v | Where-Object { $_ -gt $m + 70 }).Count; Darker = @($v | Where-Object { $_ -lt $m - 70 }).Count }
}
$x = Marks '8-bright'; "bright $x"; # Runners have no blur and show black instead: the words are dark on that, and not light.
Check 'dark words over a bright picture' ($x.Darker -gt 60 -or ($x.Most -lt 60 -and $x.Lighter -eq 0))
Wall 25 200; Start-Sleep 5
$x = Marks '9-dark'; "dark $x"; Check 'light words over a dark one, at once' ($x.Lighter -gt 60)
Shot '9-all'
# A window that was maximized comes back beside the panel, not under it.
Add-Type 'using System; using System.Runtime.InteropServices; public static class Mx { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c); }'
[void][Mx]::ShowWindow((Main).H, 3); Start-Sleep 2
Start-Process $Arke -ArgumentList '--quit' -Wait; Start-Sleep 3; Start-Process $Arke; Start-Sleep 10
$m = Main; $p = Panel; Say $m; Say $p
Check 'a maximized window opens beside the panel' ($m.Seen.L -ge $p.Seen.Rr - 1)
'log:'; Get-Content "$env:LOCALAPPDATA\Arke\arke.log" | Select-String 'panic|ERROR|WARN' | Select-Object -Last 15
Check 'no crash' (-not (Get-ChildItem "$env:LOCALAPPDATA\Arke" -Filter '*crash*' -ErrorAction SilentlyContinue))
exit $bad
