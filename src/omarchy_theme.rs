use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use serde::Deserialize;

/// Omarchy theme colors as defined in colors.toml
#[derive(Debug, Clone, serde::Deserialize)]
pub struct OmarchyColors {
    pub mode: String,
    pub accent: String,
    pub selection: String,
    pub muted: String,
    pub background: String,
    pub dark_background: String,
    pub darker_background: String,
    pub lighter_background: String,
    pub foreground: String,
    pub dark_foreground: String,
    pub light_foreground: String,
    pub bright_foreground: String,
    pub red: String,
    pub yellow: String,
    pub orange: String,
    pub green: String,
    pub cyan: String,
    pub blue: String,
    pub magenta: String,
    pub brown: String,
    pub bright_red: String,
    pub bright_yellow: String,
    pub bright_green: String,
    pub bright_cyan: String,
    pub bright_blue: String,
    pub bright_magenta: String,
}

/// Sublemon theme colors derived from Omarchy theme
#[derive(Debug, Clone)]
pub struct SublemonTheme {
    pub ui: egui::Color32,
    pub sidebar: egui::Color32,
    pub sidebar_row_hover: egui::Color32,
    pub sidebar_row_selected: egui::Color32,
    pub status: egui::Color32,
    pub editor: egui::Color32,
    pub gutter: egui::Color32,
    pub gutter_active_line_bg: egui::Color32,
    pub gutter_line_number: egui::Color32,
    pub gutter_line_number_active: egui::Color32,
    pub minimap: egui::Color32,
    pub minimap_border: egui::Color32,
    pub tab_active: egui::Color32,
    pub tab_inactive: egui::Color32,
    pub tab_hover: egui::Color32,
    pub tab_border: egui::Color32,
    pub foreground: egui::Color32,
    pub foreground_muted: egui::Color32,
    pub selection: egui::Color32,
    pub border: egui::Color32,
    pub is_light: bool,
    // Terminal colors
    pub terminal_bg: egui::Color32,
    pub terminal_fg: egui::Color32,
    pub terminal_cursor: egui::Color32,
    pub terminal_selection: egui::Color32,
    pub terminal_ansi: [egui::Color32; 16],
}

