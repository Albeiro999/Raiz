# I: dos apps empaquetadas. Al quitarlas Windows borra sus carpetas: la red de Raíz tiene que dejar
# lo del usuario donde estaba y con el permiso de la app. Van empaquetadas y firmadas: una registrada
# desde una carpeta suelta no tiene firma y Raíz no la lista.
Write-Host "`n=================== Apps de la Store: Raiz Notas y Raiz Dibujo"
$stDir = Join-Path $env:RUNNER_TEMP "raiz-store"; New-Item -ItemType Directory -Force $stDir | Out-Null
$stRed = "$env:ProgramData\Raiz\red"
$stNombres = "Raiz.Notas", "Raiz.Dibujo"

# Con identidad de paquete lee su nota, escribe en ella y deja constancia.
@'
using System; using System.IO; using System.Runtime.InteropServices; using System.Text;
class A {
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern int GetCurrentPackageFamilyName(ref int n, StringBuilder s);
  static void Main(string[] a) {
    int n = 256; StringBuilder s = new StringBuilder(n);
    if (a.Length == 0 || GetCurrentPackageFamilyName(ref n, s) != 0) return;
    string d = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Packages\" + s + @"\LocalState");
    string nota = Path.Combine(d, @"notas\mia.txt");
    string leido = File.ReadAllText(nota);
    File.AppendAllText(nota, "+");
    File.WriteAllText(Path.Combine(d, "visto.txt"), a[0] + ":" + leido);
  }
}
'@ | Set-Content "$stDir\app.cs"

function StoreHay($nombre) { @(Get-AppxPackage -Name $nombre).Count }
function StorePon($nombre) { Add-AppxPackage -Path "$stDir\$nombre.msix" -ErrorAction Stop }
# Lo sembrado, archivo por archivo, y los nombres de todo lo demás (Settings lo toca Windows).
function StoreHuellas($base, [string[]]$rutas) { @($rutas | ForEach-Object { "$_=$(Huella "$base\$_")" }) -join "|" }
function StoreNombres($base) {
  @(Get-ChildItem -LiteralPath $base -Recurse -File -Force -ErrorAction SilentlyContinue |
    ForEach-Object { $_.FullName.Substring($base.Length + 1) } | Where-Object { $_ -notlike "Settings\*" } | Sort-Object) -join "|"
}
function StoreComprueba($base, [string[]]$rutas, $antes, $que) {
  $ahora = StoreHuellas $base $rutas
  $bien = $ahora -ceq $antes -and $antes -notmatch '\(no está\)'
  Comprueba $bien "${que}: lo del usuario sigue en su sitio con la misma huella"
  if (-not $bien) { Write-Host "   antes: $antes`n   ahora: $ahora" }
}
# Los permisos propios que tiene una carpeta para el paquete (SID de paquete o de capacidad).
function StorePermiso($dir) {
  if (-not (Test-Path -LiteralPath $dir)) { return "(no está)" }
  $r = @((Get-Acl -LiteralPath $dir).GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) |
    Where-Object { $_.IdentityReference.Value -like "S-1-15-[23]-*" } |
    ForEach-Object { "$($_.IdentityReference.Value) $($_.AccessControlType) $([int]$_.FileSystemRights) $($_.InheritanceFlags) $($_.PropagationFlags)" } | Sort-Object)
  if ($r) { $r -join ";" } else { "(sin permiso del paquete)" }
}
# Abre la app como paquete y devuelve lo que dejó escrito, o nada si no llegó a escribir.
function StoreAbre($app, $vez) {
  $visto = "$($app.datos)\LocalState\visto.txt"
  Remove-Item -LiteralPath $visto -Force -ErrorAction SilentlyContinue
  try { Invoke-CommandInDesktopPackage -PackageFamilyName $app.familia -AppId App -Command "$($app.sitio)\app.exe" -Args $vez -ErrorAction Stop }
  catch { Write-Host "   no se puede abrir como paquete: $_" }
  foreach ($i in 1..60) {
    $t = Get-Content -LiteralPath $visto -Raw -ErrorAction SilentlyContinue
    if ($t -like "${vez}:*") { return $t }
    Start-Sleep -Milliseconds 500
  }
}
function StoreRedes { @(Get-ChildItem -LiteralPath $stRed -Force -ErrorAction SilentlyContinue | ForEach-Object Name) }

