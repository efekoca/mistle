param([string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory $Out -Force | Out-Null
$Out = (Resolve-Path $Out).Path
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.IO.Pipes, System.Collections.Concurrent, System.Threading, System.Threading.Thread, System.Runtime.InteropServices, System.Console, System.Security.Principal.Windows, System.Diagnostics.Process, System.ComponentModel.Primitives -TypeDefinition @'
using System; using System.IO.Pipes; using System.Text; using System.Threading; using System.Collections.Concurrent; using System.Runtime.InteropServices;
public class Pipe {
  NamedPipeClientStream p; public ConcurrentQueue<string> Lines = new ConcurrentQueue<string>(); public volatile bool Closed;
  public Pipe(string name, int ms) {
    p = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous, System.Security.Principal.TokenImpersonationLevel.Identification);
    p.Connect(ms);
    var t = new Thread(() => { var buf = new byte[65536]; var acc = new System.IO.MemoryStream();
      try { while (true) { int n = p.ReadAsync(buf, 0, buf.Length).Result; if (n <= 0) break;
        for (int i = 0; i < n; i++) { if (buf[i] == 10) { Lines.Enqueue(Encoding.UTF8.GetString(acc.ToArray())); acc.SetLength(0); } else acc.WriteByte(buf[i]); } } } catch { }
      Closed = true; }); t.IsBackground = true; t.Start();
  }
  public void Send(string s) { var b = Encoding.UTF8.GetBytes(s + "\n"); p.WriteAsync(b, 0, b.Length).Wait(3000); p.Flush(); }
  public void Close() { p.Dispose(); }
}
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
[ComImport, Guid("B92B56A9-8B55-4E14-9A89-0199BBB6F93B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IDesktopWallpaper {
  void SetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string id, [MarshalAs(UnmanagedType.LPWStr)] string path);
  [return: MarshalAs(UnmanagedType.LPWStr)] string GetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string id);
  [return: MarshalAs(UnmanagedType.LPWStr)] string GetMonitorDevicePathAt(uint i);
  uint GetMonitorDevicePathCount();
  RECT GetMonitorRECT([MarshalAs(UnmanagedType.LPWStr)] string id);
  void SetBackgroundColor(uint c); uint GetBackgroundColor();
  void SetPosition(int p); int GetPosition();
}
[ComImport, Guid("C2CF3110-460E-4fc1-B9D0-8A1C0C9CC4BD")] class DesktopWallpaperClass { }
public static class Desk {
  static IDesktopWallpaper W() { return (IDesktopWallpaper)new DesktopWallpaperClass(); }
  public static string Get() { var w = W(); return w.GetWallpaper(w.GetMonitorDevicePathAt(0)); }
  public static int Pos() { return W().GetPosition(); }
  public static void Set(string path, int pos) { var w = W(); w.SetWallpaper(null, path); w.SetPosition(pos); }
  public static uint Count() { return W().GetMonitorDevicePathCount(); }
}
public static class U {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("kernel32.dll")] public static extern bool GetProcessHandleCount(IntPtr h, out uint n);
  [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr h, uint f);
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] public struct DEVMODE {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName; public ushort dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra; public uint dmFields; public int dmPositionX, dmPositionY; public uint dmDisplayOrientation, dmDisplayFixedOutput; public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName; public ushort dmLogPixels; public uint dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency, a, b, c, d, e, f, g, h; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool EnumDisplaySettings(string n, int m, ref DEVMODE d);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int ChangeDisplaySettings(ref DEVMODE d, uint f);
  public static int Mode(uint w, uint h) { var d = new DEVMODE(); d.dmSize = (ushort)Marshal.SizeOf(d); EnumDisplaySettings(null, -1, ref d); d.dmPelsWidth = w; d.dmPelsHeight = h; d.dmFields = 0x180000; return ChangeDisplaySettings(ref d, 0); }
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool SpiGet(uint a, uint p, out int v, uint f);
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool SpiSet(uint a, uint p, IntPtr v, uint f);
  public static bool Animated() { int v; SpiGet(0x1042, 0, out v, 0); return v != 0; }
  public static bool Animate(bool on) { return SpiSet(0x1043, 0, (IntPtr)(on ? 1 : 0), 3); }
  // Left, top, width and height of the window that takes clicks for an object, when the pointer is on one.
  public static int[] Hit(uint want) { int[] found = null; EnumWindows((h, l) => { uint pid; GetWindowThreadProcessId(h, out pid); if (pid == want && IsWindowVisible(h)) { var c = new StringBuilder(256); GetClassName(h, c, 256); if (c.ToString() == "MistleHitWindow") { RECT r; GetWindowRect(h, out r); found = new int[] { r.L, r.T, r.R - r.L, r.B - r.T }; } } return true; }, IntPtr.Zero); return found; }
  public static string Windows(uint want) { var sb = new StringBuilder(); EnumWindows((h, l) => { uint pid; GetWindowThreadProcessId(h, out pid); if (pid == want) { RECT r; GetWindowRect(h, out r); var c = new StringBuilder(256); GetClassName(h, c, 256); var t = new StringBuilder(256); GetWindowText(h, t, 256); sb.AppendLine(String.Format("{0} '{1}' vis={2} ex=0x{3:x} [{4},{5} {6}x{7}]", c, t, IsWindowVisible(h), GetWindowLong(h, -20), r.L, r.T, r.R - r.L, r.B - r.T)); } return true; }, IntPtr.Zero); return sb.ToString(); }
}
'@

