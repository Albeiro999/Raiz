//! Texto en columnas.

/// Columnas que ocupa en la consola: en chino, japonés y coreano y en los emojis, dos.
fn cols(c: char) -> usize {
    match u32::from(c) {
        // Acentos sueltos y marcas que no se ven.
        0x300..=0x36F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F => 0,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF => 2,
        0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 => 2,
        0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

pub fn width(s: &str) -> usize {
    s.chars().map(cols).sum()
}

/// Recorta a `max` columnas añadiendo «…». Un salto de línea en un nombre no parte la fila.
pub fn truncate(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if width(&s) <= max {
        return s;
    }
    if max == 0 {
        return String::new();
    }
    let mut used = 0;
    let mut out: String = s.chars().take_while(|c| {
        used += cols(*c);
        used < max
    }).collect();
    out.push('…');
    out
}

/// Rellena a la derecha hasta `to` columnas.
pub fn pad(s: &str, to: usize) -> String {
    format!("{s}{}", " ".repeat(to.saturating_sub(width(s))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
        assert_eq!(pad("ñu", 4), "ñu  ");
    }

    #[test]
    fn truncate_every_length_is_char_safe() {
        let s = "Configuración 测试程序 🎮";
        for max in 0..40 {
            let r = truncate(s, max);
            assert!(width(&r) <= max, "max={max} -> {r}");
            if max >= width(s) {
                assert_eq!(r, s);
            } else if max > 0 {
                assert!(r.ends_with('…'));
            }
        }
        assert_eq!(truncate("", 0), "");
        assert_eq!(truncate("🎮🎮🎮", 3), "🎮…");
        assert_eq!(truncate("a\r\nb", 9), "a  b");
    }

    #[test]
    fn en_chino_cada_letra_ocupa_dos_columnas() {
        assert_eq!(width("测试ñ"), 5);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(pad("测试", 6), "测试  ");
        assert_eq!(pad("测试", 0), "测试");
        assert_eq!(pad("", 3), "   ");
        assert_eq!(truncate("测试程序", 6), "测试…");
        assert_eq!(width(&pad(&truncate(&"测".repeat(100), 34), 34)), 34);
    }
}