impl SublemonTheme {
    /// Create a Sublemon theme from Omarchy colors
    pub fn from_omarchy(colors: &OmarchyColors) -> Self {
        let is_light = colors.mode == "light";

        // Parse all colors
        let accent = parse_color(&colors.accent).unwrap_or(egui::Color32::from_rgb(197, 144, 67));
        let selection = parse_color(&colors.selection).unwrap_or(egui::Color32::from_rgb(42, 42, 51));
        let muted = parse_color(&colors.muted).unwrap_or(egui::Color32::from_rgb(85, 85, 96));
        let background = parse_color(&colors.background).unwrap_or(egui::Color32::from_rgb(15, 15, 20));
        let dark_background = parse_color(&colors.dark_background).unwrap_or(egui::Color32::from_rgb(10, 10, 14));
        let darker_background = parse_color(&colors.darker_background).unwrap_or(egui::Color32::from_rgb(5, 5, 7));
        let lighter_background = parse_color(&colors.lighter_background).unwrap_or(egui::Color32::from_rgb(31, 31, 40));
        let foreground = parse_color(&colors.foreground).unwrap_or(egui::Color32::from_rgb(216, 216, 216));
        let dark_foreground = parse_color(&colors.dark_foreground).unwrap_or(egui::Color32::from_rgb(122, 122, 133));
        let light_foreground = parse_color(&colors.light_foreground).unwrap_or(egui::Color32::from_rgb(232, 232, 232));
        let bright_foreground = parse_color(&colors.bright_foreground).unwrap_or(egui::Color32::WHITE);

        // ANSI colors
        let red = parse_color(&colors.red).unwrap_or(egui::Color32::from_rgb(176, 80, 80));
        let yellow = parse_color(&colors.yellow).unwrap_or(egui::Color32::from_rgb(212, 175, 55));
        let orange = parse_color(&colors.orange).unwrap_or(egui::Color32::from_rgb(197, 144, 67));
        let green = parse_color(&colors.green).unwrap_or(egui::Color32::from_rgb(106, 168, 79));
        let cyan = parse_color(&colors.cyan).unwrap_or(egui::Color32::from_rgb(138, 154, 171));
        let blue = parse_color(&colors.blue).unwrap_or(egui::Color32::from_rgb(90, 122, 168));
        let magenta = parse_color(&colors.magenta).unwrap_or(egui::Color32::from_rgb(176, 106, 168));
        let brown = parse_color(&colors.brown).unwrap_or(egui::Color32::from_rgb(107, 79, 63));

        let bright_red = parse_color(&colors.bright_red).unwrap_or(egui::Color32::from_rgb(208, 112, 112));
        let bright_yellow = parse_color(&colors.bright_yellow).unwrap_or(egui::Color32::from_rgb(232, 197, 80));
        let bright_green = parse_color(&colors.bright_green).unwrap_or(egui::Color32::from_rgb(140, 200, 111));
        let bright_cyan = parse_color(&colors.bright_cyan).unwrap_or(egui::Color32::from_rgb(170, 184, 200));
        let bright_blue = parse_color(&colors.bright_blue).unwrap_or(egui::Color32::from_rgb(122, 154, 200));
        let bright_magenta = parse_color(&colors.bright_magenta).unwrap_or(egui::Color32::from_rgb(208, 138, 200));

        // Derive UI colors from Omarchy palette
        let ui = if is_light { lighter_background } else { background };
        let sidebar = if is_light { lighter_background } else { dark_background };
        let sidebar_row_hover = if is_light {
            egui::Color32::from_rgb(200, 200, 210)
        } else {
            lighter_background
        };
        let sidebar_row_selected = if is_light {
            egui::Color32::from_rgb(180, 180, 195)
        } else {
            selection
        };
        let status = if is_light { lighter_background } else { darker_background };
        let editor = background;
        let gutter = background;
        let gutter_active_line_bg = lighter_background;
        let gutter_line_number = dark_foreground;
        let gutter_line_number_active = foreground;
        let minimap = if is_light { lighter_background } else { dark_background };
        let minimap_border = muted;
        let tab_active = background;
        let tab_inactive = if is_light { lighter_background } else { dark_background };
        let tab_hover = if is_light {
            egui::Color32::from_rgb(200, 200, 210)
        } else {
            lighter_background
        };
        let tab_border = muted;
        let selection_color = if is_light {
            egui::Color32::from_rgb(180, 207, 239)
        } else {
            accent
        };
        let border = muted;

        Self {
            ui,
            sidebar,
            sidebar_row_hover,
            sidebar_row_selected,
            status,
            editor,
            gutter,
            gutter_active_line_bg,
            gutter_line_number,
            gutter_line_number_active,
            minimap,
            minimap_border,
            tab_active,
            tab_inactive,
            tab_hover,
            tab_border,
            foreground,
            foreground_muted: dark_foreground,
            selection: selection_color,
            border,
            is_light,
            terminal_bg: background,
            terminal_fg: foreground,
            terminal_cursor: accent,
            terminal_selection: selection,
            terminal_ansi: [
                dark_background,    // 0: black
                red,                // 1: red
                green,              // 2: green
                yellow,             // 3: yellow
                blue,               // 4: blue
                magenta,            // 5: magenta
                cyan,               // 6: cyan
                light_foreground,   // 7: white
                dark_foreground,    // 8: bright black
                bright_red,         // 9: bright red
                bright_green,       // 10: bright green
                bright_yellow,      // 11: bright yellow
                bright_blue,        // 12: bright blue
                bright_magenta,     // 13: bright magenta
                bright_cyan,        // 14: bright cyan
                bright_foreground,  // 15: bright white
            ],
        }
    }

    /// Fallback theme when Omarchy is not available
    pub fn default_dark() -> Self {
        let colors = OmarchyColors {
            mode: "dark".to_string(),
            accent: "#c59043".to_string(),
            selection: "#2a2a33".to_string(),
            muted: "#555560".to_string(),
            background: "#0f0f14".to_string(),
            dark_background: "#0a0a0e".to_string(),
            darker_background: "#050507".to_string(),
            lighter_background: "#1f1f28".to_string(),
            foreground: "#d8d8d8".to_string(),
            dark_foreground: "#7a7a85".to_string(),
            light_foreground: "#e8e8e8".to_string(),
            bright_foreground: "#ffffff".to_string(),
            red: "#b05050".to_string(),
            yellow: "#d4af37".to_string(),
            orange: "#c59043".to_string(),
            green: "#6aa84f".to_string(),
            cyan: "#8a9aab".to_string(),
            blue: "#5a7aa8".to_string(),
            magenta: "#b06aa8".to_string(),
            brown: "#6b4f3f".to_string(),
            bright_red: "#d07070".to_string(),
            bright_yellow: "#e8c550".to_string(),
            bright_green: "#8cc86f".to_string(),
            bright_cyan: "#aab8c8".to_string(),
            bright_blue: "#7a9ac8".to_string(),
            bright_magenta: "#d08ac8".to_string(),
        };
        Self::from_omarchy(&colors)
    }

