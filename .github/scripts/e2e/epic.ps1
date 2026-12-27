# E: juegos de Epic inventados, como los deja el lanzador: su apunte en ProgramData y, dentro de cada
# juego, la lista de lo que puso. Al quitarlos solo se va lo de la lista; quitar el lanzador no se los lleva.
Write-Host "`n=================== Juegos de Epic"

# La lista binaria de `.egstore`. $como: 1, comprimida; 2, cifrada (Raíz no puede leerla).
function EpicTexto([IO.BinaryWriter]$w, [string]$s) {
  if (-not $s) { $w.Write([int]0) }
  elseif ($s -cmatch '^[\x00-\x7F]+$') { $w.Write([int]($s.Length + 1)); $w.Write([Text.Encoding]::ASCII.GetBytes($s)); $w.Write([byte]0) }
  else { $w.Write([int](-($s.Length + 1))); $w.Write([Text.Encoding]::Unicode.GetBytes("$s`0")) }
}
# Cada bloque empieza por lo que mide, contando ese número.
function EpicBloque([IO.BinaryWriter]$w, [scriptblock]$dentro) {
  $m = [IO.MemoryStream]::new(); $b = [IO.BinaryWriter]::new($m)
  & $dentro $b
  $w.Write([uint32]($m.Length + 4)); $w.Write($m.ToArray())
}
function EpicLista([Collections.IDictionary]$archivos, [int]$como) {
  $m = [IO.MemoryStream]::new(); $w = [IO.BinaryWriter]::new($m)
  EpicBloque $w { param($b)
    $b.Write([byte]0); $b.Write([uint32]21); $b.Write([byte[]]::new(5))
    foreach ($s in "Juego", "1.0", "juego.exe", "") { EpicTexto $b $s }
  }
  EpicBloque $w { param($b) $b.Write([byte]0); $b.Write([uint32]0) }
  EpicBloque $w { param($b)
    $b.Write([byte]2); $b.Write([uint32]$archivos.Count)
    foreach ($n in $archivos.Keys) { EpicTexto $b $n }
    foreach ($n in $archivos.Keys) { EpicTexto $b "" }
    $b.Write([byte[]]::new($archivos.Count * 21))
    foreach ($n in $archivos.Keys) { $b.Write([uint32]0) }
    foreach ($n in $archivos.Keys) {
      $mide = [uint32]$archivos[$n]
      $b.Write([uint32]1)
      EpicBloque $b { param($t) $t.Write([byte[]]::new(16)); $t.Write([uint32]0); $t.Write($mide) }
    }
    $b.Write([byte[]]::new($archivos.Count * 40))
  }
  $cuerpo = $m.ToArray(); $entero = $cuerpo.Length
  if ($como -band 1) {
    $z = [IO.MemoryStream]::new()
    $c = [IO.Compression.ZLibStream]::new($z, [IO.Compression.CompressionMode]::Compress)
    $c.Write($cuerpo, 0, $cuerpo.Length); $c.Dispose()
    $cuerpo = $z.ToArray()
  }
  $s = [IO.MemoryStream]::new(); $h = [IO.BinaryWriter]::new($s)
  $h.Write([uint32]0x44BEC00CL); $h.Write([uint32]41); $h.Write([uint32]$entero); $h.Write([uint32]$cuerpo.Length)
  $h.Write([byte[]]::new(20)); $h.Write([byte]$como); $h.Write([uint32]21); $h.Write($cuerpo)
  , $s.ToArray()
}
# El apunte del lanzador. InstallSize miente a propósito: el tamaño tiene que salir del disco.
function EpicApunte($app, $titulo, $dir, $guid) {
  [ordered]@{ FormatVersion = 0; bIsIncompleteInstall = $false; AppVersionString = "1.2"; LaunchExecutable = "juego.exe"; AppName = $app
    MainGameAppName = $app; DisplayName = $titulo; AppCategories = @("public", "games", "applications"); InstallationGuid = $guid
    InstallLocation = $dir; ManifestLocation = "$dir/.egstore"; InstallSize = 7 } | ConvertTo-Json
}

