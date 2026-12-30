/// Page colour behind the interface, so that a window never flashes white while it loads.
/// Equal to `surface-content` of the design tokens.
pub const fn background(dark: bool) -> [u8; 3] {
    if dark {
        [0x1D, 0x1D, 0x1B]
    } else {
        [0xFF, 0xFF, 0xFF]
    }
}

/// Text that Windows draws on that colour. Equal to `text-primary` of the design tokens.
#[cfg(any(windows, test))]
pub const fn text(dark: bool) -> [u8; 3] {
    if dark {
        [0xEE, 0xEC, 0xE8]
    } else {
        [0x1F, 0x1D, 0x1A]
    }
}

/// `DWMWA_BORDER_COLOR` of a window. The shadow marks a light window well enough; a dark one
/// needs a line to stand out from a dark desktop.
#[cfg(any(windows, test))]
pub const fn border(dark: bool) -> u32 {
    if dark { 0x003C_3F40 } else { 0xFFFF_FFFE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_the_design_tokens() {
        let tokens = include_str!("../../../ui/packages/tokens/src/tokens.json");
        let tokens: serde_json::Value = serde_json::from_str(tokens).unwrap();
        for (theme, dark) in [("light", false), ("dark", true)] {
            for (token, color) in [
                ("surface-content", background(dark)),
                ("text-primary", text(dark)),
            ] {
                let [r, g, b] = color;
                assert_eq!(
                    tokens["color"][token][theme],
                    format!("#{r:02X}{g:02X}{b:02X}")
                );
            }
        }
    }

    #[test]
    fn only_dark_windows_have_a_line_around_them() {
        const NONE: u32 = 0xFFFF_FFFE;
        assert_eq!(border(false), NONE);
        assert_ne!(border(true), NONE);
    }
}
