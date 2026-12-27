//! Demo: dos programas que hace ocho días no estaban.

use chrono::{Duration, Utc};

use crate::platform::Platform;
use crate::{inventory, news};

/// Llegaron juntos: el conversor gratuito y lo que trajo consigo.
const NEW: [&str; 2] = ["Free PDF Converter", "WinRAR"];

/// Mira dos veces, como si Raíz se hubiera abierto antes y después de instalarlos.
pub(super) fn add(p: Platform) -> Platform {
    let mut all = inventory::programs(&p);
    all.extend(inventory::store_programs(&p));
    let before: Vec<_> = all.iter().filter(|q| !NEW.iter().any(|n| q.name.starts_with(n))).cloned().collect();
    let then = Utc::now() - Duration::days(8);
    news::check(&p, &before, then);
    news::check(&p, &all, then);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_nuevo_tiene_fecha_de_esos_dias() {
        let all = crate::Engine::demo().programs();
        for name in NEW {
            let date = all.iter().find(|q| q.name.starts_with(name)).and_then(|q| q.install_date).unwrap();
            assert!((Utc::now().date_naive() - date).num_days() <= 9, "{name}: {date}");
        }
    }
}
