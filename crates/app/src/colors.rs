/// Page colour behind the interface, so that a window never flashes white while it loads.
/// Equal to `surface-content` of the design tokens.
pub const fn background(dark: bool) -> [u8; 3] {
    if dark {
        [0x1D, 0x1D, 0x1B]
    } else {
        [0xFF, 0xFF, 0xFF]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_follows_the_design_tokens() {
        let tokens = include_str!("../../../ui/packages/tokens/src/tokens.json");
        let tokens: serde_json::Value = serde_json::from_str(tokens).unwrap();
        for (theme, dark) in [("light", false), ("dark", true)] {
            let [r, g, b] = background(dark);
            assert_eq!(
                tokens["color"]["surface-content"][theme],
                format!("#{r:02X}{g:02X}{b:02X}")
            );
        }
    }
}
