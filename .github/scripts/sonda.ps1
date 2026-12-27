# Preguntas a un Windows de verdad mientras se programa la 1.1. Se quita cuando estén contestadas.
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
function Permisos($path) { (Get-Acl -LiteralPath $path).GetSecurityDescriptorSddlForm("Access") }
function Dice($que, $raiz) {
  Write-Host "--- $que"
  foreach ($r in "", "\sub", "\sub\a.txt", "\suya", "\suya\b.txt", "\sola") { if (Test-Path -LiteralPath "$raiz$r") { Write-Host ("   {0,-14} {1}" -f ($r ? $r : "(ella)"), (Permisos "$raiz$r")) } }
}

foreach ($sitio in @(@("$env:ProgramData\RaizSonda", "$env:APPDATA\RaizSondaSuya"), @("D:\RaizSonda", "D:\RaizSondaSuya"))) {
  $caja, $suya = $sitio
  Write-Host "`n=================== $suya -> $caja"
  [S]::Make($caja, $privada)
  New-Item -ItemType Directory -Force "$suya\sub", "$suya\suya", "$suya\sola" | Out-Null
  Set-Content "$suya\sub\a.txt" "a"; Set-Content "$suya\suya\b.txt" "b"
  # Una con un permiso propio y otra que no hereda.
  icacls "$suya\suya" /grant "*S-1-5-32-546:(OI)(CI)R" | Out-Null
  icacls "$suya\sola" /inheritance:r /grant "*S-1-5-32-546:(OI)(CI)F" /grant "*S-1-5-32-544:(OI)(CI)F" | Out-Null
  Dice "como estaba" $suya
  [S]::Move($suya, "$caja\1")
  Dice "recién guardada" "$caja\1"
  [S]::Set($caja, $privada, 0x80000004L)
  Dice "después de volver a poner los mismos permisos a la caja" "$caja\1"
  [S]::Move("$caja\1", $suya)
  Dice "devuelta" $suya
  [S]::Move($suya, "$caja\1")
  # Alguien entra con «Continuar» y Raíz los devuelve.
  icacls $caja /grant "*S-1-5-32-546:(OI)(CI)R" | Out-Null
  Dice "alguien abrió la caja" "$caja\1"
  [S]::Set($caja, $privada, 0x80000004L)
  Dice "y Raíz la cerró" "$caja\1"
  [S]::Move("$caja\1", $suya)
  Dice "devuelta" $suya
  # El arreglo: sus permisos propios y los que hereda del sitio en el que está.
  $propios = "D:" + -join ([regex]::Matches((Permisos $suya), '\([^()]*\)').Value | Where-Object { $_ -notmatch '^\(\w+;[A-Z]*ID' })
  Write-Host "   propios de ella: $propios"
  [S]::Set($suya, $(if ($propios -eq "D:") { "D:AI" } else { $propios }), 0x20000004L)
  Dice "arreglada" $suya
  Remove-Item -LiteralPath $suya, $caja -Recurse -Force
}

# Lo mismo con un archivo suelto.
$caja = "$env:ProgramData\RaizSonda"; $f = "$env:APPDATA\raiz-sonda.txt"
[S]::Make($caja, $privada); Set-Content $f "x"
Write-Host "`n=================== $f"; Write-Host "   $(Permisos $f)"
[S]::Move($f, "$caja\1.txt"); [S]::Set($caja, $privada, 0x80000004L); [S]::Move("$caja\1.txt", $f)
Write-Host "   $(Permisos $f)"
[S]::Set($f, "D:AI", 0x20000004L)
Write-Host "   $(Permisos $f)"
Remove-Item -LiteralPath $f, $caja -Recurse -Force
exit 0
