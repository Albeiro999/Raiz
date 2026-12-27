//! Demo: en qué se va `C:` y `D:` además de en los programas: las cosas de Ana, lo que guardan los
//! programas, lo que deja Windows y los instaladores olvidados en Descargas.

use super::*;

/// Lo que ocupan los puntos de restauración: solo lo sabe Windows.
pub(super) const RESTORE_POINTS: u64 = 9 * GB + 200 * MB;
/// Las actualizaciones guardadas para otros equipos.
pub(super) const DELIVERY: u64 = 1_430 * MB;

fn mb(n: u64) -> u64 {
    n * MB
}

fn ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * 86_400)
}

fn many(c: &Ctx, base: &str, list: &[(&str, u64)], t: SystemTime) {
    for (name, size) in list {
        c.file(&winpath::join(base, name), mb(*size), t);
    }
}

/// Un programa de Windows con una sección y algo detrás.
fn pe(section: &[u8; 8], inside: &[u8], after: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 0x400];
    b[..2].copy_from_slice(b"MZ");
    b[0x3C] = 0x80;
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    b[0x86] = 1;
    let table = 0x80 + 24;
    b[table..table + 8].copy_from_slice(section);
    b[table + 16..table + 20].copy_from_slice(&0x200u32.to_le_bytes());
    b[table + 20..table + 24].copy_from_slice(&0x200u32.to_le_bytes());
    b[0x200..0x200 + inside.len()].copy_from_slice(inside);
    b.extend_from_slice(after);
    b
}