$epicMenu = "$env:ProgramData\Epic"
$apuntes = "$epicMenu\EpicGamesLauncher\Data\Manifests"
$clave = "HKLM:\SOFTWARE\Epic Games\EpicGamesLauncher"
$lanz = "${env:ProgramFiles(x86)}\Epic Games\Launcher"
$lanzDatos = "$env:LOCALAPPDATA\EpicGamesLauncher"
$entrada = "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\RaizEpicLanzador"
$uno = "$env:ProgramFiles\Epic Games\RaizUno"; $dos = "D:\Epic Games\RaizDos"; $tres = "D:\Epic Games\RaizTres"; $cuatro = "$env:ProgramFiles\Epic Games\RaizCuatro"
$docsEpic = "$Docs\RaizEpicDocs"
$guids = @{ RaizUno = "A1111111111111111111111111111111"; RaizDos = "B2222222222222222222222222222222"
  RaizTres = "C3333333333333333333333333333333"; RaizCuatro = "D4444444444444444444444444444444" }
$titulos = @{ RaizUno = "Raiz Juego Uno"; RaizDos = "Raiz Juego Dos"; RaizTres = "Raiz Juego Tres"; RaizCuatro = "Raiz Juego Cuatro" }
$hace = (Get-Date).AddDays(-30)
# Lo que ya hubiera en la máquina no se borra al acabar.
$habia = @{ datos = Test-Path -LiteralPath $epicMenu; clave = Test-Path "HKLM:\SOFTWARE\Epic Games" }
$epicRecords = [Collections.Generic.List[string]]::new()
$proc = $null

# Un archivo de $mide bytes puesto hace un mes, como lo deja el instalador.
function EpicPon($ruta, [long]$mide) {
  Bulto $ruta $mide
  [IO.File]::SetLastWriteTime($ruta, $hace)
}
# $archivos: lo que va en la lista además del ejecutable (ruta con «/» -> bytes).
function EpicJuego($app, $dir, [Collections.IDictionary]$archivos, [int]$como) {
  Programa "$dir\juego.exe"
  [IO.File]::SetLastWriteTime("$dir\juego.exe", $hace)
  $lista = [ordered]@{ "juego.exe" = (Get-Item -LiteralPath "$dir\juego.exe").Length }
  foreach ($n in $archivos.Keys) { EpicPon "$dir\$($n.Replace('/', '\'))" $archivos[$n]; $lista[$n] = $archivos[$n] }
  $guid = $guids[$app]
  New-Item -ItemType Directory -Force "$dir\.egstore", $apuntes | Out-Null
  [IO.File]::WriteAllBytes("$dir\.egstore\$guid.manifest", (EpicLista $lista $como))
  [IO.File]::SetLastWriteTime("$dir\.egstore\$guid.manifest", $hace)
  Archivo "$dir\.egstore\$guid.mancpn" "{`"FormatVersion`":0,`"AppName`":`"$app`"}"
  Archivo "$apuntes\$guid.item" (EpicApunte $app $titulos[$app] $dir $guid)
}
# Lo que ocupan los archivos de una carpeta, sin entrar en uniones.
function EpicPeso($dir) { [long](Get-ChildItem -LiteralPath $dir -Recurse -File -Force | Measure-Object Length -Sum).Sum }
# La carpeta de un juego y su apunte, para ver que no cambian.
function EpicHuella($app, $dir) { "$(Archivos $dir) // $(Huella "$apuntes\$($guids[$app]).item")" }
function EpicLineas($que) { @(RaizJson @("list") $que) }
function EpicDe($lineas, $app) { @($lineas | Where-Object { $_.program.id -ceq "epic:$app" }) }

