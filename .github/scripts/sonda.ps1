# Preguntas a un Windows de verdad mientras se programa la 1.1. Se quita cuando estén contestadas.
# Lo que se devuelve, ¿vuelve con los permisos que tenía?
$ErrorActionPreference = 'Continue'

Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.Runtime.InteropServices;
public static class S {
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string s, uint rev, out IntPtr sd, IntPtr len);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool GetSecurityDescriptorDacl(IntPtr sd, out int present, out IntPtr acl, out int def);
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] static extern uint SetNamedSecurityInfoW(string name, int type, uint what, IntPtr owner, IntPtr group, IntPtr dacl, IntPtr sacl);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateDirectoryW(string path, ref SA sa);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool MoveFileExW(string a, string b, uint flags);
  [StructLayout(LayoutKind.Sequential)] struct SA { public int Len; public IntPtr Sd; public int Inherit; }
  static IntPtr Sd(string s) { IntPtr sd; if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(s, 1, out sd, IntPtr.Zero)) throw new Win32Exception(); return sd; }
  public static void Make(string path, string sddl) { var sa = new SA { Sd = Sd(sddl) }; sa.Len = Marshal.SizeOf(sa); if (!CreateDirectoryW(path, ref sa)) throw new Win32Exception(); }
  // what: 4 = DACL; 0x80000000 = sin heredar; 0x20000000 = heredando.
  public static void Set(string path, string sddl, uint what) {
    int present, def; IntPtr acl; GetSecurityDescriptorDacl(Sd(sddl), out present, out acl, out def);
    uint r = SetNamedSecurityInfoW(path, 1, what, IntPtr.Zero, IntPtr.Zero, acl, IntPtr.Zero); if (r != 0) throw new Win32Exception((int)r);
  }
  public static void Move(string a, string b) { if (!MoveFileExW(a, b, 0)) throw new Win32Exception(); }
}
'@

Write-Host (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) $($_.Version)" })
$privada = "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
$caja = "$env:ProgramData\RaizSonda"
function Permisos($path) { (Get-Acl -LiteralPath $path).GetSecurityDescriptorSddlForm("Access") }
function Foto($raiz) {
  $f = [ordered]@{}
  foreach ($r in "", "\sub", "\sub\a.txt", "\suya", "\suya\b.txt", "\sola", "\sola\c.txt") { if (Test-Path -LiteralPath "$raiz$r") { $f[$r ? $r : "(ella)"] = Permisos "$raiz$r" } }
  $f
}
function Dice($f) { foreach ($k in $f.Keys) { Write-Host ("     {0,-14} {1}" -f $k, $f[$k]) } }
function Compara($que, $antes, $ahora) {
  $mal = @($antes.Keys | Where-Object { $antes[$_] -cne $ahora[$_] })
  if ($mal) { Write-Host "   CAMBIA $que"; foreach ($k in $mal) { Write-Host ("     {0,-14} {1}" -f $k, $ahora[$k]) } } else { Write-Host "   IGUAL  $que" }
}
function Cierra { [S]::Set($caja, $privada, 0x80000004L) }
function Propios($path) {
  $p = "D:" + -join ([regex]::Matches((Permisos $path), '\([^()]*\)').Value | Where-Object { $_ -notmatch '^\(\w+;[A-Z]*ID' })
  if ($p -eq "D:") { "D:AI" } else { $p }
}

[S]::Make($caja, $privada)
Write-Host "la caja recién creada:      $(Permisos $caja)"
Cierra
Write-Host "la caja, puesta otra vez:   $(Permisos $caja)"
New-Item -ItemType Directory "$caja\quarantine\vieja\files\1", "$caja\red\vieja" -Force | Out-Null
[S]::Make("$caja\quarantine\nueva", $privada); New-Item -ItemType Directory "$caja\quarantine\nueva\files\1" -Force | Out-Null
[S]::Make("$caja\red\nueva", $privada)
Write-Host "una de dentro, de la 1.0:   $(Permisos "$caja\quarantine\vieja")"
Write-Host "una de dentro, sellada:     $(Permisos "$caja\quarantine\nueva")"

