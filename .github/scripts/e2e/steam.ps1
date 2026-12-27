# Un Steam inventado con dos bibliotecas (tamaños, carpetas sin dueño, mods, cachés) e instaladores
# de verdad olvidados en Descargas. Nada de lo que no viene marcado puede irse.
Write-Host "`n=================== Steam, sobras de juegos e instaladores"

# Primero lo de dentro y al final la carpeta.
function SteamEnvejece($path, [int]$dias) {
  if (Test-Path -LiteralPath $path -PathType Container) {
    foreach ($h in @(Get-ChildItem -LiteralPath $path -Force)) { SteamEnvejece $h.FullName $dias }
  }
  [Edad]::Pon($path, $dias)
}
function SteamHace([int]$dias) { [DateTimeOffset]::UtcNow.AddDays(-$dias).ToUnixTimeSeconds() }
# $jugado y $bajado: días desde la última partida y desde lo último que bajó Steam, que fueron $bytes de los $ocupa que ocupa.
function SteamApunte($lib, $id, $nombre, $carpeta, [int]$jugado, [int]$bajado, [long]$ocupa, [long]$bytes) {
  Archivo "$lib\steamapps\appmanifest_$id.acf" "`"AppState`"`n{`n`t`"appid`"`t`t`"$id`"`n`t`"name`"`t`t`"$nombre`"`n`t`"StateFlags`"`t`t`"4`"`n`t`"installdir`"`t`t`"$carpeta`"`n`t`"LastPlayed`"`t`t`"$(SteamHace $jugado)`"`n`t`"LastUpdated`"`t`t`"$(SteamHace $bajado)`"`n`t`"SizeOnDisk`"`t`t`"$ocupa`"`n`t`"BytesToDownload`"`t`t`"$bytes`"`n`t`"BytesDownloaded`"`t`t`"$bytes`"`n}`n"
}
function SteamEntrada($clave, [hashtable]$valores) {
  New-Item -Force $clave | Out-Null
  foreach ($v in $valores.GetEnumerator()) { New-ItemProperty -LiteralPath $clave -Name $v.Key -Value $v.Value -Force | Out-Null }
}
# Una carpeta con un programa y datos, como la de un juego.
function SteamCarpeta($dir, [long]$bytes) { Programa "$dir\juego.exe"; Bulto "$dir\datos.pak" $bytes }
# Los restos del informe que señalan justo esa ruta.
function SteamEn($o, $path) { @($o.items | Where-Object { $_.target.Path.path -eq $path }) }
function SteamSinDueno($o) { @($o.items | Where-Object { @($_.evidence | Where-Object { $_.NoGame.store -eq "Steam" }).Count }) }
function SteamHuellas($rutas) { $h = [ordered]@{}; foreach ($r in $rutas) { $h[$r] = Huella $r }; $h }
function SteamIguales($antes, $que) {
  $mal = @($antes.Keys | Where-Object { $antes[$_] -eq "(no está)" -or (Huella $_) -cne $antes[$_] })
  Comprueba (-not $mal) "${que}: $($antes.Count) cosas siguen igual $($mal -join ', ')"
}
# `clean` sin --yes: enseña los grupos, pregunta y, con un no, no borra nada.
function SteamGrupos($cuando) {
  $out = @("n" | & $Cli --lang es clean 2>$script:ErrFile)
  $code = $LASTEXITCODE
  $err = "$(Get-Content $script:ErrFile -Raw -ErrorAction SilentlyContinue)"
  Comprueba ($code -ne 0 -and $err -match "Cancelado") "clean contestando que no ($cuando) se cancela (código $code)"
  $out | ForEach-Object { Write-Host "   $_" }
  $out
}

$stHome = "${env:ProgramFiles(x86)}\Steam"; $stLib = "D:\SteamLibrary"
$stUn = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
$stUn32 = "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"

if ((Test-Path -LiteralPath $stHome) -or (Test-Path -LiteralPath $stLib) -or (Test-Path "HKCU:\Software\Valve") -or (Test-Path "HKLM:\SOFTWARE\WOW6432Node\Valve")) {
  # Lo de abajo borra estas carpetas y claves al acabar: si ya estaban, no son nuestras.
  Fallo "esta máquina ya tiene algo de Steam: no se toca ni se prueba"
} else {
  $stAbierto = $null; $stSteam = $null
  $stTemps = "$env:TEMP\raiz-steam-viejo1.bin", "$env:TEMP\raiz-steam-viejo2.bin"
  $stDesc = (New-Object -ComObject Shell.Application).Namespace('shell:Downloads').Self.Path
  $stNsis = "$stDesc\raiz-e2e-npp.exe"; $stInno = "$stDesc\raiz-e2e-inno.exe"; $stMsi = "$stDesc\raiz-e2e-putty.msi"
  $stHoy = "$stDesc\raiz-e2e-hoy.exe"; $stNada = "$stDesc\raiz-e2e-nada.exe"; $stPdf = "$stDesc\raiz-e2e-factura.pdf"
  $stUA = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count"
  try {
    # --- Steam, sus dos bibliotecas y un juego en cada una
    $juego1 = "$stHome\steamapps\common\RaizSteamUno"; $juego2 = "$stLib\steamapps\common\RaizSteamDos"
    Programa "$stHome\steam.exe"; Programa "$stHome\uninstall.exe"
    Bulto "$stHome\package\steam-suyo.bin" 40MB
    SteamCarpeta $juego1 300MB; SteamCarpeta $juego2 200MB
    # El primero se ha vuelto a bajar entero, encima de su carpeta de antes; el segundo, solo se ha actualizado.
    SteamApunte $stHome 9900001 "Raiz Juego Steam Uno" "RaizSteamUno" 300 5 300MB 160MB
    SteamApunte $stLib 9900002 "Raiz Juego Steam Dos" "RaizSteamDos" 100 5 200MB 3MB
    Archivo "$stHome\userdata\9900\config\localconfig.vdf" @"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"apps"
				{
					"9900001" { "LastPlayed" "86400" }
					"9900002" { "LastPlayed" "$(SteamHace 12)" "Playtime" "88" }
				}
			}
		}
	}
}
"@
    Archivo "$stHome\steamapps\libraryfolders.vdf" "`"libraryfolders`"`n{`n`t`"0`"`n`t{`n`t`t`"path`"`t`t`"$($stHome.Replace('\', '\\'))`"`n`t}`n`t`"1`"`n`t{`n`t`t`"path`"`t`t`"$($stLib.Replace('\', '\\'))`"`n`t}`n}`n"
    SteamEntrada "HKCU:\Software\Valve\Steam" @{ SteamPath = $stHome.ToLower().Replace('\', '/') }
    SteamEntrada "HKLM:\SOFTWARE\WOW6432Node\Valve\Steam" @{ InstallPath = $stHome }
    SteamEntrada "$stUn32\Steam" @{ DisplayName = "Steam"; Publisher = "Valve Corporation"; DisplayIcon = "$stHome\steam.exe"; UninstallString = "`"$stHome\uninstall.exe`"" }
    foreach ($g in @(@(9900001, "Raiz Juego Steam Uno", $juego1), @(9900002, "Raiz Juego Steam Dos", $juego2))) {
      SteamEntrada "$stUn\Steam App $($g[0])" @{ DisplayName = $g[1]; InstallLocation = $g[2]; UninstallString = "`"$stHome\steam.exe`" steam://uninstall/$($g[0])" }
    }

    # --- Carpetas sin apunte, todas iguales salvo en lo que se comprueba de cada una
    $resto1 = "$stHome\steamapps\common\RaizSteamResto"; $resto2 = "$stLib\steamapps\common\RaizSteamRestoD"
    $usada = "$stHome\steamapps\common\RaizSteamUsada"; $enmarcha = "$stHome\steamapps\common\RaizSteamEnMarcha"
    $nueva = "$stHome\steamapps\common\RaizSteamRecienEscrita"; $comun = "$stHome\steamapps\common\Steamworks Shared"
    foreach ($d in $resto1, $resto2, $usada, $enmarcha, $comun, $nueva) { SteamCarpeta $d 4MB }
    $mod1 = "$stHome\steamapps\workshop\content\9900099"; $mod2 = "$stLib\steamapps\workshop\content\9900098"
    # Mods de juegos que sí están: el de la otra biblioteca también cuenta.
    $mod3 = "$stHome\steamapps\workshop\content\9900001"; $mod4 = "$stLib\steamapps\workshop\content\9900001"
    foreach ($d in $mod1, $mod2, $mod3, $mod4) { Bulto "$d\mod.pak" 1MB }
    # Cachés y descargas a medias.
    $shader1 = "$stHome\steamapps\shadercache\9900001"; $shader2 = "$stLib\steamapps\shadercache\9900002"
    $baja1 = "$stHome\steamapps\downloading\9900001"; $baja2 = "$stLib\steamapps\downloading\9900002"
    Bulto "$shader1\s.bin" 30MB; Bulto "$shader2\s.bin" 3MB; Bulto "$baja1\d.bin" 25MB; Bulto "$baja2\d.bin" 3MB
    foreach ($d in $juego1, $juego2, $resto1, $resto2, $usada, $enmarcha, $comun, $mod1, $mod2, $mod3, $mod4) { SteamEnvejece $d 90 }
    # «Usada hoy»: lo que apunta Windows al abrir algo, con la fecha en el byte 60.
    $rot = -join ("$usada\juego.exe".ToCharArray() | ForEach-Object {
      $c = [int]$_
      if ($c -ge 65 -and $c -le 90) { [char](65 + ($c - 52) % 26) } elseif ($c -ge 97 -and $c -le 122) { [char](97 + ($c - 84) % 26) } else { [char]$c } })
    $dato = [byte[]]::new(72); [BitConverter]::GetBytes([DateTime]::UtcNow.ToFileTimeUtc()).CopyTo($dato, 60)
    if (-not (Test-Path -LiteralPath $stUA)) { New-Item -Force $stUA | Out-Null }
    New-ItemProperty -LiteralPath $stUA -Name $rot -Value $dato -PropertyType Binary -Force | Out-Null
    $stAbierto = Start-Process "$enmarcha\juego.exe" -ArgumentList espera -PassThru

    # --- Instaladores de verdad, de su sitio y con versión fija
    New-Item -ItemType Directory -Force $stDesc | Out-Null
    foreach ($i in @(
        @($stNsis, "https://github.com/notepad-plus-plus/notepad-plus-plus/releases/download/v8.7.1/npp.8.7.1.Installer.x64.exe"),
        @($stInno, "https://github.com/jrsoftware/issrc/releases/download/is-6_3_3/innosetup-6.3.3.exe"),
        @($stMsi, "https://the.earth.li/~sgtatham/putty/0.81/w64/putty-64bit-0.81-installer.msi"))) {
      try { Invoke-WebRequest -Uri $i[1] -OutFile $i[0] -MaximumRetryCount 5 -RetryIntervalSec 5 -TimeoutSec 180 }
      catch { Fallo "no se pudo bajar $($i[1]): $_" }
    }
    if (Test-Path -LiteralPath $stNsis) {
      Copy-Item -LiteralPath $stNsis -Destination $stHoy
      $f = Get-Item -LiteralPath $stHoy; $f.CreationTime = $f.LastWriteTime = Get-Date
    }
    Programa $stNada
    Archivo $stPdf "%PDF-1.4`nuna factura"
    foreach ($f in $stNsis, $stInno, $stMsi, $stNada, $stPdf) { if (Test-Path -LiteralPath $f) { [Edad]::Pon($f, 60) } }

    # --- Cada uno ocupa lo suyo
    $suma = { param($d) [long](Get-ChildItem -LiteralPath $d -Recurse -File -Force | Measure-Object Length -Sum).Sum }
    $lista = RaizJson @("list") "list con Steam"
    if ($lista) {
      $espera = @{
        "Raiz Juego Steam Uno" = & $suma $juego1
        "Raiz Juego Steam Dos" = & $suma $juego2
        "Steam"                = (& $suma $stHome) - (& $suma $juego1)
      }
      foreach ($n in $espera.Keys) {
        $e = @($lista | Where-Object { $_.program.name -eq $n })
        if ($e.Count -ne 1) { Fallo "list tiene $($e.Count) veces «$n»"; continue }
        $s = $e[0].stats
        Comprueba ($null -ne $s.size_bytes -and [math]::Abs($s.size_bytes - $espera[$n]) -le 2MB) "«$n» ocupa lo suyo: $($s.size_bytes), en disco $($espera[$n])"
        if ($n -eq "Steam") { Comprueba ($null -ne $s.data_bytes -and $s.data_bytes -le 2MB) "Steam no vuelve a contar lo suyo ni los juegos como datos: $($s.data_bytes)" }
      }
      # Windows no los ha visto abrirse: la fecha la dice Steam, en el apunte del juego o en el archivo de la cuenta.
      # Y de cuándo es lo que hay en el disco: de cuando Steam lo bajó entero o, si solo lo ha actualizado, de cuando se creó su carpeta.
      foreach ($c in @(@("Raiz Juego Steam Uno", 300, 5), @("Raiz Juego Steam Dos", 12, 90))) {
        $s = @($lista | Where-Object { $_.program.name -eq $c[0] })[0].stats
        foreach ($f in @(@("última partida", $s.last_used, $c[1]), @("lo que hay en el disco", $s.here_since, $c[2]))) {
          $dias = if ($f[1]) { ([DateTime]::UtcNow - ([DateTime]$f[1]).ToUniversalTime()).TotalDays } else { -1 }
          Comprueba ([math]::Abs($dias - $f[2]) -lt 0.5) "«$($c[0])»: $($f[0]), de hace $([math]::Round($dias, 2)) días (esperado $($f[2]))"
        }
      }
    }

    # --- Sobras
    $o = RaizJson @("orphans") "orphans con Steam"
    if ($o) {
      Muestra $o
      foreach ($d in $resto1, $resto2, $mod1, $mod2) {
        $e = SteamEn $o $d
        if ($e.Count -ne 1) { Fallo "orphans propone $($e.Count) veces $d"; continue }
        $dias = @($e[0].evidence | ForEach-Object { $_.Untouched.days } | Where-Object { $_ })
        Comprueba (-not $e[0].selected -and @($e[0].evidence | Where-Object { $_.NoGame.store -eq "Steam" }).Count -eq 1 -and $dias[0] -ge 89) `
          "sin marcar y con su prueba: $d (marcado $($e[0].selected), $($e[0].evidence | ConvertTo-Json -Compress -Depth 5))"
      }
      foreach ($c in @(@($juego1, "el juego instalado"), @($juego2, "el juego instalado en D:"), @($comun, "Steamworks Shared"),
          @($usada, "la carpeta abierta hoy"), @($nueva, "la carpeta escrita hoy y nunca abierta"), @($enmarcha, "la carpeta con un programa en marcha"),
          @($mod3, "los mods de un juego instalado"), @($mod4, "los mods de un juego que está en la otra biblioteca"))) {
        Comprueba (-not (SteamEn $o $c[0]).Count) "orphans no propone $($c[1]): $($c[0])"
      }
      Comprueba ($stAbierto -and -not $stAbierto.HasExited) "el programa de la carpeta en marcha seguía abierto"
    }

    # --- Con un apunte cortado no se sabe qué juegos hay: no se señala ninguno
    $roto = "$stLib\steamapps\appmanifest_9900050.acf"
    Archivo $roto "`"AppState`"`n{`n`t`"appid`"`t`t`"99000"
    $o2 = RaizJson @("orphans") "orphans con un apunte ilegible"
    if ($o2) {
      $mal = SteamSinDueno $o2
      Comprueba (-not $mal.Count) "con un apunte ilegible en D: no se propone ninguna carpeta: $(($mal | ForEach-Object { Donde $_ }) -join ', ')"
    }
    Remove-Item -LiteralPath $roto

    # --- Limpieza: con Steam cerrado
    $juegos = SteamHuellas $juego1, $juego2, "$stHome\steamapps\appmanifest_9900001.acf", "$stLib\steamapps\appmanifest_9900002.acf"
    $caches = SteamHuellas $shader1, $shader2, $baja1, $baja2
    foreach ($t in $stTemps) { Archivo $t ("s" * 5000); [Edad]::Pon($t, 60) }
    $nombres = "Sombreadores de los juegos de Steam", "Descargas de Steam a medias"
    $texto = SteamGrupos "Steam cerrado"
    foreach ($n in $nombres) {
      $l = @($texto | Where-Object { $_ -like "*$n*" })
      Comprueba ($l.Count -eq 1 -and $l[0] -match '^\s*\[ \] .*2 elementos' -and $l[0] -notmatch "abierto") "clean enseña «$n» sin marcar y libre: $l"
    }
    SteamIguales $caches "clean sin --yes"
    Comprueba (Test-Path -LiteralPath $stTemps[0]) "clean sin --yes tampoco borra el temporal viejo"

    # --- Con Steam abierto
    $stSteam = Start-Process "$stHome\steam.exe" -ArgumentList espera -PassThru
    $texto = SteamGrupos "Steam abierto"
    foreach ($n in $nombres) {
      $l = @($texto | Where-Object { $_ -like "*$n*" })
      Comprueba ($l.Count -eq 1 -and $l[0] -match "está abierto: Steam") "clean dice que «$n» está ocupado: $l"
    }
    $c = RaizJson @("clean", "--yes") "clean --yes con Steam abierto"
    if ($c) {
      foreach ($k in "SteamShaders", "SteamDownloads") {
        $g = @($c.groups | Where-Object kind -eq $k)
        Comprueba ($g.Count -eq 1 -and -not $g[0].selected -and $g[0].busy -eq "Steam") "$k ocupado y sin marcar ($($g.selected) / $($g.busy))"
      }
    }
    Comprueba ($stSteam -and -not $stSteam.HasExited) "steam.exe seguía abierto durante la limpieza"
    Comprueba (-not (Test-Path -LiteralPath $stTemps[0])) "clean --yes sí borra lo marcado de serie"
    SteamIguales $caches "clean --yes con Steam abierto"
    SteamIguales $juegos "clean --yes con Steam abierto"
    Stop-Process -Id $stSteam.Id -Force; $stSteam.WaitForExit(10000) | Out-Null

    # Cerrado ya no está ocupado, pero sigue sin venir marcado.
    Archivo $stTemps[1] ("s" * 5000); [Edad]::Pon($stTemps[1], 60)
    $c = RaizJson @("clean", "--yes") "clean --yes con Steam cerrado"
    if ($c) {
      $g = @($c.groups | Where-Object { $_.kind -in "SteamShaders", "SteamDownloads" })
      Comprueba ($g.Count -eq 2 -and -not ($g | Where-Object { $_.selected -or $_.busy })) "cerrado Steam, sus dos grupos libres y sin marcar ($($g.Count))"
    }
    Comprueba (-not (Test-Path -LiteralPath $stTemps[1])) "clean --yes borra el segundo temporal viejo"
    SteamIguales $caches "clean --yes con Steam cerrado"
    SteamIguales $juegos "clean --yes con Steam cerrado"

    # --- Instaladores
    $o = RaizJson @("orphans") "orphans con instaladores"
    if ($o) {
      foreach ($c in @(@($stNsis, "NSIS"), @($stInno, "Inno Setup"), @($stMsi, "Windows Installer"))) {
        $e = SteamEn $o $c[0]
        if ($e.Count -ne 1) { Fallo "orphans da $($e.Count) veces el instalador $($c[0])"; continue }
        $con = @($e[0].evidence | ForEach-Object { $_.Setup.made_with } | Where-Object { $_ })
        $dias = @($e[0].evidence | ForEach-Object { $_.Untouched.days } | Where-Object { $_ })
        Comprueba ($con[0] -eq $c[1] -and $dias[0] -ge 59) "$($c[0]): hecho con «$($con[0])» (esperado $($c[1])), $($dias[0]) días"
        Comprueba (-not $e[0].selected -and -not $e[0].personal -and -not $e[0].user_data) "$($c[0]): sin marcar y sin ser cosa tuya ($($e[0].selected) / $($e[0].personal) / $($e[0].user_data))"
      }
      foreach ($c in @(@($stHoy, "el instalador de hoy"), @($stNada, "un .exe que no es instalador"), @($stPdf, "un PDF"))) {
        Comprueba ((Test-Path -LiteralPath $c[0]) -and -not (SteamEn $o $c[0]).Count) "orphans no propone $($c[1])"
      }
    }

    # --- Quitar lo marcado no se lleva nada de esto. Con una referencia rota para que quite algo.
    New-ItemProperty $RunCU -Name RaizSteamRoto -Value "`"$env:ProgramFiles\RaizSteamFantasma\nada.exe`"" -Force | Out-Null
    $sueltos = SteamHuellas $resto1, $resto2, $usada, $enmarcha, $comun, $nueva, $mod1, $mod2, $mod3, $mod4, $juego1, $juego2, $shader1, $baja1, $stNsis, $stInno, $stMsi, $stHoy, $stNada, $stPdf
    $o = RaizJson @("orphans") "orphans antes de quitar"
    if ($o) {
      # Que sigan propuestos: si no, «no se los lleva» no probaría nada.
      $faltan = @($resto1, $resto2, $mod1, $mod2, $stNsis, $stInno, $stMsi | Where-Object { (SteamEn $o $_).Count -ne 1 })
      Comprueba (-not $faltan) "antes de --remove siguen propuestos $($faltan -join ', ')"
      Comprueba (@($o.items | Where-Object { $_.selected -and $_.target.RegValue.name -eq "RaizSteamRoto" }).Count -eq 1) "la referencia rota sale marcada"
    }
    $r = RaizJson @("orphans", "--remove", "--yes") "orphans --remove --yes"
    Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "RaizSteamRoto") -eq "(no está)") "orphans --remove quita lo marcado"
    SteamIguales $sueltos "orphans --remove"
    if ($r.record.id) {
      $del = Raiz @("quarantine", "delete", $r.record.id)
      Comprueba ($del.code -eq 0) "se vacía lo guardado $($del.err)"
    }
  } finally {
    foreach ($p in $stAbierto, $stSteam) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit(10000) | Out-Null } }
    Remove-ItemProperty $RunCU -Name RaizSteamRoto -ErrorAction SilentlyContinue
    if ($rot) { Remove-ItemProperty -LiteralPath $stUA -Name $rot -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $stHome, $stLib, "HKCU:\Software\Valve", "HKLM:\SOFTWARE\WOW6432Node\Valve", "$stUn32\Steam", "$stUn\Steam App 9900001", "$stUn\Steam App 9900002" -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($f in @($stNsis, $stInno, $stMsi, $stHoy, $stNada, $stPdf) + $stTemps) { Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue }
  }
}