try {
  if (-not (Test-Path "D:\")) { throw "no hay disco D:" }
  New-Item -Force $clave | Out-Null
  New-ItemProperty $clave -Name AppDataPath -Value "$epicMenu\EpicGamesLauncher\Data\" -Force | Out-Null

  # Uno: además de lo de siempre, uno de solo lectura, una ruta larga, uno que luego cambia y dos partidas.
  $largo = "Datos/$('a' * 100)/$('b' * 100)/$('c' * 60).bin"
  $deUno = [ordered]@{ "Datos/pak.bin" = 40MB; "Datos/Música/uno.ogg" = 5000; "Datos/solo-lectura.bin" = 6000; $largo = 7000
    "Datos/cambiado.ini" = 300; "Saves/partida.sav" = 640; "Saves/ejemplo.sav" = 320 }
  EpicJuego "RaizUno" $uno $deUno 1
  # La unión, y en la lista un archivo que está detrás de ella, con su mismo tamaño: no se puede seguir.
  EpicPon "$docsEpic\carta.docx" 900
  EpicPon "$docsEpic\video.bin" 30MB
  New-Item -ItemType Junction -Path "$uno\Enlace" -Target $docsEpic | Out-Null
  $deUno["Enlace/carta.docx"] = 900
  $todo = [ordered]@{ "juego.exe" = (Get-Item -LiteralPath "$uno\juego.exe").Length }
  foreach ($n in $deUno.Keys) { $todo[$n] = $deUno[$n] }
  [IO.File]::WriteAllBytes("$uno\.egstore\$($guids.RaizUno).manifest", (EpicLista $todo 1))
  [IO.File]::SetLastWriteTime("$uno\.egstore\$($guids.RaizUno).manifest", $hace)
  (Get-Item -LiteralPath "$uno\Datos\solo-lectura.bin").IsReadOnly = $true
  # Con su fecha de antes: que solo lo salve el tamaño.
  Archivo "$uno\Datos\cambiado.ini" ("x" * 345)
  [IO.File]::SetLastWriteTime("$uno\Datos\cambiado.ini", $hace)
  [IO.File]::WriteAllBytes("$uno\Saves\partida.sav", [byte[]](, 7 * 640))
  Archivo "$uno\Mods\mio.pak" "mi mod"

  EpicJuego "RaizDos" $dos ([ordered]@{ "Datos/pak.bin" = 25MB }) 0
  EpicJuego "RaizTres" $tres ([ordered]@{ "Datos/pak.bin" = 15MB }) 2
  Archivo "$tres\Mods\mio.pak" "mi mod de Tres"
  $largoReal = "$uno\$($largo.Replace('/', '\'))"
  Comprueba ($largoReal.Length -gt 260 -and (Test-Path -LiteralPath $largoReal)) "Epic: hay un archivo de ruta larga ($($largoReal.Length) letras)"
  Comprueba ((Get-Item -LiteralPath "$uno\Enlace" -Force).LinkType -eq "Junction" -and (Test-Path -LiteralPath "$uno\Enlace\carta.docx")) "Epic: la unión de Uno lleva a los documentos"

  # Sin esto, «se fue» o «sigue igual» podrían ser de algo que nunca estuvo.
  $faltan = @(@($deUno.Keys) + "juego.exe", "Mods/mio.pak" | Where-Object { -not (Test-Path -LiteralPath "$uno\$($_.Replace('/', '\'))") })
  Comprueba (-not $faltan) "Epic: Uno tiene todo lo sembrado antes de empezar $($faltan -join ', ')"

  # Salen los tres, con lo que ocupan de verdad.
  $l = EpicLineas "Epic list"
  foreach ($j in @(("RaizUno", $uno), ("RaizDos", $dos), ("RaizTres", $tres))) {
    $app, $dir = $j
    $e = EpicDe $l $app
    if ($e.Count -ne 1) { Fallo "Epic list: $app sale $($e.Count) veces"; continue }
    $p = $e[0].program
    Comprueba ($p.source -ceq "Epic" -and $p.name -ceq $titulos[$app] -and $p.install_location -eq $dir) "Epic list: $app de Epic, «$($p.name)» ($($p.source)) en $($p.install_location)"
    $hay = EpicPeso $dir; $dice = [long]$e[0].stats.size_bytes
    Comprueba ([Math]::Abs($dice - $hay) -lt 1MB) "Epic list: $app ocupa $dice y sus archivos miden $hay"
  }

  # Simular no cambia nada.
  $antesUno = EpicHuella "RaizUno" $uno; $antesDocs = Huella $docsEpic; $antesDos = EpicHuella "RaizDos" $dos
  $mod = Huella "$uno\Mods\mio.pak"; $partida = Huella "$uno\Saves\partida.sav"; $cambiado = Huella "$uno\Datos\cambiado.ini"
  $d = RaizJson @("uninstall", "epic:RaizUno", "--dry-run") "Epic Uno ensayo"
  if ($d) { Muestra $d.report; Comprueba ($d.dry_run -and @($d.report.items).Count -gt 0) "Epic Uno ensayo enseña lo que hay" }
  Comprueba ((EpicHuella "RaizUno" $uno) -ceq $antesUno -and (Huella $docsEpic) -ceq $antesDocs) "Epic Uno ensayo no cambia nada"

  # Con el juego abierto y sin --yes no se toca nada.
  $proc = Start-Process "$uno\juego.exe" -ArgumentList "espera" -PassThru
  Comprueba (-not $proc.WaitForExit(1000)) "Epic: el juego Uno está abierto"
  $r = Raiz @("uninstall", "epic:RaizUno")
  Comprueba ($r.code -ne 0 -and $r.out -match "juego\.exe" -and $r.err -match "--yes") "Epic Uno abierto sin --yes -> código $($r.code), dice qué lo bloquea: $($r.out) $($r.err)"
  Comprueba (-not $proc.HasExited) "Epic Uno abierto sin --yes: el juego sigue abierto"
  Comprueba ((EpicHuella "RaizUno" $uno) -ceq $antesUno) "Epic Uno abierto sin --yes: no se toca nada"

  # Con --yes se cierra y se quita lo de la lista.
  $u = RaizJson @("uninstall", "epic:RaizUno", "--yes") "Epic Uno uninstall"
  Comprueba ($proc.WaitForExit(10000)) "Epic Uno --yes cierra el juego"
  if ($u.record.id) { $epicRecords.Add($u.record.id); CompruebaRegistro $u.record "Epic Uno" }
  foreach ($n in @("juego.exe", "Datos/pak.bin", "Datos/Música/uno.ogg", "Datos/solo-lectura.bin", $largo, "Saves/ejemplo.sav")) {
    Comprueba (-not (Test-Path -LiteralPath "$uno\$($n.Replace('/', '\'))")) "Epic Uno: se fue $n"
  }
  Comprueba ((Huella "$uno\Mods\mio.pak") -ceq $mod) "Epic Uno: sigue tu mod"
  Comprueba ((Huella "$uno\Saves\partida.sav") -ceq $partida) "Epic Uno: sigue tu partida, cambiada después de instalar"
  Comprueba ((Huella "$uno\Datos\cambiado.ini") -ceq $cambiado) "Epic Uno: sigue el archivo que ya no mide lo que dice la lista"
  Comprueba ((Huella $docsEpic) -ceq $antesDocs) "Epic Uno: siguen los documentos de detrás de la unión"
  Comprueba (-not (Test-Path -LiteralPath "$apuntes\$($guids.RaizUno).item")) "Epic Uno: se fue su apunte"
  Comprueba ((EpicHuella "RaizDos" $dos) -ceq $antesDos) "Epic Uno: Dos y su apunte siguen idénticos"
  $l = EpicLineas "Epic list sin Uno"
  Comprueba ((EpicDe $l "RaizDos").Count -eq 1 -and (EpicDe $l "RaizUno").Count -eq 0) "Epic: Uno ya no sale y Dos sí"

  # Tres: sin su lista no se sabe qué es tuyo.
  $antesTres = EpicHuella "RaizTres" $tres
  $r = Raiz @("uninstall", "epic:RaizTres", "--yes")
  Comprueba ($r.code -ne 0 -and $r.out -match "No se puede leer la lista" -and $r.err -match "--force") "Epic Tres sin --force -> código $($r.code), dice por qué: $($r.out) $($r.err)"
  Comprueba ((EpicHuella "RaizTres" $tres) -ceq $antesTres) "Epic Tres sin --force: no se toca nada"
  $u = RaizJson @("uninstall", "epic:RaizTres", "--force", "--yes") "Epic Tres uninstall --force"
  # Aquí, antes de devolver nada y contra la huella del principio.
  Comprueba ((EpicHuella "RaizDos" $dos) -ceq $antesDos) "Epic Tres --force: Dos y su apunte siguen idénticos"
  if ($u.record.id) {
    $epicRecords.Add($u.record.id); CompruebaRegistro $u.record "Epic Tres"
    Comprueba (-not (Test-Path -LiteralPath $tres) -and -not (Test-Path -LiteralPath "$apuntes\$($guids.RaizTres).item")) "Epic Tres --force quita la carpeta y el apunte"
    $v = Raiz @("quarantine", "restore", $u.record.id)
    Write-Host $v.out
    Comprueba ($v.code -eq 0) "Epic Tres quarantine restore -> código $($v.code) $($v.err)"
    CompruebaDevuelto $u.record "Epic Tres"
    Comprueba ((EpicHuella "RaizTres" $tres) -ceq $antesTres) "Epic Tres devuelto igual"
    Comprueba ((EpicDe (EpicLineas "Epic list con Tres devuelto") "RaizTres").Count -eq 1) "Epic Tres vuelve a salir en la lista"
  } else { Fallo "Epic Tres --force no guardó nada: $($u | ConvertTo-Json -Depth 6 -Compress)" }

  # Quitar el lanzador no se lleva los juegos, ni los de D: ni los de su misma carpeta del fabricante.
  EpicJuego "RaizCuatro" $cuatro ([ordered]@{ "Datos/pak.bin" = 5MB }) 1
  Programa "$lanz\Portal\Binaries\Win64\EpicGamesLauncher.exe"
  Archivo "$lanzDatos\Saved\webcache\datos.bin" "cache del lanzador"
  New-Item -Force $entrada | Out-Null
  foreach ($v in @{ DisplayName = "Epic Games Launcher"; Publisher = "Epic Games, Inc."; DisplayVersion = "1.0"; InstallLocation = $lanz
      UninstallString = "`"$lanz\no-esta.exe`"" }.GetEnumerator()) { New-ItemProperty $entrada -Name $v.Key -Value $v.Value -Force | Out-Null }
  $antesDos = EpicHuella "RaizDos" $dos; $antesTres = EpicHuella "RaizTres" $tres; $antesCuatro = EpicHuella "RaizCuatro" $cuatro
  $l = EpicLineas "Epic list con el lanzador"
  Comprueba ((EpicDe $l "RaizDos").Count -eq 1 -and (EpicDe $l "RaizCuatro").Count -eq 1 -and @($l | Where-Object { $_.program.name -ceq "Epic Games Launcher" }).Count -eq 1) "Epic: están el lanzador, Dos y Cuatro"
  $u = RaizJson @("uninstall", "Epic Games Launcher", "--force", "--yes") "Epic quitar el lanzador"
  if ($u) {
    if ($u.record.id) { $epicRecords.Add($u.record.id) }
    foreach ($i in @($u.record.items)) { Write-Host "   $($i.status | ConvertTo-Json -Compress) $($i.location)" }
  }
  Comprueba (-not (Test-Path -LiteralPath $entrada) -and -not (Test-Path -LiteralPath $lanz)) "Epic: el lanzador se quitó (su entrada y su carpeta)"
  $l = EpicLineas "Epic list sin el lanzador"
  foreach ($j in @(("RaizDos", $dos, $antesDos), ("RaizTres", $tres, $antesTres), ("RaizCuatro", $cuatro, $antesCuatro))) {
    $app, $dir, $antes = $j
    Comprueba ((EpicHuella $app $dir) -ceq $antes) "Epic sin lanzador: $app y su apunte siguen idénticos"
    Comprueba ((EpicDe $l $app).Count -eq 1) "Epic sin lanzador: $app sigue en la lista"
  }
  # Lo que quedó de Uno está en la carpeta del fabricante, al lado de la del lanzador.
  Comprueba ((Huella "$uno\Mods\mio.pak") -ceq $mod -and (Huella "$uno\Saves\partida.sav") -ceq $partida) "Epic sin lanzador: siguen el mod y la partida de Uno"
}
finally {
  if ($proc -and -not $proc.HasExited) { $proc.Kill(); $null = $proc.WaitForExit(5000) }
  foreach ($id in $epicRecords) { $null = Raiz @("quarantine", "delete", $id) }
  # La unión primero y sola: que borrar la carpeta no llegue a los documentos por ella.
  if (Test-Path -LiteralPath "$uno\Enlace") { [IO.Directory]::Delete("$uno\Enlace") }
  foreach ($d in $uno, $dos, $tres, $cuatro, $lanz, $lanzDatos, $docsEpic) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
  foreach ($g in $guids.Values) { Remove-Item -LiteralPath "$apuntes\$g.item" -Force -ErrorAction SilentlyContinue }
  if (-not $habia.datos) { Remove-Item -LiteralPath $epicMenu -Recurse -Force -ErrorAction SilentlyContinue }
  if (-not $habia.clave) { Remove-Item "HKLM:\SOFTWARE\Epic Games" -Recurse -Force -ErrorAction SilentlyContinue }
  Remove-Item $entrada -Recurse -Force -ErrorAction SilentlyContinue
  # Las carpetas «Epic Games», solo si se quedaron vacías.
  foreach ($d in "$env:ProgramFiles\Epic Games", "D:\Epic Games", "${env:ProgramFiles(x86)}\Epic Games") {
    if ((Test-Path -LiteralPath $d) -and -not @(Get-ChildItem -LiteralPath $d -Force)) { Remove-Item -LiteralPath $d -Force }
  }
}
