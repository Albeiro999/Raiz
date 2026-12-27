# El mapa del disco (`raiz-cli disk`): cosas de tamaño conocido en D: y en C:, cada una en su capa,
# contando lo que ocupan de verdad, y sin tocar nada.
Write-Host "`n=================== Mapa del disco"

# Lo que ocupa en el disco un archivo comprimido o disperso: se le pregunta a Windows, no a Raíz.
Add-Type -TypeDefinition @'
using System.IO; using System.Runtime.InteropServices;
public static class MapaOcupa {
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern uint GetCompressedFileSizeW(string name, out uint high);
  public static long Bytes(string path) {
    uint high; uint low = GetCompressedFileSizeW(path, out high);
    if (low == 0xFFFFFFFF && Marshal.GetLastWin32Error() != 0) throw new IOException(path);
    return ((long)high << 32) | low;
  }
}
'@

# Las cosas de una capa.
function MapaCapa($g, $capa) { @($g.strata | Where-Object { $_.layer -eq $capa } | ForEach-Object { $_.stones }) }
# Todo lo que, a cualquier hondura, tiene una ruta que acaba así.
function MapaBusca($lista, [string]$fin) {
  foreach ($s in @($lista)) { if ($s) { if ($s.path -like "*$fin") { $s }; MapaBusca $s.inside $fin } }
}
# Una sola cosa, con ese tamaño ±2 %.
function MapaMide($cosas, [long]$bytes, $que) {
  $c = @($cosas)
  $hay = if ($c.Count -eq 1) { [long]$c[0].bytes } else { 0 }
  Comprueba ($c.Count -eq 1 -and [Math]::Abs($hay - $bytes) -le $bytes * 0.02) "$que ocupa $([Math]::Round($hay / 1MB, 1)) MB (esperado $([Math]::Round($bytes / 1MB, 1)), $($c.Count) coincidencias)"
}
# Las capas más lo que falte dan justo lo ocupado; ninguna enseña más de lo que pesa.
function MapaCuadra($g, $unidad) {
  $suma = [long]($g.strata | Measure-Object bytes -Sum).Sum
  $ocupado = [long]$g.drive.total - [long]$g.drive.free
  foreach ($s in $g.strata) { Write-Host "   $($s.layer): $([long]($s.bytes / 1MB)) MB" }
  # Si las capas se pasan, algo se ha contado dos veces (un archivo con dos nombres fuera de Windows).
  $sobra = if ($suma -gt $ocupado) { ": las capas pasan de lo ocupado en $([long](($suma - $ocupado) / 1MB)) MB" } else { "" }
  Comprueba ($suma -gt 0 -and $g.pending -eq 0 -and $suma + [long]$g.pending -eq $ocupado) "disk ${unidad}: capas $suma + por mirar $($g.pending) = ocupado $ocupado$sobra"
  $mal = @($g.strata | Where-Object { [long]($_.stones | Measure-Object bytes -Sum).Sum -gt $_.bytes } | ForEach-Object layer)
  Comprueba (-not $mal) "disk ${unidad}: lo de dentro de cada capa no pasa de lo que pesa la capa $($mal -join ', ')"
}
function MapaUsado { $d = [IO.DriveInfo]::new("D"); $d.TotalSize - $d.TotalFreeSpace }
function MapaEscribe($path, [int]$bytes) {
  New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
  $f = [IO.File]::Create($path); $b = [byte[]]::new($bytes); $f.Write($b, 0, $b.Length); $f.Flush($true); $f.Dispose()
}

$mapa = "D:\RaizMapa"; $fuera = "D:\RaizMapaFuera"; $poco = "D:\RaizMapaPoco"; $doble = "D:\RaizMapaDoble"
$biblio = "D:\SteamLibrary"; $juego = "$biblio\steamapps\common\RaizMapa"
$steam = "$env:ProgramFiles\RaizMapaSteam"
$videos = [Environment]::GetFolderPath("MyVideos", "DoNotVerify")
$video = Join-Path $videos "raiz-mapa-video.mp4"
$temporal = Join-Path $env:TEMP "raiz-mapa-temporal.bin"
$memoria = "$env:ProgramData\Raiz\disks.json"
$clave = "HKLM:\SOFTWARE\WOW6432Node\Valve\Steam"
$habiaClave = Test-Path $clave
$habiaValve = Test-Path (Split-Path $clave)
$habiaRuta = (Get-ItemProperty $clave -ErrorAction SilentlyContinue).InstallPath
$habiaBiblio = Test-Path $biblio

