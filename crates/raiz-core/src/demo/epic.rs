//! Los dos archivos que deja el lanzador de Epic por cada juego: su apunte (`.item`) y, dentro del juego, la
//! lista de lo que puso (`.egstore`). Los usan la demo y las pruebas de `epic.rs`.

fn put_string(out: &mut Vec<u8>, s: &str) {
    if s.is_empty() {
        out.extend(0i32.to_le_bytes());
    } else if s.is_ascii() {
        out.extend((s.len() as i32 + 1).to_le_bytes());
        out.extend(s.as_bytes());
        out.push(0);
    } else {
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        out.extend((-(units.len() as i32)).to_le_bytes());
        out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    }
}

fn block(out: &mut Vec<u8>, inside: Vec<u8>) {
    out.extend((inside.len() as u32 + 4).to_le_bytes());
    out.extend(inside);
}

/// Una lista como las que deja Epic. `how`: 1, comprimida; 2, cifrada.
pub(crate) fn list(files: &[(&str, u64)], how: u8, version: u32) -> Vec<u8> {
    let mut body = Vec::new();
    let mut meta = vec![0];
    meta.extend(version.to_le_bytes());
    meta.extend([0, 0, 0, 0, 0]);
    for s in ["Turaco", "1.0", "nuclearthrone.exe", ""] {
        put_string(&mut meta, s);
    }
    block(&mut body, meta);
    let mut chunks = vec![0];
    chunks.extend(2u32.to_le_bytes());
    chunks.extend(vec![7; 2 * (16 + 8 + 20 + 1 + 4 + 8)]);
    block(&mut body, chunks);
    let mut l = vec![2];
    l.extend((files.len() as u32).to_le_bytes());
    files.iter().for_each(|(n, _)| put_string(&mut l, n));
    files.iter().for_each(|_| put_string(&mut l, ""));
    l.extend(vec![9; files.len() * 21]);
    for (i, _) in files.iter().enumerate() {
        l.extend((i as u32 % 2).to_le_bytes());
        if i % 2 == 1 {
            put_string(&mut l, "idioma");
        }
    }
    for (_, size) in files {
        // En trozos, como los archivos grandes: cada uno no puede medir más de lo que cabe en 32 bits.
        let mut parts = Vec::new();
        let mut left = *size;
        if left > 1 {
            parts.push(1);
            left -= 1;
        }
        while left > 0 {
            parts.push(left.min(u64::from(u32::MAX)));
            left -= left.min(u64::from(u32::MAX));
        }
        l.extend((parts.len() as u32).to_le_bytes());
        for n in parts {
            let mut part = vec![5; 16];
            part.extend(3u32.to_le_bytes());
            part.extend((n as u32).to_le_bytes());
            block(&mut l, part);
        }
    }
    l.extend(vec![0; files.len() * (4 + 4 + 32)]);
    block(&mut body, l);
    let whole = body.len() as u32;
    let body = if how & 1 != 0 { miniz_oxide::deflate::compress_to_vec_zlib(&body, 6) } else { body };
    let mut out = 0x44BE_C00Cu32.to_le_bytes().to_vec();
    out.extend((if version >= 22 { 73u32 } else { 41 }).to_le_bytes());
    out.extend(whole.to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend([1; 20]);
    out.push(how);
    out.extend(version.to_le_bytes());
    if version >= 22 {
        out.extend([4; 32]);
    }
    out.extend(body);
    out
}

/// Un apunte de verdad, recortado. `dir`: con `/` o con `\\`.
pub(crate) fn item(app: &str, title: &str, dir: &str, guid: &str, kinds: &str, main: &str) -> String {
    format!(
        r#"{{"FormatVersion":0,"bIsIncompleteInstall":false,"AppVersionString":"1.2","LaunchExecutable":"nuclearthrone.exe","AppName":"{app}","MainGameAppName":"{main}","DisplayName":"{title}","AppCategories":[{kinds}],"InstallationGuid":"{guid}","InstallLocation":"{dir}","ManifestLocation":"{dir}/.egstore","InstallSize":164670619}}"#
    )
}