    pub fn default_light() -> Self {
        let colors = OmarchyColors {
            mode: "light".to_string(),
            accent: "#b06a3a".to_string(),
            selection: "#e0e0e8".to_string(),
            muted: "#a0a0b0".to_string(),
            background: "#f8f8fc".to_string(),
            dark_background: "#eeeef2".to_string(),
            darker_background: "#e0e0e8".to_string(),
            lighter_background: "#ffffff".to_string(),
            foreground: "#282830".to_string(),
            dark_foreground: "#7a7a85".to_string(),
            light_foreground: "#181820".to_string(),
            bright_foreground: "#000000".to_string(),
            red: "#c05050".to_string(),
            yellow: "#b89030".to_string(),
            orange: "#c07a3a".to_string(),
            green: "#4a983f".to_string(),
            cyan: "#5a7a8b".to_string(),
            blue: "#4a6aa8".to_string(),
            magenta: "#a05a98".to_string(),
            brown: "#8b6f4f".to_string(),
            bright_red: "#d06060".to_string(),
            bright_yellow: "#c8a040".to_string(),
            bright_green: "#6ac85f".to_string(),
            bright_cyan: "#7a9ac8".to_string(),
            bright_blue: "#6a8ac8".to_string(),
            bright_magenta: "#c07ac8".to_string(),
        };
        Self::from_omarchy(&colors)
    }
}

/// Theme manager that watches for Omarchy theme changes
pub struct OmarchyThemeManager {
    current_theme: Arc<RwLock<SublemonTheme>>,
    theme_path: PathBuf,
    last_modified: Arc<RwLock<Option<fs::Metadata>>>,
    last_check: Arc<RwLock<Instant>>,
}

impl OmarchyThemeManager {
    pub fn new() -> Self {
        let theme_path = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("/"))
            .join(".local/state/omarchy/current/theme/colors.toml");

        let initial_theme = if theme_path.exists() {
            Self::load_theme(&theme_path).unwrap_or_else(|_| SublemonTheme::default_dark())
        } else {
            SublemonTheme::default_dark()
        };

        let last_modified = theme_path.metadata().ok();

        Self {
            current_theme: Arc::new(RwLock::new(initial_theme)),
            theme_path,
            last_modified: Arc::new(RwLock::new(last_modified)),
            last_check: Arc::new(RwLock::new(Instant::now())),
        }
    }

    pub fn get_theme(&self) -> SublemonTheme {
        // Check for theme changes every 500ms
        let mut last_check = self.last_check.write().unwrap();
        if last_check.elapsed() > Duration::from_millis(500) {
            *last_check = Instant::now();
            drop(last_check);
            self.check_and_reload();
        } else {
            drop(last_check);
        }

        self.current_theme.read().unwrap().clone()
    }

    fn check_and_reload(&self) {
        if let Ok(metadata) = self.theme_path.metadata() {
            let mut last_modified = self.last_modified.write().unwrap();
            let should_reload = match last_modified.as_ref() {
                Some(last) => metadata.modified().ok() != last.modified().ok(),
                None => true,
            };

            if should_reload {
                if let Ok(new_theme) = Self::load_theme(&self.theme_path) {
                    *self.current_theme.write().unwrap() = new_theme;
                    *last_modified = Some(metadata);
                }
            }
        }
    }

    fn load_theme(path: &Path) -> Result<SublemonTheme, Box<dyn std::error::Error>> {
        let content = fs::read_to_string(path)?;
        let colors: OmarchyColors = toml::from_str(&content)?;
        Ok(SublemonTheme::from_omarchy(&colors))
    }

    /// Get the current theme name
    pub fn theme_name(&self) -> Option<String> {
        let name_path = self.theme_path.parent()?.join("theme.name");
        fs::read_to_string(name_path).ok().map(|s| s.trim().to_string())
    }
}

/// Parse a hex color string like "#rrggbb" or "#rgb"
fn parse_color(s: &str) -> Option<egui::Color32> {
    let s = s.trim_start_matches('#');
    let (r, g, b) = if s.len() == 6 {
        (
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
        )
    } else if s.len() == 3 {
        (
            u8::from_str_radix(&s[0..1].repeat(2), 16).ok()?,
            u8::from_str_radix(&s[1..2].repeat(2), 16).ok()?,
            u8::from_str_radix(&s[2..3].repeat(2), 16).ok()?,
        )
    } else {
        return None;
    };
    Some(egui::Color32::from_rgb(r, g, b))
}

// Re-export egui for convenience
use eframe::egui;