try {
  # Siembra.
  Bulto "$mapa\uno.bin" 300MB
  Bulto "$mapa\sub\dos.bin" 120MB
  Bulto "$fuera\fuera.bin" 80MB
  New-Item -ItemType Junction -Path "$mapa\union" -Target $fuera | Out-Null
  Comprueba ((Get-Item -LiteralPath "$mapa\union" -Force).LinkType -eq "Junction" -and (Test-Path -LiteralPath "$mapa\union\fuera.bin")) "sembrada la unión a $fuera"

  # Junto a 20 MB normales, uno comprimido (todo ceros) y uno disperso del que quedan 10 MB:
  # los tres «miden» 220 MB y ocupan 30.
  Bulto "$poco\ancla.bin" 20MB
  MapaEscribe "$poco\ceros.bin" 100MB
  compact /c /q "$poco\ceros.bin" | Out-Null
  MapaEscribe "$poco\disperso.bin" 100MB
  fsutil sparse setflag "$poco\disperso.bin" | Out-Null
  fsutil sparse setrange "$poco\disperso.bin" (10MB) (90MB) | Out-Null
  $ceros = [MapaOcupa]::Bytes("$poco\ceros.bin"); $disperso = [MapaOcupa]::Bytes("$poco\disperso.bin")
  Comprueba ((Get-Item -LiteralPath "$poco\ceros.bin").Length -eq 100MB -and $ceros -lt 1MB) "sembrado el comprimido: mide 100 MB y ocupa $ceros bytes"
  Comprueba ((Get-Item -LiteralPath "$poco\disperso.bin").Length -eq 100MB -and [Math]::Abs($disperso - 10MB) -lt 1MB) "sembrado el disperso: mide 100 MB y ocupa $disperso bytes"

  Bulto "$doble\a.bin" 150MB
  New-Item -ItemType HardLink -Path "$doble\b.bin" -Target "$doble\a.bin" | Out-Null
  $nombres = @(fsutil hardlink list "$doble\a.bin")
  Comprueba ($nombres.Count -eq 2) "sembrado el archivo con dos nombres: $($nombres -join ', ')"

  Bulto "$juego\datos.pak" 200MB
  Archivo "$steam\steamapps\libraryfolders.vdf" "`"libraryfolders`"`n{`n `"0`" { `"path`" `"$($steam -replace '\\', '\\')`" }`n `"1`" { `"path`" `"D:\\SteamLibrary`" }`n}`n"
  Archivo "$biblio\steamapps\appmanifest_999001.acf" "`"AppState`"`n{`n `"appid`" `"999001`"`n `"name`" `"Raiz Mapa`"`n `"installdir`" `"RaizMapa`"`n `"StateFlags`" `"4`"`n}`n"
  if (-not $habiaClave) { New-Item -Force $clave | Out-Null }
  Set-ItemProperty $clave -Name InstallPath -Value $steam

  Bulto $video 250MB
  Bulto $temporal 120MB

  function MapaHuellas {
    [ordered]@{ mapa = Huella $mapa; fuera = Huella $fuera; poco = Huella $poco; doble = Huella $doble
      juego = Huella $juego; steam = Huella $steam; video = Huella $video; temporal = Huella $temporal }
  }
  $antes = MapaHuellas

  # D:
  $usado1 = MapaUsado
  $d = RaizJson @("disk", "D:") "disk D:"
  $usado2 = MapaUsado
  if ($d) {
    Comprueba ($d.drive.root -eq "D:\" -and $d.windows -eq $false) "disk D: es D: y no es el de Windows ($($d.drive.root), windows=$($d.windows))"
    MapaCuadra $d "D:"
    $ocupado = [long]$d.drive.total - [long]$d.drive.free
    Comprueba ($ocupado -ge [Math]::Min($usado1, $usado2) - 50MB -and $ocupado -le [Math]::Max($usado1, $usado2) + 50MB) "disk D: dice $ocupado ocupados; Windows $usado1 antes y $usado2 después"
    $otras = MapaCapa $d "other"
    foreach ($x in $otras) { Write-Host "   other: $($x.path) $($x.bytes)" }
    $m = @($otras | Where-Object { $_.path -eq $mapa })
    # Si la unión se siguiera, serían 500 MB.
    MapaMide $m 420MB "$mapa (sin lo de la unión) en Otras carpetas"
    MapaMide @($m.inside | Where-Object { $_.path -eq "$mapa\uno.bin" }) 300MB "uno.bin"
    MapaMide @($m.inside | Where-Object { $_.path -eq "$mapa\sub" }) 120MB "la subcarpeta"
    Comprueba ($m.Count -eq 1 -and -not @(MapaBusca $m "\union")) "la unión no aparece dentro de $mapa"
    MapaMide @($otras | Where-Object { $_.path -eq $fuera }) 80MB "$fuera, en su sitio"
    MapaMide @($otras | Where-Object { $_.path -eq $poco }) 30MB "comprimido y disperso: $poco cuenta lo que ocupa"
    MapaMide @($otras | Where-Object { $_.path -eq $doble }) 150MB "un archivo de 150 MB con dos nombres cuenta una vez: $doble"
    MapaMide @(MapaCapa $d "games" | Where-Object { $_.path -eq $juego }) 200MB "el juego de Steam, en Juegos"
  }

  # C:, una sola vez: es un disco con muchísimos archivos.
  $pagina = @(Get-ChildItem -LiteralPath "C:\" -File -Force | Where-Object { $_.Name -in "pagefile.sys", "swapfile.sys" })
  $reloj = [Diagnostics.Stopwatch]::StartNew()
  $r = Raiz @("disk", "C:", "--json")
  $reloj.Stop()
  # Las carpetas de C: anidan más de lo que admite el -Depth de RaizJson.
  $c = $null
  try { if ($r.code -eq 0) { $c = $r.out | ConvertFrom-Json -Depth 200 } } catch { Write-Host "   $_" }
  Comprueba ($null -ne $c) "disk C: --json -> código $($r.code) y JSON $($r.err)"
  Write-Host "TIEMPO raiz-cli disk C: --json: $([int]$reloj.Elapsed.TotalSeconds) s"
  Comprueba ($reloj.Elapsed.TotalMinutes -le 12) "disk C: tarda $([Math]::Round($reloj.Elapsed.TotalMinutes, 1)) minutos (tope 12)"
  if ($c) {
    Write-Host "   carpetas que no se dejan leer: $($c.unseen)"
    Comprueba ($c.windows -eq $true) "disk C: es el de Windows"
    MapaCuadra $c "C:"
    $win = MapaCapa $c "windows"
    foreach ($x in $win) { Write-Host "   windows: $($x.what.windows) $($x.path) $($x.bytes)" }
    $sys = @($win | Where-Object { $_.what.windows -eq "system" })
    Comprueba ($sys.Count -eq 1 -and $sys[0].path -eq $env:windir -and $sys[0].bytes -gt 1GB) "la capa de Windows tiene la parte Windows ($($sys.path), $($sys.bytes) bytes)"
    if (@($pagina | Where-Object Name -eq "pagefile.sys")) {
      # pagefile.sys y swapfile.sys van juntos.
      MapaMide @($win | Where-Object { $_.what.windows -eq "page_file" }) ([long]($pagina | Measure-Object Length -Sum).Sum) "la memoria de reserva ($($pagina.Name -join ' + '))"
    } else { Write-Host "   en C: no hay pagefile.sys" }
    $v = @(MapaCapa $c "yours" | Where-Object { $_.what.place -eq "videos" })
    Comprueba ($v.Count -eq 1) "Tus cosas tiene la carpeta Vídeos ($($v.path))"
    MapaMide @(MapaBusca $v "\raiz-mapa-video.mp4") 250MB "el vídeo sembrado, en Tus cosas"
    MapaMide @(MapaBusca (MapaCapa $c "trash") "\raiz-mapa-temporal.bin") 120MB "el temporal sembrado, en Papelera y temporales"
  }

  # En texto.
  $t = Raiz @("disk", "D:")
  Write-Host $t.out
  Comprueba ($t.code -eq 0) "disk D: en texto -> código $($t.code) $($t.err)"
  Comprueba ($t.out -cmatch '^Disco (D:|.+ \(D:\)): ') "el texto empieza diciendo qué disco es: $(($t.out -split "`n")[0])"
  # Las líneas con barra son las de las capas.
  $capas = @($t.out -split "`n" | Where-Object { $_.Contains([string][char]0x2588) } | ForEach-Object TrimEnd)
  Comprueba (@($capas -match '^Otras carpetas ').Count -eq 1 -and @($capas -match '^Juegos ').Count -eq 1) "el texto enseña Otras carpetas y Juegos"
  $mal = @($capas | Where-Object { $_ -notmatch ' <?(\d+)\u00a0%$' -or [int]$Matches[1] -gt 100 })
  Comprueba ($capas.Count -and -not $mal) "cada capa lleva un tanto por ciento entre 0 y 100 $($mal -join ' / ')"

  # Una unidad que no está.
  Comprueba (-not (Test-Path "Q:\")) "en esta máquina no hay Q:"
  $q = Raiz @("disk", "Q:")
  Comprueba ($q.code -ne 0) "disk Q: -> código $($q.code)"
  Comprueba ($q.err -like "*No hay ningún disco «Q:»*") "disk Q: dice el motivo en la salida de errores: $($q.err)"
  Comprueba (-not $q.out) "disk Q: no escribe nada en la salida normal: $($q.out)"

  # Solo mirar.
  $ahora = MapaHuellas
  $mal = @($antes.Keys | Where-Object { $antes[$_] -eq "(no está)" -or $ahora[$_] -cne $antes[$_] })
  Comprueba (-not $mal) "disk no cambia nada de lo sembrado $($mal -join ', ')"

  # Qué ha crecido: como si lo de antes se hubiera medido hace diez días.
  if (Test-Path -LiteralPath $memoria) {
    $texto = [regex]::Replace([IO.File]::ReadAllText($memoria), '"when":"(\d{4}-\d\d-\d\d)', { param($x) '"when":"' + ([datetime]$x.Groups[1].Value).AddDays(-10).ToString("yyyy-MM-dd") })
    [IO.File]::WriteAllText($memoria, $texto)
    Bulto "$mapa\sub\crece.bin" 700MB
    $d = RaizJson @("disk", "D:") "disk D: después de crecer"
    if ($d) {
      Comprueba ($d.past -and ([datetime]::UtcNow - ([datetime]$d.past.when).ToUniversalTime()).TotalDays -gt 9) "se compara con lo de hace diez días ($($d.past.when))"
      $m = @(MapaCapa $d "other" | Where-Object { $_.path -eq $mapa })
      $s = @($m.inside | Where-Object { $_.path -eq "$mapa\sub" })
      foreach ($x in @($m, $mapa), @($s, "$mapa\sub")) { Comprueba ($x[0].Count -eq 1 -and [Math]::Abs($x[0][0].grown - 700MB) -le 20MB) "$($x[1]) ha crecido 700 MB ($($x[0].grown))" }
      $mas = @($d.strata | ForEach-Object { $_.stones } | Where-Object { $_.grown -and $_.path -ne $mapa })
      Comprueba (-not $mas) "nada más ha crecido: $($mas.path -join ', ')"
    }
    $t = Raiz @("disk", "D:")
    $dice = @($t.out -split "`n" | Where-Object { $_ -match '^Lo que más ha crecido desde ' })
    Comprueba ($dice.Count -eq 1 -and $t.out -match 'RaizMapa +\+700.MB +D:\\RaizMapa') "el texto lo dice: $dice"
  } else { Fallo "Raíz no recuerda cómo estaban los discos: falta $memoria" }
}
finally {
  # Lleva fechas inventadas.
  Remove-Item -LiteralPath $memoria -Force -ErrorAction SilentlyContinue
  # La unión primero, para no borrar a través de ella.
  if (Test-Path -LiteralPath "$mapa\union") { [IO.Directory]::Delete("$mapa\union") }
  foreach ($x in $mapa, $fuera, $poco, $doble, $juego, "$biblio\steamapps\appmanifest_999001.acf", $steam, $video, $temporal) {
    Remove-Item -LiteralPath $x -Recurse -Force -ErrorAction SilentlyContinue
  }
  if (-not $habiaBiblio) { Remove-Item -LiteralPath $biblio -Recurse -Force -ErrorAction SilentlyContinue }
  # Con la clave de encima: la parte de Steam no prueba nada si encuentra una.
  if (-not $habiaValve) { Remove-Item (Split-Path $clave) -Recurse -Force -ErrorAction SilentlyContinue }
  elseif (-not $habiaClave) { Remove-Item $clave -Recurse -Force -ErrorAction SilentlyContinue }
  elseif ($habiaRuta) { Set-ItemProperty $clave -Name InstallPath -Value $habiaRuta }
  else { Remove-ItemProperty $clave -Name InstallPath -ErrorAction SilentlyContinue }
}
