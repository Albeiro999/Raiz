# «Hacer sitio» (`raiz-cli room`) con programas sembrados en D:: qué propone, que solo mira, que lo que
# promete se cumple y que la papelera se vacía. Al final, el disco de Windows.
Write-Host "`n=================== Hacer sitio"

# Margen de los tamaños: 2 % o 2 MB, lo que sea mayor.
function SitioCerca([long]$hay, [long]$espera) { [Math]::Abs($hay - $espera) -le [Math]::Max($espera * 0.02, 2MB) }
function SitioMarcadas($r) { @($r.offers | Where-Object { $_.ticked }) }
function SitioSuma($filas) { $n = [long]0; foreach ($f in @($filas)) { if ($f) { $n += [long]$f.now } }; $n }
function SitioFila($f) {
  $dias = if ($null -eq $f.days) { "-" } else { $f.days }
  $marca = if ($f.ticked) { "[x]" } else { "[ ]" }
  "$marca $($f.what) now=$($f.now) later=$($f.later) days=$dias «$($f.name)»"
}
function SitioEscribe($r) {
  Write-Host "   $($r.drive.root) total=$($r.drive.total) free=$($r.drive.free) free_after=$($r.free_after) enough=$($r.enough) goal=$($r.goal)"
  foreach ($f in @($r.offers)) { Write-Host "   $(SitioFila $f)" }
}
# Cuentas de cualquier respuesta: lo que habrá libre y de qué clases es lo marcado.
function SitioCuentas($r, $que) {
  $suma = [long]$r.drive.free + (SitioSuma (SitioMarcadas $r))
  Comprueba ([long]$r.free_after -eq $suma) "${que}: free_after $($r.free_after) es free $($r.drive.free) más lo marcado ($suma)"
  $mal = @(SitioMarcadas $r | Where-Object { $_.what -notin "temp", "caches", "kept", "idle" })
  Comprueba (-not $mal) "${que}: solo hay marcado temp, caches, kept e idle $(($mal | ForEach-Object { SitioFila $_ }) -join '; ')"
}
# Las marcadas sin las que también se llegaría a $meta bytes libres (las de temp no cuentan).
function SitioSobra($r, [long]$meta) {
  @(SitioMarcadas $r | Where-Object { $_.what -ne "temp" -and [long]$r.free_after - [long]$_.now -ge $meta })
}
function SitioMismas($r) { (@(SitioMarcadas $r | ForEach-Object { "$($_.what) $($_.id)" }) | Sort-Object) -join "; " }
# En qué se diferencian dos listas de filas, sin las de temp y caches, que cambian solas.
function SitioCompara($antes, $despues) {
  $a = @($antes | Where-Object { $_.what -notin "temp", "caches" })
  $d = @($despues | Where-Object { $_.what -notin "temp", "caches" })
  foreach ($x in $a) {
    $y = @($d | Where-Object { $_.what -eq $x.what -and $_.name -ceq $x.name })
    if ($y.Count -ne 1) { "«$($x.name)» sale $($y.Count) veces" }
    elseif ($y[0].ticked -ne $x.ticked -or -not (SitioCerca $y[0].now $x.now) -or -not (SitioCerca $y[0].later $x.later)) {
      "era $(SitioFila $x), es $(SitioFila $y[0])"
    }
  }
  foreach ($y in $d) {
    if (-not @($a | Where-Object { $_.what -eq $y.what -and $_.name -ceq $y.name })) { "nueva: $(SitioFila $y)" }
  }
}
# La fila de un programa (por su nombre) o la de «kept» o «bin».
function SitioBusca($r, [string]$nombre) {
  if ($nombre -in "kept", "bin") { @($r.offers | Where-Object { $_.what -eq $nombre }) }
  else { @($r.offers | Where-Object { $_.name -ceq $nombre }) }
}
function SitioEspera($r, $nombre, $what, [bool]$marcado, [long]$bytes) {
  $f = @(SitioBusca $r $nombre)
  if ($f.Count -ne 1) { Fallo "room D: ofrece $($f.Count) veces «$nombre» (se esperaba $what)"; return }
  $f = $f[0]
  Comprueba ($f.what -eq $what -and [bool]$f.ticked -eq $marcado -and (SitioCerca $f.now $bytes)) "«$nombre» es $what, marcado=$marcado, unos $bytes bytes: $(SitioFila $f)"
  $f
}
# `room D:` con $mas argumentos: dice cuánto tarda y todas las filas.
function SitioRoom([string[]]$mas, $que) {
  $reloj = [Diagnostics.Stopwatch]::StartNew()
  $r = RaizJson (@("room", "D:") + $mas) $que
  Write-Host "TIEMPO raiz-cli room D:: $([Math]::Round($reloj.Elapsed.TotalSeconds, 1)) s"
  if ($r) { SitioEscribe $r }
  $r
}