foreach ($suya in "$env:ProgramFiles\RaizSondaSuya", "$env:ProgramData\RaizSondaSuya", "C:\RaizSondaSuya", "$env:APPDATA\RaizSondaSuya") {
  Write-Host "`n=================== $suya"
  New-Item -ItemType Directory -Force "$suya\sub", "$suya\suya", "$suya\sola" | Out-Null
  Set-Content "$suya\sub\a.txt" "a"; Set-Content "$suya\suya\b.txt" "b"; Set-Content "$suya\sola\c.txt" "c"
  icacls "$suya\suya" /grant "*S-1-5-32-546:(OI)(CI)R" | Out-Null
  icacls "$suya\sola" /inheritance:r /grant "*S-1-5-32-546:(OI)(CI)F" /grant "*S-1-5-32-544:(OI)(CI)F" | Out-Null
  $antes = Foto $suya
  Dice $antes
  # La red: otro nombre del mismo archivo, con el archivo en su sitio.
  New-Item -ItemType HardLink -Path "$caja\red\nueva\1" -Target "$suya\sub\a.txt" | Out-Null
  Cierra; Compara "un archivo en su sitio, con la red sellada" $antes (Foto $suya)
  Remove-Item "$caja\red\nueva\1"
  # La caja nueva, sellada.
  $sitio = "$caja\quarantine\nueva\files\1\x"
  [S]::Move($suya, $sitio); Cierra; [S]::Move($sitio, $suya)
  Compara "devuelta de una carpeta sellada" $antes (Foto $suya)
  # Alguien entró en la sellada con «Continuar» y Raíz la vuelve a cerrar.
  [S]::Move($suya, $sitio)
  icacls "$caja\quarantine\nueva" /grant "*S-1-5-32-545:(OI)(CI)F" | Out-Null
  [S]::Set("$caja\quarantine\nueva", $privada, 0x80000004L)
  [S]::Move($sitio, $suya)
  Compara "devuelta de una sellada que alguien abrió" $antes (Foto $suya)
  [S]::Set($suya, (Propios $suya), 0x20000004L)
  Compara "  y arreglada" $antes (Foto $suya)
  # La red de la 1.0.
  New-Item -ItemType HardLink -Path "$caja\red\vieja\1" -Target "$suya\sub\a.txt" | Out-Null
  Cierra; Compara "un archivo en su sitio, con la red de la 1.0" $antes (Foto $suya)
  Remove-Item "$caja\red\vieja\1"
  # La caja de la 1.0.
  $sitio = "$caja\quarantine\vieja\files\1\x"
  [S]::Move($suya, $sitio); Compara "recién guardada en la de la 1.0" $antes (Foto $sitio)
  Cierra; [S]::Move($sitio, $suya)
  Compara "devuelta de la 1.0" $antes (Foto $suya)
  [S]::Set($suya, (Propios $suya), 0x20000004L)
  Compara "  y arreglada" $antes (Foto $suya)
  Remove-Item -LiteralPath $suya -Recurse -Force
}

# ¿Y un archivo suelto?
Write-Host "`n=================== un archivo suelto en Archivos de programa"
$f = "$env:ProgramFiles\raiz-sonda.txt"; $sitio = "$caja\quarantine\vieja\files\1\x.txt"
Set-Content $f "x"; Write-Host "   $(Permisos $f)"
[S]::Move($f, $sitio); Cierra; [S]::Move($sitio, $f)
Write-Host "   devuelto:  $(Permisos $f)"
[S]::Set($f, (Propios $f), 0x20000004L)
Write-Host "   arreglado: $(Permisos $f)"
Remove-Item -LiteralPath $f, $caja -Recurse -Force
exit 0
