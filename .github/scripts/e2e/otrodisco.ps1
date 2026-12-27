# Lo que se quita de un disco que no es el de Windows se queda en él: ni se copia a C: ni ocupa el doble.
# Con D: y con dos discos de mentira (VHD): uno que cambia de letra y se desenchufa, y otro en exFAT.
Write-Host "`n=================== Otro disco"

function OdLibre($letra) { [IO.DriveInfo]::new($letra).AvailableFreeSpace }
# Quién puede hacer qué en una carpeta y en lo que tiene dentro. Al mover algo, lo que heredaba puede quedar
# escrito como propio y en menos líneas: importa la suma, no de dónde le viene.
function OdPermisos($dir) {
  (@(Get-Item -LiteralPath $dir -Force) + @(Get-ChildItem -LiteralPath $dir -Recurse -Force) | ForEach-Object {
    $suma = @{}
    foreach ($a in (Get-Acl -LiteralPath $_.FullName).Access) {
      $quien = "$($a.IdentityReference) $($a.AccessControlType)"
      $suma[$quien] = [long]$suma[$quien] -bor [long]$a.FileSystemRights
    }
    "$($_.Name): " + (($suma.Keys | Sort-Object | ForEach-Object { "$_ $($suma[$_])" }) -join ", ")
  }) -join "; "
}
function OdInstala($raiz, $nombre, [long]$bytes) {
  Programa "$raiz\juego.exe"
  Archivo "$raiz\datos\nivel uno.txt" "los datos del juego"
  if ($bytes) { Bulto "$raiz\datos\juego.pak" $bytes 40 }
  $k = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$nombre"
  New-Item -Force $k | Out-Null
  foreach ($v in @{ DisplayName = $nombre; Publisher = "Raiz Otro Disco"; InstallLocation = $raiz; DisplayIcon = "$raiz\juego.exe"; UninstallString = "`"$raiz\no-esta.exe`"" }.GetEnumerator()) {
    New-ItemProperty $k -Name $v.Key -Value $v.Value -Force | Out-Null
  }
}
# Lo quita sin su desinstalador. Da el registro de lo guardado.
function OdQuita($nombre, $dir) {
  $u = RaizJson @("uninstall", $nombre, "--force", "--silent", "--yes") "$nombre uninstall --force"
  if (-not $u) { return }
  CompruebaRegistro $u.record $nombre
  Comprueba (-not (Test-Path -LiteralPath $dir)) "$nombre ya no está en $dir"
  $u.record
}
function OdDevuelve($id, $que) {
  $d = Raiz @("quarantine", "restore", $id)
  Comprueba ($d.code -eq 0) "$que quarantine restore -> código $($d.code) $($d.err)"
}
function OdDiskpart([string[]]$lineas) {
  $guion = Join-Path $env:RUNNER_TEMP "od.txt"
  $lineas | Set-Content $guion -Encoding ascii
  $out = diskpart /s $guion
  if ($LASTEXITCODE -ne 0) { Write-Host ($out -join "`n") }
  Start-Sleep 2
}

# ---- D:, con un juego de 3 GB. Se llama como su carpeta: fuera de los sitios de siempre, si no, Raíz no la marca sola.
$dir = "D:\RaizOtroDisco\Raiz Otro Disco"
$caja = 'D:\$Raiz'
OdInstala $dir "Raiz Otro Disco" 3GB
$huella = Huella $dir; $permisos = OdPermisos $dir; $deC = OdLibre "C"; $deD = OdLibre "D"
$reloj = [Diagnostics.Stopwatch]::StartNew()
$r = OdQuita "Raiz Otro Disco" $dir
$tarda = [int]$reloj.Elapsed.TotalSeconds
if ($r) {
  $gasta = [long](($deC - (OdLibre "C")) / 1MB)
  Comprueba ($gasta -lt 500) "guardar 3 GB de D: no gasta C: ($gasta MB, $tarda s)"
  Comprueba ((Get-ChildItem -LiteralPath "$caja\$($r.id)" -Recurse -File -Force | Measure-Object Length -Sum).Sum -gt 3GB) "los 3 GB están en $caja"
  Comprueba (-not (Get-ChildItem "$Quarantine\$($r.id)\files" -Recurse -File -Force -ErrorAction SilentlyContinue)) "y nada de D: en la carpeta de C:"
  $a = (Get-Item -LiteralPath $caja -Force).Attributes
  Comprueba ("$a" -match "Hidden" -and "$a" -match "System") "$caja no se ve ($a)"
  $quien = @((Get-Acl -LiteralPath $caja).Access | ForEach-Object { "$($_.IdentityReference)" } | Sort-Object -Unique)
  Comprueba ($quien.Count -eq 2 -and (Get-Acl -LiteralPath $caja).AreAccessRulesProtected) "en $caja solo entran Windows y los administradores: $($quien -join ', ')"
  $g = RaizJson @("disk", "D:") "disk D:"
  if ($g) { Comprueba ([long]($g.strata | Where-Object layer -eq "Kept" | Measure-Object bytes -Sum).Sum -gt 3GB) "el mapa de D: dice lo que guarda Raíz" }
  OdDevuelve $r.id "Raiz Otro Disco"
  Comprueba ((Huella $dir) -ceq $huella) "el juego vuelve igual"
  $ahora = OdPermisos $dir
  Comprueba ($ahora -ceq $permisos) "con los mismos permisos"
  if ($ahora -cne $permisos) { Write-Host "   antes: $permisos`n   ahora: $ahora" }
  Comprueba (-not (Test-Path -LiteralPath $caja)) "y $caja se va"
}
# Vaciarlo lo borra de D:.
$r = OdQuita "Raiz Otro Disco" $dir
if ($r) {
  $del = Raiz @("quarantine", "delete", $r.id)
  $gana = [long]((OdLibre "D") - $deD)
  Comprueba ($del.code -eq 0 -and $gana -gt 2900MB -and -not (Test-Path -LiteralPath $caja)) "vaciarlo deja D: con $([long]($gana / 1MB)) MB más: $($del.out) $($del.err)"
}

# ---- Una partida en D: que se lleva su desinstalador: vuelve la misma, no una copia.
$dir = "D:\RaizOtroDisco\Con partidas"
OdInstala $dir "Raiz Otro Disco Partidas" 0
Archivo "$dir\saves\uno.sav" "doscientas horas"
@'
using System.IO; using System.Reflection; using Microsoft.Win32;
class Q { static void Main() {
  string dir = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
  Directory.Delete(Path.Combine(dir, "saves"), true);
  File.Delete(Path.Combine(dir, "juego.exe"));
  RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64).DeleteSubKeyTree(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Raiz Otro Disco Partidas");
} }
'@ | Set-Content "$env:RUNNER_TEMP\od-quita.cs"
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$dir\quitar.exe" "$env:RUNNER_TEMP\od-quita.cs"
$k = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Raiz Otro Disco Partidas"
Set-ItemProperty $k UninstallString "`"$dir\quitar.exe`""
Set-ItemProperty $k QuietUninstallString "`"$dir\quitar.exe`" /S"
$numero = fsutil file queryFileID "$dir\saves\uno.sav"
$u = RaizJson @("uninstall", "Raiz Otro Disco Partidas", "--silent", "--yes") "Partidas uninstall"
if ($u) {
  Muestra $u.report
  Comprueba (-not (Test-Path "$dir\juego.exe")) "su desinstalador se ha ejecutado"
  Comprueba ((Get-Content "$dir\saves\uno.sav" -ErrorAction SilentlyContinue) -eq "doscientas horas") "la partida vuelve a su sitio"
  Comprueba ("$(fsutil file queryFileID "$dir\saves\uno.sav")" -ceq "$numero") "y es el mismo archivo, no una copia ($numero)"
  Comprueba (-not (Test-Path -LiteralPath $caja) -or -not (Get-ChildItem -LiteralPath $caja -Force | Where-Object { -not (Test-Path "$Quarantine\$($_.Name)") })) "la red de D: se ha recogido"
  Comprueba (-not (Get-ChildItem "$env:ProgramData\Raiz\red" -Force -ErrorAction SilentlyContinue)) "y la de C: también"
  if ($u.record) { Raiz @("quarantine", "delete", $u.record.id) | Out-Null }
}
Remove-Item "D:\RaizOtroDisco" -Recurse -Force -ErrorAction SilentlyContinue

# ---- Un disco que cambia de letra y se desenchufa
$vhd = "$env:RUNNER_TEMP\raiz-ntfs.vhdx"
OdDiskpart "create vdisk file=`"$vhd`" maximum=600 type=expandable", "select vdisk file=`"$vhd`"", "attach vdisk", "create partition primary", "format fs=ntfs quick label=RaizV", "assign letter=V"
if (-not (Test-Path "V:\")) { Fallo "no hay disco V: para probar" }
else {
  try {
    OdInstala "V:\Juegos\Viajero" "Raiz Viajero" 100MB
    $huella = Huella "V:\Juegos\Viajero"
    $r = OdQuita "Raiz Viajero" "V:\Juegos\Viajero"
    if ($r) {
      Comprueba (Test-Path -LiteralPath "V:\`$Raiz\$($r.id)") "lo de V: se queda en V:"
      OdDiskpart "select volume V", "remove letter=V", "assign letter=W"
      OdDevuelve $r.id "con otra letra"
      Comprueba ((Huella "W:\Juegos\Viajero") -ceq $huella) "vuelve a su disco, que ahora es W:"
      Comprueba (-not (Test-Path -LiteralPath 'W:\$Raiz')) "y no queda nada en W:\`$Raiz"
      OdDiskpart "select volume W", "remove letter=W", "assign letter=V"
    }
    $r = OdQuita "Raiz Viajero" "V:\Juegos\Viajero"
    if ($r) {
      OdDiskpart "select vdisk file=`"$vhd`"", "detach vdisk"
      $d = Raiz @("quarantine", "restore", $r.id)
      Comprueba ($d.code -ne 0 -and "$($d.out) $($d.err)" -match "no está puesto") "sin el disco no se devuelve, y se dice: $($d.out) $($d.err)"
      OdDiskpart "select vdisk file=`"$vhd`"", "attach vdisk"
      if (-not (Test-Path "V:\")) { OdDiskpart "select vdisk file=`"$vhd`"", "select partition 1", "assign letter=V" }
      OdDevuelve $r.id "con el disco otra vez"
      Comprueba ((Huella "V:\Juegos\Viajero") -ceq $huella) "vuelve igual"
    }
    # Mandarlo borrar sin tenerlo puesto: ya no sale en la lista, y lo suyo se va cuando vuelve.
    $r = OdQuita "Raiz Viajero" "V:\Juegos\Viajero"
    if ($r) {
      OdDiskpart "select vdisk file=`"$vhd`"", "detach vdisk"
      $d = Raiz @("quarantine", "delete", $r.id)
      Comprueba ($d.code -eq 0 -and "$($d.out)" -match "la próxima vez que abras Raíz") "sin el disco también se puede borrar: $($d.out) $($d.err)"
      Comprueba (@(RaizJson @("quarantine", "list") "quarantine list" | Where-Object id -eq $r.id).Count -eq 0) "y ya no sale en la lista"
      OdDiskpart "select vdisk file=`"$vhd`"", "attach vdisk"
      if (-not (Test-Path "V:\")) { OdDiskpart "select vdisk file=`"$vhd`"", "select partition 1", "assign letter=V" }
      Comprueba (Test-Path -LiteralPath "V:\`$Raiz\$($r.id)") "con el disco otra vez, sigue ahí"
      $d = Raiz @("quarantine", "purge", "--days", "9000")
      Comprueba ($d.code -eq 0 -and -not (Test-Path -LiteralPath 'V:\$Raiz') -and -not (Test-Path "$Quarantine\$($r.id)")) "y se acaba de borrar solo: $($d.out) $($d.err)"
    }
  } finally { OdDiskpart "select vdisk file=`"$vhd`"", "detach vdisk" }
}
Remove-Item "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Raiz Viajero" -Recurse -Force -ErrorAction SilentlyContinue

# ---- En exFAT no hay permisos: se copia a C:, como siempre
$vhd = "$env:RUNNER_TEMP\raiz-exfat.vhdx"
OdDiskpart "create vdisk file=`"$vhd`" maximum=600 type=expandable", "select vdisk file=`"$vhd`"", "attach vdisk", "create partition primary", "format fs=exfat quick label=RaizX", "assign letter=X"
if (-not (Test-Path "X:\")) { Fallo "no hay disco X: para probar" }
else {
  try {
    OdInstala "X:\Juegos\Camara" "Raiz Camara" 50MB
    $huella = Huella "X:\Juegos\Camara"
    $r = OdQuita "Raiz Camara" "X:\Juegos\Camara"
    if ($r) {
      Comprueba (-not (Test-Path -LiteralPath 'X:\$Raiz') -and (Get-ChildItem "$Quarantine\$($r.id)\files" -Recurse -File -Force)) "lo de un disco exFAT se guarda en C:"
      OdDevuelve $r.id "exFAT"
      Comprueba ((Huella "X:\Juegos\Camara") -ceq $huella) "vuelve igual"
    }
  } finally { OdDiskpart "select vdisk file=`"$vhd`"", "detach vdisk" }
}
Remove-Item "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Raiz Camara" -Recurse -Force -ErrorAction SilentlyContinue