function SitioLibre { [IO.DriveInfo]::new("D").AvailableFreeSpace }
# Un programa sembrado. Sin $quitar, no tiene orden de desinstalar.
function SitioInstala($nombre, $dir, [long]$bytes, $fabricante, $quitar) {
  Programa "$dir\juego.exe"
  Bulto "$dir\datos\juego.pak" $bytes 400
  $k = "$siUn\$nombre"
  New-Item -Force $k | Out-Null
  $siClaves.Add($k)
  $v = @{ DisplayName = $nombre; Publisher = $fabricante; InstallLocation = $dir; DisplayIcon = "$dir\juego.exe" }
  if ($quitar -eq "de verdad") {
    Copy-Item -LiteralPath $siQuitar -Destination "$dir\quitar.exe" -Force
    $v.UninstallString = "`"$dir\quitar.exe`""
    $v.QuietUninstallString = "`"$dir\quitar.exe`" /S"
  } elseif ($quitar -eq "que no está") { $v.UninstallString = "`"$dir\no-esta.exe`"" }
  foreach ($x in $v.GetEnumerator()) { New-ItemProperty $k -Name $x.Key -Value $x.Value -Force | Out-Null }
}
# Apunta en UserAssist que $exe se abrió por última vez hace $dias días (nombre girado, fecha en el byte 60).
function SitioUso($exe, [int]$dias) {
  $rot = -join ($exe.ToCharArray() | ForEach-Object {
    $c = [int]$_
    if ($c -ge 65 -and $c -le 90) { [char](65 + ($c - 52) % 26) } elseif ($c -ge 97 -and $c -le 122) { [char](97 + ($c - 84) % 26) } else { [char]$c } })
  $dato = [byte[]]::new(72); [BitConverter]::GetBytes([DateTime]::UtcNow.AddDays(-$dias).ToFileTimeUtc()).CopyTo($dato, 60)
  if (-not (Test-Path -LiteralPath $siUA)) { New-Item -Force $siUA | Out-Null }
  New-ItemProperty -LiteralPath $siUA -Name $rot -Value $dato -PropertyType Binary -Force | Out-Null
  $siUsos.Add($rot)
}
# Ruta, tamaño y fecha de cada archivo sembrado (sin SHA: son grandes).
function SitioFoto {
  @(Get-ChildItem -LiteralPath $siRaiz -Recurse -File -Force | ForEach-Object { "$($_.FullName) $($_.Length) $($_.LastWriteTimeUtc.Ticks)" } | Sort-Object)
}

$siRaiz = "D:\RaizSitio"
$siUn = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
$siUA = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count"
$siClaves = [Collections.Generic.List[string]]::new()
$siUsos = [Collections.Generic.List[string]]::new()
$siGuardados = [Collections.Generic.List[string]]::new()
$siTemporal = Join-Path $env:TEMP "raiz-sitio-viejo.bin"
$siCopia = Join-Path ([IO.Path]::GetTempPath()) "raiz-sitio-quitar.exe"
$siQuitar = Join-Path $env:RUNNER_TEMP "raiz-sitio-quitar.exe"
$siAbierto = $null

try {
  # ---- El desinstalador: se copia a la carpeta temporal para poder borrarse; Raíz espera también a la copia.
  @'
using System; using System.Diagnostics; using System.IO; using System.Reflection; using System.Threading; using Microsoft.Win32;
class U { static void Main(string[] a) {
  string me = Assembly.GetExecutingAssembly().Location;
  if (a.Length == 0 || a[0] == "/S") {
    string tmp = Path.Combine(Path.GetTempPath(), "raiz-sitio-quitar.exe");
    File.Copy(me, tmp, true);
    Process.Start(new ProcessStartInfo(tmp, "\"" + Path.GetDirectoryName(me) + "\"") { UseShellExecute = false });
    return;
  }
  for (int i = 0; i < 60 && Directory.Exists(a[0]); i++) { Thread.Sleep(500); try { Directory.Delete(a[0], true); } catch {} }
  if (Directory.Exists(a[0])) return;
  using (var k = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64).OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", true))
    foreach (var n in k.GetSubKeyNames()) {
      bool mine;
      using (var s = k.OpenSubKey(n)) mine = string.Equals(s.GetValue("InstallLocation") as string, a[0], StringComparison.OrdinalIgnoreCase);
      if (mine) k.DeleteSubKeyTree(n);
    }
} }
'@ | Set-Content "$siQuitar.cs"
  & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$siQuitar" "$siQuitar.cs" | Write-Host
  if (-not (Test-Path -LiteralPath $siQuitar)) { throw "csc no compiló el desinstalador" }

  # ---- Siembra. Días = última vez abierto; -1 = sin dato.
  foreach ($siP in @(
      @("Raiz Sitio Viejo", 1500MB, "Fabricante Viejo", "de verdad", 300),
      @("Raiz Sitio Antiguo", 1300MB, "Fabricante Antiguo", "de verdad", 200),
      @("Raiz Sitio Usado", 1200MB, "Fabricante Usado", "de verdad", 0),
      @("Raiz Sitio Nunca", 100MB, "Fabricante Nunca", "de verdad", -1),
      @("Raiz Sitio Abierto", 130MB, "Fabricante Abierto", "de verdad", 400),
      @("Raiz Sitio Mudo", 90MB, "Fabricante Mudo", "ninguno", 400),
      @("Raiz Sitio Anfitrion", 120MB, "Fabricante Anfitrion", "de verdad", 400),
      @("Raiz Sitio Mio", 110MB, "Fabricante Mio", "de verdad", 400),
      # Se abrió hace mucho, pero se acaba de instalar otra vez: su carpeta es de hoy. Las de los demás son viejas.
      @("Raiz Sitio Reinstalado", 100MB, "Fabricante Reinstalado", "de verdad", 500),
      # Su desinstalador no está: con --force lo quita Raíz y lo guarda.
      @("Raiz Sitio Guardado", 80MB, "Fabricante Guardado", "que no está", -1))) {
    $siDir = "$siRaiz\$($siP[0])"
    SitioInstala $siP[0] $siDir $siP[1] $siP[2] $siP[3]
    if ($siP[4] -ge 0) { SitioUso "$siDir\juego.exe" $siP[4] }
    if ($siP[0] -ne "Raiz Sitio Reinstalado") { [Edad]::Pon($siDir, 700) }
  }
  $siDir = "$siRaiz\Raiz Sitio Anfitrion\Otro"
  SitioInstala "Raiz Sitio Inquilino" $siDir 60MB "Fabricante Inquilino" "de verdad"
  SitioUso "$siDir\juego.exe" 0
  Archivo "$siRaiz\Raiz Sitio Mio\saves\uno.sav" "una partida"
  $siAbierto = Start-Process "$siRaiz\Raiz Sitio Abierto\juego.exe" -ArgumentList espera -PassThru

  $siU = RaizJson @("uninstall", "Raiz Sitio Guardado", "--force", "--silent", "--yes") "Guardado uninstall --force"
  $siId = if ($siU) { $siU.record.id }
  if ($siId) { $siGuardados.Add($siId) }
  CompruebaRegistro $siU.record "Raiz Sitio Guardado"
  Comprueba (-not (Test-Path -LiteralPath "$siRaiz\Raiz Sitio Guardado")) "Guardado ya no está en su carpeta"
  Comprueba ($siId -and (Test-Path -LiteralPath "D:\`$Raiz\$siId")) "y queda guardado en D:\`$Raiz\$siId"

  $siTirado = "$siRaiz\tirado.bin"
  Bulto $siTirado 40MB
  Add-Type -AssemblyName Microsoft.VisualBasic
  [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($siTirado, 'OnlyErrorDialogs', 'SendToRecycleBin')
  Comprueba (-not (Test-Path -LiteralPath $siTirado)) "tirado.bin se ha mandado a la papelera"

  $siClavesQuedan = @($siClaves | Where-Object { $_ -notlike "*\Raiz Sitio Guardado" })
  $siFoto = SitioFoto
  Comprueba (-not $siAbierto.HasExited) "Raiz Sitio Abierto sigue abierto (PID $($siAbierto.Id))"

  # ---- 1. Sin decir cuánto
  $siR = SitioRoom @() "room D:"
  if (-not $siR) { throw "sin room D: no se puede seguir" }
  Comprueba ($null -eq $siR.goal -and $siR.enough -eq $true) "sin --free: goal nulo y enough verdadero ($($siR.goal), $($siR.enough))"
  $siF = SitioEspera $siR "Raiz Sitio Viejo" "idle" $true 1500MB
  if ($siF) { Comprueba ($siF.days -ge 299 -and $siF.days -le 301) "Viejo lleva unos 300 días sin abrirse ($($siF.days))" }
  $null = SitioEspera $siR "Raiz Sitio Antiguo" "idle" $true 1300MB
  $null = SitioEspera $siR "Raiz Sitio Usado" "used" $false 1200MB
  $siF = SitioEspera $siR "Raiz Sitio Nunca" "used" $false 100MB
  if ($siF) { Comprueba ($null -eq $siF.days) "de Nunca no se sabe cuándo se abrió (days=$($siF.days))" }
  $siF = SitioEspera $siR "Raiz Sitio Reinstalado" "used" $false 100MB
  if ($siF) { Comprueba ($siF.days -ge 499 -and $siF.days -le 501 -and $siF.here -eq 0) "Reinstalado se abrió hace unos 500 días ($($siF.days)), pero es de hoy ($($siF.here)), y no se da por olvidado" }
  $null = SitioEspera $siR "Raiz Sitio Abierto" "used" $false 130MB
  $null = SitioEspera $siR "Raiz Sitio Inquilino" "used" $false 60MB
  foreach ($siN in "Raiz Sitio Mudo", "Raiz Sitio Anfitrion", "Raiz Sitio Mio", "Raiz Sitio Guardado") {
    $siF = @(SitioBusca $siR $siN)
    Comprueba (-not $siF) "«$siN» no sale $(($siF | ForEach-Object { SitioFila $_ }) -join '; ')"
  }
  $null = SitioEspera $siR "kept" "kept" $true 80MB
  $null = SitioEspera $siR "bin" "bin" $false 40MB
  SitioCuentas $siR "room D:"
  $siOcupado = [long]$siR.drive.total - [long]$siR.drive.free
  $siMal = @($siR.offers | Where-Object { [long]$_.now -gt $siOcupado })
  Comprueba (-not $siMal) "ningún now pasa de lo ocupado ($siOcupado) $(($siMal | ForEach-Object { SitioFila $_ }) -join '; ')"

  # ---- 2. Uno y dos gigas más de los que hay
  $siLibres = [long][Math]::Floor($siR.drive.free / 1GB)
  foreach ($siMas in 1, 2) {
    $siN = $siLibres + $siMas
    $siQ = SitioRoom @("--free", "$siN") "room D: --free $siN"
    if (-not $siQ) { continue }
    $siMeta = $siN * 1GB
    Comprueba ($siQ.enough -eq $true -and [long]$siQ.free_after -ge $siMeta) "--free ${siN}: enough=$($siQ.enough), free_after $($siQ.free_after) llega a $siMeta"
    SitioCuentas $siQ "--free $siN"
    $siMal = @(SitioSobra $siQ $siMeta)
    Comprueba (-not $siMal) "--free ${siN}: no sobra nada de lo marcado $(($siMal | ForEach-Object { SitioFila $_ }) -join '; ')"
  }

  # ---- 3. Todo el disco: no se llega
  $siCaben = [long][Math]::Floor($siR.drive.total / 1GB)
  $siQ = SitioRoom @("--free", "$siCaben") "room D: --free $siCaben"
  if ($siQ) {
    Comprueba ($siQ.enough -eq $false) "--free ${siCaben}: enough=$($siQ.enough), se esperaba falso (free_after $($siQ.free_after), meta $($siCaben * 1GB))"
    Comprueba ((SitioMismas $siQ) -ceq (SitioMismas $siR)) "--free ${siCaben} marca lo mismo que sin --free: [$(SitioMismas $siQ)] y [$(SitioMismas $siR)]"
    SitioCuentas $siQ "--free $siCaben"
  }

  # ---- 4. Más de lo que cabe: ni mide
  $siReloj = [Diagnostics.Stopwatch]::StartNew()
  $siT = Raiz @("room", "D:", "--free", "$($siCaben + 1)", "--json")
  $siS = [Math]::Round($siReloj.Elapsed.TotalSeconds, 1)
  Comprueba ($siT.code -ne 0 -and $siT.err -like "*no puede tener*" -and -not $siT.out -and $siS -lt 20) "--free $($siCaben + 1): código $($siT.code), $siS s, errores «$($siT.err)», salida «$($siT.out)»"

  # ---- 5. En texto
  $siT = Raiz @("room", "D:", "--free", "$($siLibres + 1)")
  Write-Host $siT.out
  $siBien = $siT.code -eq 0 -and $siT.out.Contains("[x]") -and $siT.out.Contains("Esta orden no quita nada") -and $siT.out.Contains("tendrá")
  Comprueba $siBien "room D: en texto: código $($siT.code), con [x], «Esta orden no quita nada» y «tendrá» $($siT.err)"
  Comprueba ($siT.out -match "Raiz Sitio Reinstalado .*Se abrió hace 1 año, pero lo que hay en el disco es de hoy\.") "y dice que Reinstalado acaba de llegar"

  # ---- 6. Solo mira
  $siAhora = SitioFoto
  $siMal = @(Compare-Object $siFoto $siAhora -CaseSensitive | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" })
  Comprueba ($siFoto.Count -gt 0 -and -not $siMal) "room no cambia los $($siFoto.Count) archivos sembrados $($siMal -join '; ')"
  $siMal = @($siClavesQuedan | Where-Object { -not (Test-Path -LiteralPath $_) })
  Comprueba (-not $siMal) "las entradas sembradas siguen $($siMal -join ', ')"
  $siL = @(RaizJson @("quarantine", "list") "quarantine list" | Where-Object { $_.id -eq $siId })
  Comprueba ($siId -and $siL.Count -eq 1) "lo guardado sigue en quarantine list ($siId, $($siL.Count))"

  # ---- 7. Se cumple lo prometido
  $siPromesa = [long]$siR.free_after
  # Si hay marcado algo más (temporales de D:), aquí no se quita: se descuenta y se dice.
  $siKept = @(SitioBusca $siR "kept")
  foreach ($siF in @(SitioMarcadas $siR)) {
    if ($siF.what -eq "kept" -or $siF.name -cin "Raiz Sitio Viejo", "Raiz Sitio Antiguo") { continue }
    Write-Host "   marcado que no se quita, se descuenta: $(SitioFila $siF)"
    $siPromesa -= [long]$siF.now
  }
  foreach ($siN in "Raiz Sitio Viejo", "Raiz Sitio Antiguo") {
    $siU = RaizJson @("uninstall", $siN, "--silent", "--yes") "$siN uninstall"
    if ($siU -and $siU.record.id) { $siGuardados.Add($siU.record.id); Write-Host "   $siN ha guardado $($siU.kept_bytes) bytes ($($siU.record.id))" }
    Comprueba (-not (Test-Path -LiteralPath "$siRaiz\$siN")) "su desinstalador ha borrado $siRaiz\$siN"
  }
  if ($siId) {
    $siT = Raiz @("quarantine", "delete", $siId)
    Comprueba ($siT.code -eq 0) "quarantine delete $siId -> código $($siT.code): $($siT.out) $($siT.err)"
  }
  # NTFS puede tardar un momento en contar lo que se ha borrado.
  for ($siI = 0; $siI -lt 20 -and [Math]::Abs((SitioLibre) - $siPromesa) -ge 30MB; $siI++) { Start-Sleep 1 }
  $siHay = SitioLibre
  Comprueba ([Math]::Abs($siHay - $siPromesa) -lt 30MB) "D: tiene $siHay libres y se prometieron $siPromesa (diferencia $($siHay - $siPromesa) bytes)"
  $siQ = SitioRoom @() "room D: después de quitar"
  if ($siQ) {
    $siMal = @("Raiz Sitio Viejo", "Raiz Sitio Antiguo" | ForEach-Object { SitioBusca $siQ $_ })
    Comprueba (-not $siMal) "ya no ofrece ni Viejo ni Antiguo $(($siMal | ForEach-Object { SitioFila $_ }) -join '; ')"
    # «kept» es una sola fila sin id: se va, o baja en lo que ocupaba la entrada.
    $siAntes = SitioSuma $siKept
    $siDespues = SitioSuma (SitioBusca $siQ "kept")
    $siL = @(RaizJson @("quarantine", "list") "quarantine list" | Where-Object { $_.id -eq $siId })
    Comprueba ($siL.Count -eq 0 -and $siDespues -le $siAntes - 78MB) "kept ya no cuenta ${siId}: antes $siAntes, ahora $siDespues, en la lista $($siL.Count)"
    $siMal = @(SitioCompara @($siR.offers | Where-Object { $_.what -ne "kept" -and $_.name -cnotin "Raiz Sitio Viejo", "Raiz Sitio Antiguo" }) @($siQ.offers | Where-Object { $_.what -ne "kept" }))
    Comprueba (-not $siMal) "las demás filas siguen igual $($siMal -join '; ')"
  }

  # ---- 8. La papelera
  function SitioTirado { @(Get-ChildItem -LiteralPath 'D:\$Recycle.Bin' -Recurse -File -Force -ErrorAction SilentlyContinue | Where-Object { $_.Length -eq 40MB }).Count }
  $siC = RaizJson @("clean", "--bin") "clean --bin"
  if ($siC) {
    $siG = @($siC.groups | Where-Object { $_.kind -eq "RecycleBin" })
    Comprueba ($siG.Count -eq 1 -and $siG[0].selected -eq $true -and $null -eq $siC.outcome) "clean --bin marca la papelera y no limpia (grupos $($siG.Count), selected=$($siG.selected), bytes=$($siG.bytes))"
    $siN = SitioTirado
    Comprueba ($siN -ge 1) "y el archivo de 40 MB sigue en la papelera ($siN)"
  }
  $siAntes = SitioLibre
  $siC = RaizJson @("clean", "--bin", "--yes") "clean --bin --yes"
  if ($siC) { Write-Host "   outcome: $($siC.outcome | ConvertTo-Json -Compress)" }
  $siGana = (SitioLibre) - $siAntes
  Comprueba ($siGana -ge 38MB) "vaciar la papelera deja D: con $siGana bytes más"
  $siQ = SitioRoom @() "room D: con la papelera vacía"
  if ($siQ) {
    $siF = @(SitioBusca $siQ "bin")
    Comprueba (-not $siF) "ya no ofrece la papelera $(($siF | ForEach-Object { SitioFila $_ }) -join '; ')"
  }

  # ---- 9. El disco de Windows, una sola vez. El temporal, después de clean, que se lo llevaría.
  Bulto $siTemporal 120MB 30
  $siReloj = [Diagnostics.Stopwatch]::StartNew()
  $siT = Raiz @("room", "C:", "--json")
  $siReloj.Stop()
  $siC = $null
  try { if ($siT.code -eq 0) { $siC = $siT.out | ConvertFrom-Json -Depth 40 } } catch { Write-Host "   $_" }
  Write-Host "TIEMPO raiz-cli room C:: $([int]$siReloj.Elapsed.TotalSeconds) s"
  Comprueba ($null -ne $siC) "room C: --json -> código $($siT.code) y JSON $($siT.err)"
  Comprueba ($siReloj.Elapsed.TotalMinutes -lt 15) "room C: tarda $([Math]::Round($siReloj.Elapsed.TotalMinutes, 1)) minutos (tope 15)"
  if ($siC) {
    SitioEscribe $siC
    SitioCuentas $siC "room C:"
    $siF = @($siC.offers | Where-Object { $_.what -eq "temp" })
    Comprueba ($siF.Count -eq 1 -and $siF[0].ticked -and [long]$siF[0].now -ge 118MB) "temp está marcado y tiene al menos 118 MB: $(($siF | ForEach-Object { SitioFila $_ }) -join '; ')"
    $siMal = @($siC.offers | Where-Object { $_.what -in "idle", "used" -and $_.name -match '^Ra[ií]z$' })
    Comprueba (-not $siMal) "no ofrece quitar Raíz $(($siMal | ForEach-Object { SitioFila $_ }) -join '; ')"
  }
}
finally {
  if ($siAbierto -and -not $siAbierto.HasExited) { Stop-Process -Id $siAbierto.Id -Force -ErrorAction SilentlyContinue; $null = $siAbierto.WaitForExit(10000) }
  # Lo guardado que quede; lo ya borrado dará un error, que da igual.
  foreach ($siX in $siGuardados) { $null = Raiz @("quarantine", "delete", $siX) }
  foreach ($siX in $siClaves) { Remove-Item -LiteralPath $siX -Recurse -Force -ErrorAction SilentlyContinue }
  foreach ($siX in $siUsos) { Remove-ItemProperty -LiteralPath $siUA -Name $siX -ErrorAction SilentlyContinue }
  foreach ($siX in $siRaiz, $siTemporal, $siCopia, $siQuitar, "$siQuitar.cs") {
    Remove-Item -LiteralPath $siX -Recurse -Force -ErrorAction SilentlyContinue
  }
}
