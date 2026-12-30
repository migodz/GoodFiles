//! The design tokens that the window uses, from docs/design/tokens.json. A test compares them.

/// Opaque unless `a` says otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

pub const fn rgb(rgb: u32) -> Color {
    rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 1.0)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r, g, b, a }
}

/// From top to bottom.
pub type Gradient = [Color; 2];

macro_rules! colors {
    ($($(#[$doc:meta])* $name:ident: $token:literal = $light:expr, $dark:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Colors { $($(#[$doc])* pub $name: Color,)* }

        pub const LIGHT: Colors = Colors { $($name: $light,)* };
        pub const DARK: Colors = Colors { $($name: $dark,)* };

        #[cfg(test)]
        const TOKENS: &[(&str, fn(&Colors) -> Color)] = &[$(($token, |colors| colors.$name),)*];
    };
}

colors! {
    content: "surface-content" = rgb(0xFFFFFF), rgb(0x1D1D1B);
    well: "surface-well" = rgb(0xF3F1EE), rgb(0x1B1B1A);
    /// Buttons on the well.
    segment: "surface-segment" = rgb(0xFFFFFF), rgb(0x3A3A37);
    hover: "surface-hover" = rgba(55, 48, 40, 0.05), rgba(255, 250, 240, 0.05);
    pressed: "surface-selected" = rgba(55, 48, 40, 0.075), rgba(255, 250, 240, 0.085);
    track: "surface-track" = rgb(0xE4E1DC), rgb(0x3A3A37);
    text: "text-primary" = rgb(0x1F1D1A), rgb(0xEEECE8);
    text_secondary: "text-secondary" = rgb(0x57534D), rgb(0xB4B0A9);
    text_tertiary: "text-tertiary" = rgb(0x69645D), rgb(0xA29D94);
    line: "line" = rgba(55, 48, 40, 0.09), rgba(255, 250, 240, 0.08);
    ring: "ring" = rgba(40, 34, 28, 0.10), rgba(255, 250, 240, 0.10);
    accent: "accent" = rgb(0x2A55E5), rgb(0x93A9FF);
    action: "action" = rgb(0x1F1D1A), rgb(0xEEECE8);
    action_text: "action-text" = rgb(0xFFFFFF), rgb(0x1A1917);
    success: "success" = rgb(0x2B6A45), rgb(0x8CCBA2);
    danger: "danger" = rgb(0xB3353F), rgb(0xF0A0A6);
    danger_text: "danger-text" = rgb(0xFFFFFF), rgb(0x2A1214);
    warning: "tag-amber" = rgb(0x8F5A00), rgb(0xE9BE74);
    warning_soft: "tag-amber-soft" = rgb(0xFBF0DA), rgb(0x3A2F1C);
    folder_back_top: "folder-back-top" = rgb(0xCFCAC2), rgb(0x56534D);
    folder_back_bottom: "folder-back-bottom" = rgb(0xBBB5AB), rgb(0x47443F);
    folder_edge: "folder-edge" = rgba(255, 255, 255, 0.95), rgba(255, 250, 240, 0.22);
    folder_ring: "folder-ring" = rgba(60, 50, 40, 0.10), rgba(0, 0, 0, 0.35);
    paper: "paper" = rgb(0xFFFFFF), rgb(0xF3F1ED);
    paper_text: "paper-text" = rgb(0x2A2825), rgb(0x2A2825);
    paper_line: "paper-line" = rgb(0xDDD9D3), rgb(0xD3CFC8);
    /// Of a switch.
    thumb: "slider-thumb" = rgb(0xFFFFFF), rgb(0xEEECE8);
    close_hover: "close-hover" = rgb(0xC2414B), rgb(0xC2414B);
    close_text: "close-text" = rgb(0xFFFFFF), rgb(0xFFFFFF);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub colors: Colors,
    pub folder_front: Gradient,
    /// Of the contents behind the frosted front of the folder.
    pub folder_brightness: f32,
    pub paper_shadow: &'static [Shadow],
    /// Text of a button that does nothing now.
    pub disabled: Color,
    pub dark: bool,
    /// The person's own colours: no transparency, no shadows, and a line around everything.
    pub high_contrast: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

const fn shadow(y: f32, blur: f32, spread: f32, color: Color) -> Shadow {
    Shadow {
        y,
        blur,
        spread,
        color,
    }
}

const LIGHT_PAPER: [Shadow; 3] = [
    shadow(0.0, 0.0, 0.5, rgba(40, 32, 24, 0.14)),
    shadow(1.0, 2.0, 0.0, rgba(40, 32, 24, 0.08)),
    shadow(6.0, 16.0, -4.0, rgba(40, 32, 24, 0.16)),
];
const DARK_PAPER: [Shadow; 3] = [
    shadow(0.0, 0.0, 0.5, rgba(0, 0, 0, 0.5)),
    shadow(1.0, 2.0, 0.0, rgba(0, 0, 0, 0.4)),
    shadow(6.0, 16.0, -4.0, rgba(0, 0, 0, 0.6)),
];

pub const fn theme(dark: bool) -> Theme {
    if dark {
        Theme {
            colors: DARK,
            folder_front: [rgba(92, 89, 83, 0.62), rgba(62, 60, 56, 0.70)],
            folder_brightness: 0.62,
            paper_shadow: &DARK_PAPER,
            disabled: Color {
                a: 0.7,
                ..DARK.text_tertiary
            },
            dark,
            high_contrast: false,
        }
    } else {
        Theme {
            colors: LIGHT,
            folder_front: [rgba(255, 255, 255, 0.74), rgba(246, 243, 238, 0.62)],
            folder_brightness: 1.0,
            paper_shadow: &LIGHT_PAPER,
            disabled: Color {
                a: 0.7,
                ..LIGHT.text_tertiary
            },
            dark,
            high_contrast: false,
        }
    }
}

/// The seven colours of a contrast theme of Windows.
#[derive(Debug, Clone, Copy)]
pub struct SystemColors {
    pub window: Color,
    pub text: Color,
    pub button: Color,
    pub button_text: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub disabled: Color,
}

pub fn high_contrast(system: SystemColors) -> Theme {
    let SystemColors {
        window,
        text,
        button,
        button_text,
        highlight,
        highlight_text,
        disabled,
    } = system;
    Theme {
        colors: Colors {
            content: window,
            well: window,
            segment: button,
            hover: window,
            pressed: window,
            track: window,
            text,
            text_secondary: text,
            text_tertiary: text,
            line: text,
            ring: button_text,
            accent: highlight,
            action: highlight,
            action_text: highlight_text,
            success: text,
            danger: highlight,
            danger_text: highlight_text,
            warning: text,
            warning_soft: window,
            folder_back_top: window,
            folder_back_bottom: window,
            folder_edge: text,
            folder_ring: text,
            paper: window,
            paper_text: text,
            paper_line: text,
            thumb: button_text,
            close_hover: highlight,
            close_text: highlight_text,
        },
        folder_front: [window, window],
        folder_brightness: 1.0,
        paper_shadow: &[],
        disabled,
        dark: false,
        high_contrast: true,
    }
}

pub mod radius {
    pub const KEY: f32 = 5.0;
    pub const TAG: f32 = 6.0;
    pub const ICON_BUTTON: f32 = 7.0;
    pub const CONTROL: f32 = 9.0;
    pub const PREVIEW: f32 = 12.0;
    pub const MENU: f32 = 14.0;
}

pub mod size {
    pub const BUTTON: f32 = 36.0;
}

pub mod text {
    pub const CAPTION: f32 = 12.0;
    pub const LABEL: f32 = 13.0;
    pub const BODY: f32 = 14.0;
    pub const WELCOME: f32 = 28.0;
}

/// In milliseconds.
pub mod motion {
    pub const FAST: f64 = 120.0;
    pub const NORMAL: f64 = 180.0;
    pub const SLOW: f64 = 260.0;
    pub const PULSE: f64 = 1400.0;
    pub const EASE_OUT: [f64; 4] = [0.2, 0.0, 0.0, 1.0];
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn tokens() -> Value {
        serde_json::from_str(include_str!("../../../../docs/design/tokens.json")).unwrap()
    }

    fn color(text: &str) -> Color {
        if let Some(hex) = text.strip_prefix('#') {
            return rgb(u32::from_str_radix(hex, 16).unwrap());
        }
        let numbers: Vec<f32> = text
            .trim_start_matches("rgba(")
            .trim_end_matches(')')
            .split(',')
            .map(|number| number.parse().unwrap())
            .collect();
        rgba(
            numbers[0] as u8,
            numbers[1] as u8,
            numbers[2] as u8,
            numbers[3],
        )
    }

    #[test]
    fn colors_follow_the_design_tokens() {
        let tokens = tokens();
        for (dark, name) in [(false, "light"), (true, "dark")] {
            let value = |group: &str, token: &str| {
                let value = &tokens[group][token][name];
                value
                    .as_str()
                    .unwrap_or_else(|| panic!("{token}"))
                    .to_owned()
            };
            let theme = theme(dark);
            for (token, get) in TOKENS {
                assert_eq!(
                    get(&theme.colors),
                    color(&value("color", token)),
                    "{token} {name}"
                );
            }
            let front = value("color", "folder-front");
            let stops: Vec<_> = front
                .trim_start_matches("linear-gradient(180deg,")
                .split_inclusive(')')
                .map(|stop| stop.trim_start_matches(','))
                .filter(|stop| stop.starts_with("rgba"))
                .map(color)
                .collect();
            assert_eq!(theme.folder_front[..], stops);
            let brightness = value("color", "folder-content-brightness");
            assert_eq!(theme.folder_brightness, brightness.parse::<f32>().unwrap());
            let shadows: String = theme
                .paper_shadow
                .iter()
                .map(|shadow| {
                    let length = |value: f32| match value {
                        0.0 => "0".to_owned(),
                        _ => format!("{value}px").replace("0.5", ".5"),
                    };
                    let Color { r, g, b, a } = shadow.color;
                    let spread = match shadow.spread {
                        0.0 => String::new(),
                        spread => format!(" {}", length(spread)),
                    };
                    format!(
                        "0 {} {}{spread} rgba({r},{g},{b},{})",
                        length(shadow.y),
                        length(shadow.blur),
                        a.to_string().trim_start_matches('0'),
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(shadows, value("shadow", "shadow-paper"));
        }
    }

    #[test]
    fn sizes_and_durations_follow_the_design_tokens() {
        let tokens = tokens();
        for (group, token, value) in [
            ("radius", "key", radius::KEY),
            ("radius", "tag", radius::TAG),
            ("radius", "icon-button", radius::ICON_BUTTON),
            ("radius", "control", radius::CONTROL),
            ("radius", "preview", radius::PREVIEW),
            ("radius", "menu", radius::MENU),
            ("size", "button", size::BUTTON),
            ("text", "size-caption", text::CAPTION),
            ("text", "size-label", text::LABEL),
            ("text", "size-body", text::BODY),
            ("text", "size-welcome", text::WELCOME),
        ] {
            assert_eq!(tokens[group][token], format!("{value}px"), "{token}");
        }
        for (token, value) in [
            ("fast", motion::FAST),
            ("normal", motion::NORMAL),
            ("slow", motion::SLOW),
            ("pulse", motion::PULSE),
        ] {
            assert_eq!(tokens["motion"][token], format!("{value}ms"), "{token}");
        }
        let [a, b, c, d] = motion::EASE_OUT;
        assert_eq!(
            tokens["motion"]["ease-out"],
            format!("cubic-bezier({a}, {b}, {c}, {d})")
        );
    }
}
