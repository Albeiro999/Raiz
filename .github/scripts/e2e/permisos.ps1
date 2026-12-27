# Lo que se devuelve vuelve como estaba, y eso incluye quién puede abrirlo: sin sus permisos, el programa no arranca.
Write-Host "`n=================== Permisos"

# Los de una carpeta y los de todo lo que tiene dentro, tal como los escribe Windows.
function Permisos($dir) {
  (@(Get-Item -LiteralPath $dir -Force) + @(Get-ChildItem -LiteralPath $dir -Recurse -Force | Sort-Object FullName) | ForEach-Object {
    "$($_.FullName) $((Get-Acl -LiteralPath $_.FullName).GetSecurityDescriptorSddlForm('Access'))"
  }) -join "`n"
}

$pmDir = "$env:ProgramFiles\Raiz Permisos"
$pmSitios = $pmDir, "$env:ProgramData\Raiz Permisos", "$env:APPDATA\Raiz Permisos"
Programa "$pmDir\permisos.exe"
foreach ($s in $pmSitios) { Archivo "$s\datos\uno.txt" "uno"; Archivo "$s\suyo\dos.txt" "dos" }
# Una con un permiso propio, como la que ponen los programas que guardan ajustes para todos los usuarios.
foreach ($s in $pmSitios) { icacls "$s\suyo" /grant "*S-1-5-32-545:(OI)(CI)M" | Out-Null }
$k = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Raiz Permisos"
New-Item -Force $k | Out-Null
foreach ($v in @{ DisplayName = "Raiz Permisos"; Publisher = "Raiz Permisos"; InstallLocation = $pmDir; DisplayIcon = "$pmDir\permisos.exe"; UninstallString = "`"$pmDir\no-esta.exe`"" }.GetEnumerator()) {
  New-ItemProperty $k -Name $v.Key -Value $v.Value -Force | Out-Null
}
$antes = @{}; foreach ($s in $pmSitios) { $antes[$s] = Permisos $s }
Comprueba ($antes[$pmDir] -match "0x1200a9;;;BU") "cualquier usuario puede abrir el programa de prueba"

$u = RaizJson @("uninstall", "Raiz Permisos", "--force", "--silent", "--yes") "Raiz Permisos uninstall --force"
if ($u) {
  foreach ($s in $pmSitios) { Comprueba (-not (Test-Path -LiteralPath $s)) "Raiz Permisos sin $s" }
  $acl = Get-Acl -LiteralPath "$Quarantine\$($u.record.id)"
  Comprueba ($acl.AreAccessRulesProtected -and @($acl.Access).Count -eq 2) "en lo guardado solo entran Windows y los administradores"
  # Alguien abre la carpeta de Raíz desde el Explorador con «Continuar», y Raíz la vuelve a cerrar.
  icacls "$env:ProgramData\Raiz" /grant "*S-1-5-32-546:(OI)(CI)R" | Out-Null
  $null = RaizJson @("quarantine", "list") "quarantine list"
  $d = Raiz @("quarantine", "restore", $u.record.id)
  Comprueba ($d.code -eq 0) "Raiz Permisos quarantine restore -> código $($d.code) $($d.err)"
  Comprueba (@((Get-Acl -LiteralPath "$env:ProgramData\Raiz").Access).Count -eq 2) "Raíz ha vuelto a cerrar su carpeta"
  foreach ($s in $pmSitios) {
    $ahora = if (Test-Path -LiteralPath $s) { Permisos $s } else { "(no está)" }
    Comprueba ($ahora -ceq $antes[$s]) "$s vuelve con los permisos que tenía"
    if ($ahora -cne $antes[$s]) { Write-Host "--- antes`n$($antes[$s])`n--- ahora`n$ahora" }
  }
  $null = Raiz @("quarantine", "delete", $u.record.id)
}
Remove-Item -LiteralPath ($pmSitios + $k) -Recurse -Force -ErrorAction SilentlyContinue
