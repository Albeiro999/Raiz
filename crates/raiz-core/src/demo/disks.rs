//! Demo: cómo estaban los discos hace 24 días, para que se vea qué ha crecido.

use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use chrono::{Duration, Utc};

use super::MB;
use crate::disk::{Stone, memory};
use crate::engine::Engine;
use crate::platform::Platform;
use crate::{history, winpath};

/// Lo que no había entonces, en MB: lo que trajo una actualización, los vídeos y las fotos de una boda…
const NEW: [(&str, u64); 5] = [
    (r"C:\Program Files\Epic Games\MareaDeCobre\Content", 24_600),
    (r"C:\Users\Ana\Videos\Boda de Marta", 13_900),
    (r"C:\Users\Ana\Downloads\Fotos boda (original).zip", 6_300),
    (r"C:\Users\Ana\AppData\Local\Docker\wsl", 5_900),
    (r"D:\SteamLibrary\steamapps\common\Vastlands of Oru\Data", 12_300),
];

/// Se miden como están y se les quita eso. Lo mismo vale para todas las demos: medir tarda.
pub(super) fn add(p: Platform) -> Platform {
    static OLD: OnceLock<Vec<u8>> = OnceLock::new();
    let path = winpath::join(&history::dir(&p).unwrap_or_default(), memory::FILE);
    let old = OLD.get_or_init(|| {
        let e = Engine::new(p.clone());
        let mut all = e.programs();
        all.extend(e.store_programs());
        for d in e.drives() {
            let Some(mut g) = e.ground(&d, &all, &AtomicBool::new(false), &|_| {}) else { continue };
            for (path, mb) in NEW {
                if let Some(s) = g.strata.iter_mut().find(|s| s.stones.iter().any(|x| has(x, path))) {
                    s.bytes -= mb * MB;
                    g.drive.free += mb * MB;
                    shrink(&mut s.stones, path, mb * MB);
                }
            }
            memory::remember(&p, &mut g, Utc::now() - Duration::days(24));
        }
        p.fs.read_file(&path, 64 << 20).unwrap_or_default()
    });
    let _ = p.fs.write_file(&path, old);
    p
}

fn has(s: &Stone, path: &str) -> bool {
    winpath::is_within(path, &s.path)
}

/// A la carpeta en la que está y, dentro de ella, a las suyas.
fn shrink(list: &mut Vec<Stone>, path: &str, bytes: u64) {
    if let Some(s) = list.iter_mut().filter(|s| has(s, path)).max_by_key(|s| s.path.len()) {
        s.bytes -= bytes;
        shrink(&mut s.inside, path, bytes);
    }
    list.retain(|s| s.bytes > 0);
}
