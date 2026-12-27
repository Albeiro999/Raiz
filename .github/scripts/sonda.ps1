# Preguntas a un Windows de verdad mientras se programa la 1.1. Se quita cuando estén contestadas.
# Una app de la Store que vive en otro disco: ¿dónde guarda lo suyo, qué borra Windows y a dónde tiene que volver?
$ErrorActionPreference = 'Continue'
Write-Host (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) $($_.Version)" })
$dir = Join-Path $env:RUNNER_TEMP "sonda"; New-Item -ItemType Directory -Force $dir | Out-Null
$yo = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
if (-not (Test-Path D:\)) {
  "create vdisk file=`"$dir\d.vhd`" maximum=2000 type=expandable`nselect vdisk file=`"$dir\d.vhd`"`nattach vdisk`ncreate partition primary`nformat fs=ntfs quick`nassign letter=D" | Set-Content "$dir\d.txt" -Encoding ascii
  diskpart /s "$dir\d.txt" | Select-Object -Last 3 | Write-Host
}
Write-Host "yo soy $yo; D: es $((Get-Volume -DriveLetter D).FileSystemType)"

# ---- La app: escribe en su LocalState lo que lee en él.
@'
using System; using System.IO; using System.Runtime.InteropServices; using System.Text;
class A {
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern int GetCurrentPackageFamilyName(ref int n, StringBuilder s);
  static void Main(string[] a) {
    int n = 256; StringBuilder s = new StringBuilder(n);
    if (a.Length == 0 || GetCurrentPackageFamilyName(ref n, s) != 0) return;
    string d = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Packages\" + s + @"\LocalState");
    string leido; try { leido = File.ReadAllText(Path.Combine(d, @"notas\mia.txt")); } catch (Exception e) { leido = e.GetType().Name; }
    File.WriteAllText(Path.Combine(d, "visto.txt"), a[0] + ":" + leido);
  }
}
'@ | Set-Content "$dir\app.cs"
$sdk = { param($exe) Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\$exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName }
$src = "$dir\app"; New-Item -ItemType Directory -Force $src | Out-Null
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe "/out:$src\app.exe" "$dir\app.cs" | Write-Host
[IO.File]::WriteAllBytes("$src\logo.png", [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='))
@'
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="Raiz.Sonda" Publisher="CN=RaizSonda" Version="1.0.0.0" ProcessorArchitecture="x64"/>
  <Properties><DisplayName>Raiz Sonda</DisplayName><PublisherDisplayName>Raiz Pruebas</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"/></Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications><Application Id="App" Executable="app.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements DisplayName="Raiz Sonda" Description="x" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png"/></Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
'@ | Set-Content -Encoding utf8 "$src\AppxManifest.xml"
foreach ($v in "AllowAllTrustedApps", "AllowDevelopmentWithoutDevLicense") { reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v $v /t REG_DWORD /d 1 /f | Out-Null }
$cert = New-SelfSignedCertificate -Type Custom -Subject "CN=RaizSonda" -KeyUsage DigitalSignature -CertStoreLocation Cert:\LocalMachine\My -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
Export-Certificate -Cert $cert -FilePath "$dir\firma.cer" | Out-Null
Import-Certificate -FilePath "$dir\firma.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$msix = "$dir\sonda.msix"
& (& $sdk "makeappx.exe") pack /o /d $src /p $msix | Select-Object -Last 1 | Write-Host
& (& $sdk "signtool.exe") sign /fd SHA256 /sm /sha1 $cert.Thumbprint $msix | Select-Object -Last 1 | Write-Host

# ---- Lo que se mira.
$script:familia = "Raiz.Sonda_sin"; $script:volD = $null
function EnC { "$env:LOCALAPPDATA\Packages\$script:familia" }
function EnD { "D:\WpSystem\$yo\AppData\Local\Packages\$script:familia" }
function Fila($e) { "     {0,-60} {1} {2}" -f $e.FullName.Replace($yo, "<SID>").Replace($script:familia, "<FAM>"), $e.Attributes, $(if ($e.LinkType) { "$($e.LinkType) -> $($e.Target)".Replace($yo, "<SID>").Replace($script:familia, "<FAM>") }) }
function Foto($que) {
  Write-Host "`n---- $que"
  foreach ($d in (EnC), (EnD)) {
    $e = Get-Item -LiteralPath $d -Force -ErrorAction SilentlyContinue
    if (-not $e) { Write-Host "   (no está) $($d.Replace($yo, '<SID>').Replace($script:familia, '<FAM>'))"; continue }
    Write-Host (Fila $e)
    Get-ChildItem -LiteralPath $d -Force | ForEach-Object { Write-Host (Fila $_) }
  }
  foreach ($d in (EnC), (EnD)) { $n = "$d\LocalState\notas\mia.txt"; Write-Host "     nota en $($d.Substring(0,2)): $(if (Test-Path -LiteralPath $n) { Get-Content -LiteralPath $n -Raw } else { '(no está)' })" }
}
function Permisos($d) { if (Test-Path -LiteralPath $d) { Write-Host "     $($d.Replace($yo, '<SID>').Replace($script:familia, '<FAM>')): $((Get-Acl -LiteralPath $d).Sddl)" } else { Write-Host "     (no está) $d" } }
function Pon($disco) {
  try { if ($disco) { Add-AppxPackage -Path $msix -Volume $script:volD -ErrorAction Stop } else { Add-AppxPackage -Path $msix -ErrorAction Stop } } catch { Write-Host "   NO se instala en '$disco': $_" }
  $k = Get-AppxPackage -Name Raiz.Sonda
  if ($k) { $script:familia = $k.PackageFamilyName; Write-Host "   instalada en $($k.InstallLocation)" }
}
function Quita {
  $k = Get-AppxPackage -Name Raiz.Sonda
  if ($k) { try { Remove-AppxPackage -Package $k.PackageFullName -ErrorAction Stop } catch { Write-Host "   NO se quita: $_" } }
  try { Get-AppxPackage -AllUsers -Name Raiz.Sonda | ForEach-Object { Remove-AppxPackage -Package $_.PackageFullName -AllUsers -ErrorAction Stop } } catch { Write-Host "   (AllUsers: $_)" }
  Start-Sleep 3
}
function Siembra($base, $texto) { New-Item -ItemType Directory -Force "$base\LocalState\notas" | Out-Null; Set-Content -LiteralPath "$base\LocalState\notas\mia.txt" $texto -NoNewline }
function Abre($vez) {
  $visto = "$(EnC)\LocalState\visto.txt"; Remove-Item -LiteralPath $visto -Force -ErrorAction SilentlyContinue
  $k = Get-AppxPackage -Name Raiz.Sonda
  try { Invoke-CommandInDesktopPackage -PackageFamilyName $script:familia -AppId App -Command "$($k.InstallLocation)\app.exe" -Args $vez -ErrorAction Stop } catch { Write-Host "   no se abre: $_" }
  foreach ($i in 1..20) { if (Test-Path -LiteralPath $visto) { break }; Start-Sleep -Milliseconds 500 }
  Write-Host "     la app dice: $(Get-Content -LiteralPath $visto -Raw -ErrorAction SilentlyContinue)"
}
function Limpia { foreach ($d in (EnC), (EnD)) { if (Test-Path -LiteralPath $d) { Get-ChildItem -LiteralPath $d -Force | Where-Object LinkType | ForEach-Object { [IO.Directory]::Delete($_.FullName) }; Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction Continue } } }

Write-Host "`n=================== El disco"
Get-AppxVolume | Format-List | Out-String | Write-Host
foreach ($x in "D:\", "D:", "D:\WindowsApps") { try { Add-AppxVolume -Path $x -ErrorAction Stop | Out-Null; Write-Host "   añadido como '$x'"; break } catch { Write-Host "   NO con '$x': $_" } }
Get-AppxVolume | Format-List | Out-String | Write-Host
$script:volD = Get-AppxVolume | Where-Object { $_.PackageStorePath -like "D:*" } | Select-Object -First 1
Get-ChildItem D:\ -Force | ForEach-Object { Write-Host "     $($_.FullName) $($_.Attributes)" }

Write-Host "`n=================== A. Instalada en D:"
Pon "D:\"
Foto "recién instalada en D:"
foreach ($d in "D:\WindowsApps", "D:\WpSystem", "D:\WpSystem\$yo", "D:\WpSystem\$yo\AppData", "D:\WpSystem\$yo\AppData\Local\Packages", (EnD), "$(EnD)\LocalState", (EnC), "$(EnC)\LocalState") { Permisos $d }
Write-Host "   lo que hay en D:\WpSystem:"; Get-ChildItem D:\WpSystem -Recurse -Depth 4 -Force -ErrorAction Continue | ForEach-Object { Write-Host (Fila $_) }
Siembra (EnC) "sembrada en C"
Foto "con una nota escrita por el camino de C:"
Abre "A"
Quita
Foto "quitada"
Permisos (EnD); Permisos (EnC)

Write-Host "`n=================== B. La nota vuelve a D: y se instala otra vez en D:"
Siembra (EnD) "devuelta a D"
Foto "devuelta"
Pon "D:\"; Foto "instalada otra vez en D:"; Abre "B"
Quita; Limpia

Write-Host "`n=================== C. La nota vuelve a C: (carpetas de verdad) y se instala otra vez en D:"
Siembra (EnC) "devuelta a C"
Pon "D:\"; Foto "instalada otra vez en D:"; Abre "C"
Quita; Foto "quitada"; Limpia

Write-Host "`n=================== D. La nota vuelve a D: y se instala en C:"
Siembra (EnD) "devuelta a D"
Pon ""; Foto "instalada en C:"; Abre "D"
Quita; Foto "quitada"; Limpia

Write-Host "`n=================== E. Instalada en C: y movida a D:"
Pon ""; Siembra (EnC) "de cuando estaba en C"
$k = Get-AppxPackage -Name Raiz.Sonda
try { Move-AppxPackage -Package $k.PackageFullName -Volume $script:volD -ErrorAction Stop | Out-Null } catch { Write-Host "   NO se mueve: $_" }
Write-Host "   ahora en $((Get-AppxPackage -Name Raiz.Sonda).InstallLocation)"
Foto "movida a D:"; Abre "E"
Quita; Foto "quitada"; Limpia
Get-ChildItem D:\ -Force | ForEach-Object { Write-Host "     $($_.FullName) $($_.Attributes)" }
exit 0
