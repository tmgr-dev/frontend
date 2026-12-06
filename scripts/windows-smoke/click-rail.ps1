param([string]$Out = 'smoke-out')
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class Mouse {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(int flags, int dx, int dy, int data, int extra);
  public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, 0); mouse_event(4, 0, 0, 0, 0); }
}
'@
function Shot($name) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save("$Out/$name.png")
}
Start-Sleep -Seconds 20
Shot '0-start'
$rail = [ordered]@{ manager = 175; terminal = 229 }
foreach ($k in $rail.Keys) {
  [Mouse]::Click(43, $rail[$k])
  Start-Sleep -Seconds 8
  Shot "1-$k"
  if ($k -eq 'manager' -or $k -eq 'terminal') { [System.Windows.Forms.SendKeys]::SendWait('%{F4}'); Start-Sleep -Seconds 3; Shot "1-$k-closed" }
}
[Mouse]::Click(139, 171)
Start-Sleep -Seconds 6
Shot '2-board'
[Mouse]::Click(43, 100)
Start-Sleep -Seconds 5
Shot '3-pages'
