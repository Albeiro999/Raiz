# Preguntas a un Windows de verdad antes de programar la 1.1. Se quita cuando estén contestadas.
$ErrorActionPreference = 'Continue'
$T = Join-Path $env:RUNNER_TEMP 'sonda'
New-Item -ItemType Directory -Force $T | Out-Null
Set-Location $T

@'
using System; using System.Collections.Generic; using System.Diagnostics; using System.IO; using System.Runtime.InteropServices; using System.Text; using System.Threading;
using Microsoft.Win32.SafeHandles;
static class P {
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern SafeFileHandle CreateFileW(string n, uint a, uint s, IntPtr sa, uint c, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetFileInformationByHandleEx(SafeFileHandle h, int cls, byte[] buf, int size);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern uint GetCompressedFileSizeW(string n, out uint high);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool GetDiskFreeSpaceExW(string n, out ulong a, out ulong t, out ulong f);
  [StructLayout(LayoutKind.Sequential)] struct Reg { public uint Size; public IntPtr Name; public IntPtr Version; public IntPtr RootId; public uint RootLen; public IntPtr FileId; public uint FileLen; public Guid Provider; }
  [StructLayout(LayoutKind.Sequential)] struct Pol { public uint Size; public ushort HydP; public ushort HydM; public ushort PopP; public ushort PopM; public uint InSync; public uint Hard; public uint Mgmt; }
  [DllImport("cldapi.dll", CharSet=CharSet.Unicode)] static extern int CfRegisterSyncRoot(string path, ref Reg r, ref Pol p, uint flags);
  [DllImport("cldapi.dll", CharSet=CharSet.Unicode)] static extern int CfUnregisterSyncRoot(string path);
  [DllImport("cldapi.dll")] static extern int CfConvertToPlaceholder(SafeFileHandle h, byte[] id, uint len, uint flags, IntPtr usn, IntPtr ov);
  public class E { public string Name; public uint Attr; public uint Tag; public long Size; public long Alloc; }
  public static List<E> List(string dir, byte[] buf) {
    var o = new List<E>();
    using (var h = CreateFileW(@"\\?\" + dir, 1, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero)) {
      if (h.IsInvalid) return null;
      while (GetFileInformationByHandleEx(h, 14, buf, buf.Length)) {
        int at = 0;
        while (true) {
          int next = BitConverter.ToInt32(buf, at); uint attr = BitConverter.ToUInt32(buf, at + 56); int len = BitConverter.ToInt32(buf, at + 60);
          string n = Encoding.Unicode.GetString(buf, at + 68, len);
          if (n != "." && n != "..") o.Add(new E { Name = n, Attr = attr, Tag = (attr & 0x400) != 0 ? BitConverter.ToUInt32(buf, at + 64) : 0, Size = BitConverter.ToInt64(buf, at + 40), Alloc = BitConverter.ToInt64(buf, at + 48) });
          if (next == 0) break; at += next;
        }
      }
    }
    return o;
  }
  static long OnDisk(string f) { uint hi; uint lo = GetCompressedFileSizeW(@"\\?\" + f, out hi); if (lo == 0xFFFFFFFF && Marshal.GetLastWin32Error() != 0) return -1; return ((long)hi << 32) | lo; }
  static void Show(string dir) {
    foreach (var e in List(dir, new byte[65536])) Console.WriteLine("  {0,-22} attr={1:X8} tag={2:X8} size={3} alloc={4} getcompressed={5}", e.Name, e.Attr, e.Tag, e.Size, e.Alloc, (e.Attr & 16) != 0 ? 0 : OnDisk(Path.Combine(dir, e.Name)));
  }
  static void Walk(string root, int threads) {
    var sw = Stopwatch.StartNew(); var q = new Stack<string>(); q.Push(root); int busy = 0; long files = 0, dirs = 0, logical = 0, alloc = 0, denied = 0, zero = 0, big = 0; var gate = new object();
    var ts = new List<Thread>();
    for (int i = 0; i < threads; i++) { var t = new Thread(delegate() {
      var buf = new byte[65536];
      while (true) {
        string d; lock (gate) { while (q.Count == 0) { if (busy == 0) { Monitor.PulseAll(gate); return; } Monitor.Wait(gate); } d = q.Pop(); busy++; }
        var l = List(d, buf); long f = 0, s = 0, a = 0, z = 0, b = 0; var sub = new List<string>();
        if (l != null) foreach (var e in l) {
          if ((e.Attr & 16) != 0) { if ((e.Attr & 0x400) == 0 || (e.Tag & 0x20000000) == 0) sub.Add(d.EndsWith("\\") ? d + e.Name : d + "\\" + e.Name); }
          else { f++; s += e.Size; a += e.Alloc; if (e.Alloc == 0 && e.Size > 0) z++; if (e.Alloc > e.Size + 65536) b++; }
        }
        lock (gate) { if (l == null) denied++; dirs++; files += f; logical += s; alloc += a; zero += z; big += b; foreach (var x in sub) q.Push(x); busy--; Monitor.PulseAll(gate); }
      } }); t.Start(); ts.Add(t); }
    foreach (var t in ts) t.Join();
    Console.WriteLine("  {0} con {1} hilos: {2} ms, {3} archivos, {4} carpetas ({5} sin permiso), lógico {6:N0}, asignado {7:N0}, asignado 0 con tamaño {8}, asignado de más {9}", root, threads, sw.ElapsedMilliseconds, files, dirs, denied, logical, alloc, zero, big);
  }
  static int Convert(string path, bool dir, uint flags) {
    using (var h = CreateFileW(path, 0x40000000 | 0x80000000, 7, IntPtr.Zero, 3, dir ? 0x02000000u : 0u, IntPtr.Zero)) {
      if (h.IsInvalid) { Console.WriteLine("  no se abre " + path + " " + Marshal.GetLastWin32Error()); return -1; }
      return CfConvertToPlaceholder(h, new byte[] { 1, 2, 3, 4 }, 4, flags, IntPtr.Zero, IntPtr.Zero);
    }
  }
  static void Main(string[] a) {
    if (a[0] == "lista") Show(a[1]);
    if (a[0] == "anda") { ulong x, t, f; GetDiskFreeSpaceExW(a[1], out x, out t, out f); Console.WriteLine("  ocupado {0:N0} de {1:N0}", t - f, t); foreach (var n in a[2].Split(',')) Walk(a[1], int.Parse(n)); }
    if (a[0] == "nube") {
      string r = a[1]; Directory.CreateDirectory(r + @"\sub\dentro"); File.WriteAllBytes(r + @"\sub\aqui.bin", new byte[300000]); File.WriteAllBytes(r + @"\sub\nube.bin", new byte[300000]); File.WriteAllBytes(r + @"\sub\dentro\otro.bin", new byte[100000]);
      var reg = new Reg { Name = Marshal.StringToHGlobalUni("Sonda"), Version = Marshal.StringToHGlobalUni("1"), Provider = Guid.NewGuid() }; reg.Size = (uint)Marshal.SizeOf(reg);
      var pol = new Pol { HydP = 2, PopP = 3 }; pol.Size = (uint)Marshal.SizeOf(pol);
      Console.WriteLine("  registrar: {0:X8}", CfRegisterSyncRoot(r, ref reg, ref pol, 0));
      Console.WriteLine("  sub: {0:X8}", Convert(r + @"\sub", true, 1)); Console.WriteLine("  sub\\dentro: {0:X8}", Convert(r + @"\sub\dentro", true, 1));
      Console.WriteLine("  aqui: {0:X8}", Convert(r + @"\sub\aqui.bin", false, 1)); Console.WriteLine("  nube: {0:X8}", Convert(r + @"\sub\nube.bin", false, 3)); Console.WriteLine("  otro: {0:X8}", Convert(r + @"\sub\dentro\otro.bin", false, 1));
      Console.WriteLine("  la raíz, desde fuera:"); Show(Path.GetDirectoryName(r)); Console.WriteLine("  dentro:"); Show(r); Console.WriteLine("  dentro de sub:"); Show(r + @"\sub");
      foreach (var f in new[] { r, r + @"\sub", r + @"\sub\aqui.bin", r + @"\sub\nube.bin" }) Console.WriteLine("  .NET dice de {0}: {1}", f, File.GetAttributes(f));
      try { Directory.Move(r + @"\sub\dentro", Path.GetDirectoryName(r) + @"\fuera"); Console.WriteLine("  mover una carpeta de la nube fuera: bien"); Show(Path.GetDirectoryName(r) + @"\fuera"); } catch (Exception e) { Console.WriteLine("  mover fuera: " + e.Message); }
      try { File.Move(r + @"\sub\nube.bin", Path.GetDirectoryName(r) + @"\nube-fuera.bin"); Console.WriteLine("  mover lo que solo está en la nube: bien"); } catch (Exception e) { Console.WriteLine("  mover lo de la nube: " + e.Message); }
      try { File.Delete(r + @"\sub\aqui.bin"); Console.WriteLine("  borrar un archivo: bien"); } catch (Exception e) { Console.WriteLine("  borrar: " + e.Message); }
      Console.WriteLine("  quitar registro: {0:X8}", CfUnregisterSyncRoot(r));
    }
  }
}
'@ | Set-Content -Encoding utf8 sonda.cs
$csc = "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
& $csc /nologo /platform:x64 /out:sonda.exe sonda.cs

function Titulo($t) { Write-Host "`n=== $t" }
Titulo 'Equipo'
[Environment]::OSVersion.VersionString; (Get-CimInstance Win32_OperatingSystem).Caption
Get-CimInstance Win32_LogicalDisk | Format-Table DeviceID, DriveType, FileSystem, VolumeName, Size, FreeSpace | Out-String | Write-Host

Titulo 'Lo que ocupa cada clase de archivo'
$D = Join-Path $T 'tipos'; New-Item -ItemType Directory -Force $D | Out-Null
[IO.File]::WriteAllBytes("$D\chico.txt", [byte[]](1..100)); [IO.File]::WriteAllBytes("$D\normal.bin", (New-Object byte[] 1000000))
$r = New-Object byte[] 4000000; for ($i = 0; $i -lt $r.Length; $i++) { $r[$i] = [byte](($i -shr 6) -band 255) }
[IO.File]::WriteAllBytes("$D\ntfs.bin", $r); compact /c "$D\ntfs.bin" | Out-Null
[IO.File]::WriteAllBytes("$D\lzx.bin", $r); compact /c /exe:lzx "$D\lzx.bin" | Out-Null
[IO.File]::WriteAllBytes("$D\xpress.bin", $r); compact /c /exe:xpress8k "$D\xpress.bin" | Out-Null
$f = [IO.File]::Create("$D\hueco.bin"); fsutil sparse setflag "$D\hueco.bin" | Out-Null; $f.SetLength(500000000); $f.Close(); fsutil sparse setflag "$D\hueco.bin"; fsutil file seteof "$D\hueco.bin" 500000000
New-Item -ItemType HardLink -Path "$D\enlace-duro.bin" -Target "$D\normal.bin" | Out-Null
.\sonda.exe lista $D

Titulo 'Recorrer el disco entero'
.\sonda.exe anda 'C:\' '8,8,1,4,16'
if (Test-Path 'D:\') { .\sonda.exe anda 'D:\' '8' }

Titulo 'Carpetas de OneDrive (Cloud Files)'
New-Item -ItemType Directory -Force "$T\cuenta" | Out-Null
.\sonda.exe nube "$T\cuenta\nube"
"  pwsh recorre: " + @(Get-ChildItem -Recurse "$T\cuenta" -ErrorAction SilentlyContinue).Count

Titulo 'Puntos de restauración'
try { Get-CimInstance Win32_ShadowStorage -ErrorAction Stop | Format-List * | Out-String | Write-Host } catch { "  $_" }
vssadmin list shadowstorage

Titulo 'Almacenamiento reservado y archivos de la raíz'
fsutil storagereserve query C:
Get-ChildItem -Force C:\ | Format-Table Mode, Length, Name | Out-String | Write-Host

Titulo 'Optimización de distribución'
Get-Command *DeliveryOptimization* -ErrorAction SilentlyContinue | Format-Table Name, Version | Out-String | Write-Host
try { Get-DeliveryOptimizationPerfSnap -ErrorAction Stop | Format-List * | Out-String | Write-Host } catch { "  $_" }
try { Get-DeliveryOptimizationStatus -ErrorAction Stop | Select-Object -First 2 | Format-List * | Out-String | Write-Host } catch { "  $_" }
Get-Service DoSvc -ErrorAction SilentlyContinue | Format-Table Status, StartType, Name | Out-String | Write-Host

Titulo 'Una app de la Store y lo que guarda'
reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v AllowDevelopmentWithoutDevLicense /t REG_DWORD /d 1 /f | Out-Null
$A = Join-Path $T 'app'; New-Item -ItemType Directory -Force $A | Out-Null
Copy-Item sonda.exe "$A\app.exe"
$png = [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==')
[IO.File]::WriteAllBytes("$A\logo.png", $png)
@'
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="Raiz.Sonda" Publisher="CN=Sonda" Version="1.0.0.0" ProcessorArchitecture="x64"/>
  <Properties><DisplayName>Sonda de Raiz</DisplayName><PublisherDisplayName>Sonda</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"/></Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications><Application Id="App" Executable="app.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements DisplayName="Sonda de Raiz" Description="x" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png"/></Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
'@ | Set-Content -Encoding utf8 "$A\AppxManifest.xml"
try {
  Add-AppxPackage -Register "$A\AppxManifest.xml" -ErrorAction Stop
  $k = Get-AppxPackage Raiz.Sonda; $k | Format-List Name, PackageFullName, PackageFamilyName, SignatureKind, Status, InstallLocation, IsDevelopmentMode | Out-String | Write-Host
  $pk = "$env:LOCALAPPDATA\Packages\$($k.PackageFamilyName)"
  function Dentro($t) { "  $t"; if (Test-Path $pk) { Get-ChildItem -Recurse -Force $pk | ForEach-Object { "    $($_.FullName.Substring($pk.Length)) $($_.Length)" } } else { '    no hay carpeta' } }
  Dentro 'recién registrada'
  New-Item -ItemType Directory -Force "$pk\LocalState\notas" | Out-Null
  Set-Content "$pk\LocalState\notas\mia.txt" 'nota'; Set-Content "$pk\LocalState\plum.sqlite" 'base'
  icacls "$pk\LocalState"; icacls "$pk\LocalState\notas\mia.txt"
  New-Item -ItemType Directory -Force "$T\red" | Out-Null
  New-Item -ItemType HardLink -Path "$T\red\mia.txt" -Target "$pk\LocalState\notas\mia.txt" | Out-Null
  Remove-AppxPackage $k.PackageFullName -ErrorAction Stop
  Dentro 'después de quitarla'
  "  la red: $(Get-Content "$T\red\mia.txt")"; icacls "$T\red\mia.txt"
  # Se devuelve a mano y se vuelve a instalar.
  New-Item -ItemType Directory -Force "$pk\LocalState\notas" | Out-Null
  New-Item -ItemType HardLink -Path "$pk\LocalState\notas\mia.txt" -Target "$T\red\mia.txt" | Out-Null
  icacls "$pk"; icacls "$pk\LocalState"
  Add-AppxPackage -Register "$A\AppxManifest.xml" -ErrorAction Stop
  Dentro 'devuelta y vuelta a instalar'
  icacls "$pk"; icacls "$pk\LocalState"; icacls "$pk\LocalState\notas\mia.txt"
  "  se lee: $(Get-Content "$pk\LocalState\notas\mia.txt")"
  # ¿Qué pasa si se devuelve con la app ya instalada otra vez?
  Remove-AppxPackage (Get-AppxPackage Raiz.Sonda).PackageFullName -ErrorAction Stop
  Dentro 'quitada otra vez'
  try { Add-AppxPackage -Register "$A\AppxManifest.xml" -ErrorAction Stop; Set-Content "$pk\LocalState\otra.txt" 'x'; Remove-AppxPackage (Get-AppxPackage Raiz.Sonda).PackageFullName -PreserveApplicationData -ErrorAction Stop; Dentro 'con -PreserveApplicationData' } catch { "  preservar: $_" }
} catch { "  ERROR $_" ; Get-AppxLastError | Out-String | Write-Host }
exit 0