try {
  # ---- 1. Empaquetar, firmar, instalar y sembrar.
  $sdk = { param($exe) Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\$exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName }
  $makeappx = & $sdk "makeappx.exe"; $signtool = & $sdk "signtool.exe"
  if (-not $makeappx -or -not $signtool) { throw "no están makeappx y signtool" }
  & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe "/out:$stDir\app.exe" "$stDir\app.cs" | Write-Host
  if (-not (Test-Path "$stDir\app.exe")) { throw "csc no compiló" }
  foreach ($v in "AllowAllTrustedApps", "AllowDevelopmentWithoutDevLicense") { reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v $v /t REG_DWORD /d 1 /f | Out-Null }
  $stCert = New-SelfSignedCertificate -Type Custom -Subject "CN=RaizPruebas" -KeyUsage DigitalSignature -CertStoreLocation Cert:\LocalMachine\My -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
  Export-Certificate -Cert $stCert -FilePath "$stDir\firma.cer" | Out-Null
  Import-Certificate -FilePath "$stDir\firma.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null

  $stApps = @{}
  foreach ($n in $stNombres) {
    $titulo = $n.Replace(".", " "); $src = "$stDir\$n"
    New-Item -ItemType Directory -Force $src | Out-Null
    Copy-Item "$stDir\app.exe" "$src\app.exe" -Force
    [IO.File]::WriteAllBytes("$src\logo.png", [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='))
    # Cada una con un tamaño distinto, para saber que lo medido es lo suyo.
    Bulto "$src\relleno.bin" $(if ($n -eq "Raiz.Notas") { 30MB } else { 20MB })
    @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="$n" Publisher="CN=RaizPruebas" Version="1.0.0.0" ProcessorArchitecture="x64"/>
  <Properties><DisplayName>$titulo</DisplayName><PublisherDisplayName>Raiz Pruebas</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"/></Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications><Application Id="App" Executable="app.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements DisplayName="$titulo" Description="x" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png"/></Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
"@ | Set-Content -Encoding utf8 "$src\AppxManifest.xml"
    & $makeappx pack /o /d $src /p "$stDir\$n.msix" | Select-Object -Last 3 | Write-Host
    & $signtool sign /fd SHA256 /sm /sha1 $stCert.Thumbprint "$stDir\$n.msix" | Write-Host
    StorePon $n
    $k = Get-AppxPackage -Name $n
    if (-not $k) { throw "no se instaló $n" }
    Write-Host "   $($k.PackageFullName) firma=$($k.SignatureKind) en $($k.InstallLocation)"
    Comprueba ("$($k.SignatureKind)" -eq "Developer") "$titulo instalada con firma de desarrollador ($($k.SignatureKind))"
    $stApps[$n] = @{ titulo = $titulo; familia = $k.PackageFamilyName; sitio = $k.InstallLocation; datos = "$env:LOCALAPPDATA\Packages\$($k.PackageFamilyName)" }
  }
  $notas = $stApps["Raiz.Notas"]; $dibujo = $stApps["Raiz.Dibujo"]

  # Suyo para Raíz: la base de notas, la partida, el cuaderno, la pestaña sin guardar y la nota de
  # texto. Los ajustes no, pero vuelven con lo demás.
  $stSuyo = "LocalState\plum.sqlite", "LocalState\Saves\partida1.sav", "LocalState\cuaderno.one", "LocalState\TabState\abc.bin",
    "LocalState\notas\mia.txt", "RoamingState\ajustes.json"
  $stCache = "LocalCache\Cache\grande.bin", "TempState\thumbnails\mini.bin", "AC\Cache\web.bin"
  $stSueltos = "TempState\a-medias.tmp", "AC\INetCache\pagina.dat"
  foreach ($a in $notas, $dibujo) {
    Comprueba ((StorePermiso "$($a.datos)\LocalState") -like "S-1-15-*") "$($a.titulo): LocalState tiene de fábrica el permiso del paquete ($(StorePermiso "$($a.datos)\LocalState"))"
    foreach ($r in $stSuyo) { Archivo "$($a.datos)\$r" $(if ($r -like "*mia.txt") { "mi nota" } else { "de $($a.titulo): $r" }) }
    foreach ($r in $stSueltos) { Archivo "$($a.datos)\$r" "temporal" }
    foreach ($r in $stCache) { Bulto "$($a.datos)\$r" 2MB }
  }

  # La app funciona antes de quitarla; si aquí no se deja abrir, después no se le puede pedir.
  $leido = StoreAbre $notas "antes"
  $stAbre = $leido -ceq "antes:mi nota"
  Write-Host "INFO la app $(if ($stAbre) { 'se abre como paquete y escribe en su LocalState' } else { "no se ha podido abrir como paquete ($leido): no se prueba ejecutándola" })"
  Remove-Item -LiteralPath "$($notas.datos)\LocalState\visto.txt" -Force -ErrorAction SilentlyContinue

  # ---- 2. La lista.
  $list = @(RaizJson @("list", "--all") "raiz-cli list --all con las apps")
  foreach ($a in $notas, $dibujo) {
    $e = @($list | Where-Object { $_.program.name -eq $a.titulo })
    if ($e.Count -ne 1) { Fallo "list --all: $($a.titulo) sale $($e.Count) veces"; continue }
    $p = $e[0].program; $s = $e[0].stats
    Comprueba ($p.source -eq "Store" -and $p.store.family_name -eq $a.familia) "list: $($a.titulo) es de la Store ($($p.source), $($p.store.family_name))"
    $mb = if ($a.titulo -eq "Raiz Notas") { 30MB } else { 20MB }
    Comprueba ($s.size_bytes -ge $mb -and $s.size_bytes -lt $mb + 5MB) "list: $($a.titulo) ocupa $($s.size_bytes) bytes (relleno de $mb)"
    Comprueba ($s.data_bytes -ge 6MB -and $s.data_bytes -lt 12MB) "list: $($a.titulo) guarda $($s.data_bytes) bytes (sembrados 6 MB)"
  }

  $stTodo = $stSuyo + $stCache + $stSueltos
  $antes = StoreHuellas $notas.datos $stSuyo
  $antesTodo = StoreHuellas $notas.datos $stTodo
  $otra = StoreHuellas $dibujo.datos $stTodo
  $otraNombres = StoreNombres $dibujo.datos
  $permisos = @{}
  foreach ($c in "LocalState", "RoamingState") { $permisos[$c] = StorePermiso "$($notas.datos)\$c" }
  $otraPermiso = StorePermiso "$($dibujo.datos)\LocalState"
  $redes = StoreRedes

  # ---- 3. El ensayo.
  $d = RaizJson @("uninstall", "Raiz Notas", "--dry-run") "Raiz Notas ensayo"
  if ($d) {
    Muestra $d.report
    $suya = @($d.report.items | Where-Object { (Donde $_) -eq $notas.datos })
    Comprueba ($suya.Count -eq 1 -and $suya[0].personal -and -not $suya[0].selected) "ensayo: su carpeta de Packages sale como tuya y sin marcar ($($suya.personal))"
  }
  Comprueba ((StoreHay "Raiz.Notas") -eq 1) "ensayo: la app sigue instalada"
  Comprueba ((StoreHuellas $notas.datos $stTodo) -ceq $antesTodo -and $antesTodo -notmatch '\(no está\)') "ensayo: no cambia nada de lo sembrado"
  Comprueba (-not @(StoreRedes | Where-Object { $redes -notcontains $_ })) "ensayo: no deja ninguna red"

  # ---- 4. Quitar la primera.
  $u = RaizJson @("uninstall", "Raiz Notas", "--yes") "Raiz Notas uninstall"
  # Por si Windows siguiera borrando cuando Raíz ya ha mirado.
  Start-Sleep 5
  Comprueba ((StoreHay "Raiz.Notas") -eq 0) "Windows ya no tiene Raiz Notas"
  StoreComprueba $notas.datos $stSuyo $antes "Raiz Notas quitada"
  if ($u) {
    Comprueba (@($u.put_back) -contains $notas.datos) "Raiz Notas: Windows borró lo tuyo y la red lo devolvió (put_back: $($u.put_back -join ', '))"
    Comprueba (@($u.left_untouched) -contains $notas.datos) "Raiz Notas: dice que deja lo tuyo (left_untouched: $($u.left_untouched -join ', '))"
  }
  foreach ($r in $stCache + $stSueltos) { Comprueba (-not (Test-Path -LiteralPath "$($notas.datos)\$r")) "Raiz Notas: lo temporal no vuelve ($r)" }
  Comprueba (-not @(StoreRedes | Where-Object { $redes -notcontains $_ })) "Raiz Notas: no queda ninguna red en $stRed ($((StoreRedes) -join ', '))"
  foreach ($c in $permisos.Keys) {
    if ($permisos[$c] -like "S-1-15-*") {
      $hay = StorePermiso "$($notas.datos)\$c"
      Comprueba ($hay -ceq $permisos[$c]) "Raiz Notas quitada: $c conserva el permiso del paquete ($hay)"
    }
  }
  Comprueba ((StoreHay "Raiz.Dibujo") -eq 1 -and (StoreHuellas $dibujo.datos $stTodo) -ceq $otra -and (StoreNombres $dibujo.datos) -ceq $otraNombres) "Raiz Dibujo queda instalada y con los mismos archivos"
  Comprueba ((StorePermiso "$($dibujo.datos)\LocalState") -ceq $otraPermiso) "Raiz Dibujo queda con los mismos permisos"

  # ---- 5. Se vuelve a instalar.
  StorePon "Raiz.Notas"
  $notas.sitio = (Get-AppxPackage -Name "Raiz.Notas").InstallLocation
  StoreComprueba $notas.datos $stSuyo $antes "Raiz Notas reinstalada"
  foreach ($c in $permisos.Keys) {
    if ($permisos[$c] -like "S-1-15-*") {
      $hay = StorePermiso "$($notas.datos)\$c"
      Comprueba ($hay -ceq $permisos[$c]) "Raiz Notas reinstalada: $c tiene el permiso de antes (antes: $($permisos[$c]); ahora: $hay)"
    }
  }
  if ($stAbre) {
    $leido = StoreAbre $notas "despues"
    Comprueba ($leido -ceq "despues:mi nota+") "la app reinstalada lee su nota ($leido)"
    $nota = Get-Content -LiteralPath "$($notas.datos)\LocalState\notas\mia.txt" -Raw
    Comprueba ($nota -ceq "mi nota++") "la app reinstalada escribe en su nota ($nota)"
  }

  # ---- 6. Con una partida abierta por otro programa.
  $abierta = "LocalState\Saves\abierta.sav"
  Archivo "$($notas.datos)\$abierta" "partida abierta"
  $rutas = $stSuyo + $abierta
  $antes = StoreHuellas $notas.datos $rutas
  # Se deja leer, pero no escribir ni borrar.
  $f = [IO.File]::Open("$($notas.datos)\$abierta", "Open", "ReadWrite", "Read")
  try { $r = Raiz @("uninstall", "Raiz Notas", "--yes", "--json") }
  finally { $f.Close() }
  Write-Host "   código $($r.code): $($r.err) $($r.out)"
  Start-Sleep 5
  # Si falta algo, abrir Raíz otra vez recoge la red.
  if ((StoreHuellas $notas.datos $rutas) -cne $antes) {
    Write-Host "INFO falta algo tras quitarla; redes: $((StoreRedes) -join ', ')"
    $null = Raiz @("list", "--json")
  }
  StoreComprueba $notas.datos $rutas $antes "partida abierta al quitarla"
  $sigue = StoreHay "Raiz.Notas"
  if ($sigue) { Comprueba ($r.code -ne 0) "partida abierta: la app sigue instalada y la orden lo dice (código $($r.code))" }
  else { Comprueba ($r.code -eq 0) "partida abierta: la app se ha quitado y la orden lo dice (código $($r.code): $($r.err))" }

  # ---- 7. La segunda, sin preguntas y con una nota de texto como única cosa de alguien.
  $sola = "LocalState\notas\mia.txt", "RoamingState\ajustes.json"
  foreach ($r in $stSuyo | Where-Object { $sola -notcontains $_ }) { Remove-Item -LiteralPath "$($dibujo.datos)\$r" -Force }
  $antes = StoreHuellas $dibujo.datos $sola
  $redes = StoreRedes
  Comprueba ((StoreHay "Raiz.Dibujo") -eq 1) "Raiz Dibujo sigue instalada antes de quitarla"
  $u = RaizJson @("uninstall", "Raiz Dibujo", "--silent", "--yes") "Raiz Dibujo uninstall --silent"
  Start-Sleep 5
  Comprueba ((StoreHay "Raiz.Dibujo") -eq 0) "Windows ya no tiene Raiz Dibujo"
  StoreComprueba $dibujo.datos $sola $antes "Raiz Dibujo quitada en silencio"
  if ($u) { Comprueba (@($u.put_back) -contains $dibujo.datos) "Raiz Dibujo: la red devolvió lo tuyo (put_back: $($u.put_back -join ', '))" }
  foreach ($r in $stCache + $stSueltos) { Comprueba (-not (Test-Path -LiteralPath "$($dibujo.datos)\$r")) "Raiz Dibujo: lo temporal no vuelve ($r)" }
  Comprueba (-not @(StoreRedes | Where-Object { $redes -notcontains $_ })) "Raiz Dibujo: no queda ninguna red en $stRed"

  # ---- 8. Raiz Notas vive ahora en D:. Lo que guarda está allí, cifrado con una clave que se va con ella, y en
  # su carpeta de C: Windows solo deja enlaces.
  Remove-Item -LiteralPath $notas.datos -Recurse -Force -ErrorAction SilentlyContinue
  $stLejos = "D:\WpSystem\$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\AppData\Local\Packages\$($notas.familia)"
  # En las máquinas de GitHub está apagado el servicio que lleva los discos de las apps.
  Set-Service StorSvc -StartupType Manual; Start-Service StorSvc
  function StoreEn5($orden) { powershell -NoProfile -Command "`$ErrorActionPreference = 'Stop'; $orden" | Out-String | Write-Host }
  StoreEn5 "Add-AppxVolume -Path D: | Out-Null"
  function StorePonLejos {
    StoreEn5 "Add-AppxPackage -Path '$stDir\Raiz.Notas.msix' -Volume (Get-AppxVolume | Where-Object PackageStorePath -like 'D:*' | Select-Object -First 1)"
    $notas.sitio = (Get-AppxPackage -Name "Raiz.Notas").InstallLocation
    $l = Get-Item -LiteralPath "$($notas.datos)\LocalState" -Force -ErrorAction SilentlyContinue
    if ($l.LinkType -ne "Junction" -or -not (Test-Path -LiteralPath "$stLejos\LocalState")) { throw "Raiz Notas no se ha instalado en D: ($($l.LinkType) $($l.Target))" }
    foreach ($r in $stSuyo) { Archivo "$($notas.datos)\$r" $(if ($r -like "*mia.txt") { "mi nota" } else { "de lejos: $r" }) }
    foreach ($r in $stSueltos) { Archivo "$($notas.datos)\$r" "temporal" }
    foreach ($r in $stCache) { Bulto "$($notas.datos)\$r" 2MB }
  }
  StorePonLejos
  $e = Get-Item -LiteralPath "$stLejos\LocalState\notas\mia.txt" -Force
  Write-Host "INFO en D: está $($e.Attributes); el enlace es de $((Get-Acl -LiteralPath "$($notas.datos)\LocalState").Owner)"
  $antes = StoreHuellas $notas.datos $stSuyo
  $permiso = StorePermiso "$stLejos\LocalState"
  $redes = StoreRedes
  $s = @(RaizJson @("list", "--all") "raiz-cli list --all con una en D:" | Where-Object { $_.program.name -eq "Raiz Notas" })[0].stats
  Comprueba ($s.data_bytes -ge 6MB -and $s.data_bytes -lt 12MB) "en D:: list cuenta lo que guarda allí ($($s.data_bytes) bytes, sembrados 6 MB)"
  $d = RaizJson @("uninstall", "Raiz Notas", "--dry-run") "Raiz Notas en D: ensayo"
  if ($d) {
    Muestra $d.report
    $suya = @($d.report.items | Where-Object { "$(Donde $_)" -like "*\Packages\$($notas.familia)*" -and $_.personal })
    Comprueba ($suya.Count -eq 1 -and (Donde $suya[0]) -eq $notas.datos -and -not $suya[0].selected) "en D:, ensayo: su carpeta sale una vez, como tuya y sin marcar"
  }
  $u = RaizJson @("uninstall", "Raiz Notas", "--yes") "Raiz Notas en D: uninstall"
  Start-Sleep 5
  Comprueba ((StoreHay "Raiz.Notas") -eq 0) "Windows ya no tiene la Raiz Notas de D:"
  StoreComprueba $notas.datos $stSuyo $antes "Raiz Notas quitada de D:"
  Comprueba (-not (Get-Item -LiteralPath "$($notas.datos)\LocalState" -Force -ErrorAction SilentlyContinue).LinkType) "en D:: lo tuyo ha vuelto a una carpeta de verdad"
  $hay = StorePermiso "$($notas.datos)\LocalState"
  Comprueba ($hay -ceq $permiso -and $hay -like "S-1-15-*") "en D:: LocalState conserva el permiso del paquete (antes: $permiso; ahora: $hay)"
  if ($u) {
    Comprueba (@($u.put_back) -contains $notas.datos) "en D:: la red devolvió lo tuyo (put_back: $($u.put_back -join ', '))"
    Comprueba ($u.uninstaller_bytes -ge 35MB) "en D:: cuenta lo que ha liberado allí ($($u.uninstaller_bytes) bytes)"
  }
  Comprueba (-not (Test-Path -LiteralPath $stLejos)) "en D: no queda nada suyo"
  Comprueba (-not @(StoreRedes | Where-Object { $redes -notcontains $_ })) "en D:: no queda ninguna red en $stRed"
  # Instalada otra vez en C:, encuentra lo suyo.
  StorePon "Raiz.Notas"
  $notas.sitio = (Get-AppxPackage -Name "Raiz.Notas").InstallLocation
  StoreComprueba $notas.datos $stSuyo $antes "Raiz Notas pasada a C:"
  if ($stAbre) { $leido = StoreAbre $notas "aqui"; Comprueba ($leido -ceq "aqui:mi nota") "la app que vivía en D: lee su nota en C: ($leido)" }
  $null = Raiz @("uninstall", "Raiz Notas", "--yes", "--json")
  Remove-Item -LiteralPath $notas.datos -Recurse -Force -ErrorAction SilentlyContinue

  # Con una nota abierta, Windows la deja en D:. Raíz la devuelve igual, y dice que queda eso.
  StorePonLejos
  $antes = StoreHuellas $notas.datos $stSuyo
  $f = [IO.File]::Open("$stLejos\LocalState\notas\mia.txt", "Open", "Read", "Read")
  try { $u = RaizJson @("uninstall", "Raiz Notas", "--yes") "Raiz Notas en D: con una nota abierta" } finally { $f.Close() }
  Start-Sleep 5
  if (-not (StoreHay "Raiz.Notas")) {
    StoreComprueba $notas.datos $stSuyo $antes "Raiz Notas quitada de D: con una nota abierta"
    if (Test-Path -LiteralPath $stLejos) { Comprueba (@($u.left_untouched) + @($u.record.items | ForEach-Object { Donde $_ }) -contains $stLejos) "lo que Windows deja en D: sale en el informe (left_untouched: $($u.left_untouched -join ', '))" }
    else { Write-Host "INFO Windows no ha dejado nada en D:" }
  } else { Fallo "con una nota abierta, Windows no la quita de D:" }
} finally {
  foreach ($n in $stNombres) {
    $k = Get-AppxPackage -Name $n
    if ($k) { Remove-AppxPackage -Package $k.PackageFullName -ErrorAction SilentlyContinue }
    Get-ChildItem "$env:LOCALAPPDATA\Packages\${n}_*", "D:\WpSystem\*\AppData\Local\Packages\${n}_*" -Directory -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
  }
  # Una red que se haya quedado devolvería lo sembrado la próxima vez.
  Get-ChildItem -LiteralPath $stRed -Directory -ErrorAction SilentlyContinue |
    Where-Object { (Get-Content -LiteralPath "$($_.FullName)\red.json" -Raw -ErrorAction SilentlyContinue) -like "*store:Raiz.*" } |
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
  if ($stCert) { "My", "TrustedPeople" | ForEach-Object { Remove-Item "Cert:\LocalMachine\$_\$($stCert.Thumbprint)" -ErrorAction SilentlyContinue } }
  Remove-Item -LiteralPath $stDir -Recurse -Force -ErrorAction SilentlyContinue
}