$results = [System.Collections.Generic.List[string]]::new()
function Check($name, [bool]$ok, $detail = '') { $line = "$(if ($ok) {'PASS'} else {'FAIL'}) | $name | $detail"; $results.Add($line); Write-Host $line }
function Step($name, [scriptblock]$body) { Write-Host "== $name"; try { & $body } catch { Check $name $false "exception: $_ @ $($_.InvocationInfo.ScriptLineNumber)" } }
$shot = 0
function Shot($name) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = [System.Drawing.Bitmap]::new($b.Width, $b.Height); $g = [System.Drawing.Graphics]::FromImage($bmp)
  try { $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $script:shot++; $bmp.Save("$Out\$('{0:d2}' -f $script:shot)-$name.png") } catch { Write-Host "shot failed: $_" } finally { $g.Dispose(); $bmp.Dispose() }
}
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$pipeName = "Mistle-$sid"
$script:pipe = $null; $script:state = $null; $script:errors = [System.Collections.Generic.List[string]]::new()
function Connect { for ($i = 0; $i -lt 40; $i++) { try { $script:pipe = [Pipe]::new($pipeName, 500); return } catch { Start-Sleep -Milliseconds 250 } }; throw "no agent pipe" }
function Pump($seconds = 0.6) {
  $end = [DateTime]::UtcNow.AddSeconds($seconds); $line = $null
  do { while ($script:pipe.Lines.TryDequeue([ref]$line)) { $m = $line | ConvertFrom-Json; if ($m.type -eq 'state') { $script:state = $m } elseif ($m.type -eq 'error') { $script:errors.Add($m.message); $null } }; Start-Sleep -Milliseconds 30 } while ([DateTime]::UtcNow -lt $end)
}
function Send($json, $wait = 0.8) { $script:errors.Clear(); $script:pipe.Send($json); Pump $wait }
function Agent { Get-Process agent -ErrorAction SilentlyContinue | Select-Object -First 1 }
$launches = 0
function Launch { $script:launches++; Start-Process $Exe -RedirectStandardError "$Out\agent-$launches.err" -RedirectStandardOutput "$Out\agent-$launches.out"; Connect; Pump 2; Send '{"type":"refresh"}' 1 }
function WaitGone($s = 10) { for ($i = 0; $i -lt $s * 10; $i++) { if (-not (Agent)) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Vitals($label) { $p = Agent; if (-not $p) { return "$label gone" }; [uint32]$n = 0; [void][U]::GetProcessHandleCount($p.Handle, [ref]$n); "$label mem=$([int]($p.PrivateMemorySize64/1MB))MB handles=$n gdi=$([U]::GetGuiResources($p.Handle,0)) user=$([U]::GetGuiResources($p.Handle,1)) threads=$($p.Threads.Count) cpu=$([math]::Round($p.TotalProcessorTime.TotalSeconds,1))s" }
function Picture($path, $color) { $bmp = [System.Drawing.Bitmap]::new(1600, 900); $g = [System.Drawing.Graphics]::FromImage($bmp); $g.Clear($color); $g.FillEllipse([System.Drawing.Brushes]::White, 600, 250, 400, 400); $g.Dispose(); $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Jpeg); $bmp.Dispose() }

"OS $([Environment]::OSVersion.Version) | session $([System.Diagnostics.Process]::GetCurrentProcess().SessionId) | screen $([System.Windows.Forms.SystemInformation]::VirtualScreen) | explorer $(@(Get-Process explorer -ErrorAction SilentlyContinue).Count)"
Get-CimInstance Win32_VideoController | ForEach-Object { "GPU $($_.Name) $($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)@$($_.CurrentRefreshRate)" }
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe; Start-Sleep 5 }
$pics = 'C:\pics'; New-Item -ItemType Directory $pics -Force | Out-Null
Picture "$pics\first.jpg" ([System.Drawing.Color]::DarkSlateBlue); Picture "$pics\second.jpg" ([System.Drawing.Color]::DarkOliveGreen)
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 1

