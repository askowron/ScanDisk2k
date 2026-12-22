//! Znaki Unicode -> strona kodowa 437 (kolejność glifów w ROM-ie VGA).

const LOW: &str = "\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼";
const HIGH: &str = "⌂ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

pub fn code(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        _ => LOW
            .chars()
            .position(|x| x == c)
            .or_else(|| HIGH.chars().position(|x| x == c).map(|i| i + 0x7f))
            .map_or(b'?', |i| i as u8),
    }
}