/// Sus cosas, la carpeta suelta y lo que Windows deja en el disco.
pub(super) fn add(c: &Ctx) {
    let d = &c.d;
    let t = at(2025, 5, 14, 18, 0, 0);

    many(c, &d.videos, &[
        (r"Viaje a Japón\dia01-03.mp4", 11_800), (r"Viaje a Japón\dia04-07.mp4", 14_300), (r"Viaje a Japón\dia08-12.mp4", 9_100),
        (r"Boda de Marta\ceremonia.mov", 8_700), (r"Boda de Marta\baile.mov", 5_200),
        (r"Capturas de juego\mejores jugadas.mp4", 3_900), (r"Capturas de juego\directo-marzo.mp4", 2_600),
        ("video familiar 2019 remasterizado.mkv", 12_400), ("concierto completo.mp4", 3_600),
    ], t);
    for (year, size) in [(2025, 9_600), (2024, 8_100), (2023, 6_300), (2022, 4_700)] {
        let dir = format!(r"{}\{year}", d.pictures);
        c.bulk(&dir, &[("verano.zip", 5), ("IMG_0012.raw", 2), ("IMG_0013.raw", 3)], mb(size), at(year, 8, 20, 19, 0, 0));
    }
    many(c, &d.downloads, &[
        ("Fotos boda (original).zip", 6_300), ("ubuntu-24.04-desktop-amd64.iso", 5_800), ("curso-fotografia.zip", 4_100),
        ("presentacion-final.pptx", 180), ("manual-camara.pdf", 40),
    ], at(2025, 11, 3, 12, 0, 0));
    many(c, &d.documents, &[(r"Universidad\apuntes-escaneados.pdf", 2_300), (r"Trabajo\archivo-2023.zip", 2_900), (r"Trabajo\informes.docx", 640), ("Recetas.docx", 12)], t);
    many(c, &d.music, &[(r"Biblioteca\Discos en FLAC.zip", 6_400), (r"Biblioteca\Mezclas.zip", 1_900), (r"Grabaciones de voz\ensayo.wav", 620)], t);
    many(c, &d.desktop, &[("maqueta-salon.blend", 1_900), ("escaneos.zip", 1_100)], t);
    many(c, &format!(r"{}\Saved Games", d.user_profile), &[(r"Hollow Grove\copia.sav", 12), (r"Simulador de granja\partidas.dat", 1_350)], t);
    many(c, &format!(r"{}\OneDrive", d.user_profile), &[(r"Fotos del móvil\2025.zip", 9_800), (r"Proyectos compartidos\maqueta.psd", 4_700)], t);

    // Una carpeta suelta en el disco.
    many(c, &format!(r"{}Proyectos", d.system_drive), &[
        (r"maquinas virtuales\pruebas.vhdx", 18_600), (r"animacion corta\render.zip", 9_300), (r"web antigua\copia.tar", 3_100),
    ], t);

    // Lo que guardan programas que no se instalan con un instalador de Windows.
    many(c, &d.user_profile, &[(r".ollama\models\blobs\sha256-7a1c", 14_600), (r".ollama\models\blobs\sha256-b90e", 6_700), (r".android\avd\Pixel_8.avd\userdata.img", 16_400)], t);
    many(c, &d.local_app_data, &[(r"Docker\wsl\disk\docker_data.vhdx", 17_200)], t);

    // Windows: hibernación, memoria de reserva, el Windows anterior, actualizaciones e instaladores.
    let root = &d.system_drive;
    many(c, root, &[("hiberfil.sys", 13_000), ("pagefile.sys", 8_704), ("swapfile.sys", 256)], ago(0));
    many(c, &format!(r"{root}Windows.old"), &[
        (r"Windows\System32\config\SYSTEM.old", 9_800), (r"Program Files\Windows\archivos.cab", 7_600), (r"Users\Ana\AppData\copia.dat", 5_500),
    ], ago(120));
    many(c, &format!(r"{}\SoftwareDistribution\Download", d.windows), &[(r"a81f3c\actualizacion.cab", 2_100), (r"b02d9e\paquete.psf", 640)], ago(6));
    many(c, &format!(r"{}\Installer", d.windows), &[("1a2b3c.msi", 1_300), ("4d5e6f.msp", 2_900)], ago(200));
    many(c, &format!(r"{root}$Recycle.Bin\S-1-5-21-1004336348-1177238915-682003330-1001"), &[("$R7K2QX.mp4", 1_180), ("$RM41PA.zip", 460)], ago(30));

    // Copias de lo de otro disco.
    let t2 = at(2025, 9, 1, 10, 0, 0);
    many(c, r"D:\Grabaciones", &[(r"2024\directos.mkv", 71_000), (r"2025\directos.mkv", 96_500), (r"2025\tutoriales.mp4", 18_700)], t2);
    many(c, r"D:\Copias", &[(r"Portátil viejo\disco-completo.img", 138_000), (r"Fotos de siempre\fotos.zip", 52_300), (r"Documentos\documentos.7z", 8_900)], t2);

    // La caché de Acrobat, que también es suya.
    many(c, &format!(r"{}\Adobe\Acrobat\DC", d.local_app_data), &[(r"Cache\AcroFnt.lst", 2), (r"Cache\miniaturas.dat", 610)], t);

    // El instalador del controlador que NVIDIA App dejó descargado.
    let nv = format!(r"{}\NVIDIA Corporation\Downloader", d.program_data);
    c.bulk(&format!(r"{nv}\4f8c2a1e9d"), &[("566.36-desktop-win10-win11-64bit.exe", 1)], mb(690), ago(80));
    c.text(&format!(r"{nv}\status.json"), "{}", ago(80));

    // Dos instaladores olvidados en Descargas; el de VLC, de un programa que ya está.
    let nsis = pe(b".text\0\0\0", b"", b"\0\0\0\0\xEF\xBE\xAD\xDENullsoftInst");
    let inno = pe(b".rsrc\0\0\0", b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A", b"");
    c.fs.add_file_head(&format!(r"{}\vlc-3.0.20-win64.exe", d.downloads), nsis, mb(43), ago(210));
    c.fs.add_file_head(&format!(r"{}\audacity-win-3.4.2-64bit.exe", d.downloads), inno, mb(14), ago(150));
}
