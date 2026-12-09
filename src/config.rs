use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Light,
    Warm,
    Dark,
    Nord,
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 4] = [
        ThemeKind::Light,
        ThemeKind::Warm,
        ThemeKind::Dark,
        ThemeKind::Nord,
    ];

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "warm" => Self::Warm,
            "dark" => Self::Dark,
            "nord" => Self::Nord,
            _ => Self::Light,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Warm => "warm",
            Self::Dark => "dark",
            Self::Nord => "nord",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Light => "清爽浅色",
            Self::Warm => "暖白纸感",
            Self::Dark => "极客深色",
            Self::Nord => "极光深蓝",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Light => Self::Warm,
            Self::Warm => Self::Dark,
            Self::Dark => Self::Nord,
            Self::Nord => Self::Light,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Light => 0,
            Self::Warm => 1,
            Self::Dark => 2,
            Self::Nord => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_token: String,
    #[serde(default)]
    pub space_uid: String,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default = "default_true")]
    pub auto_hide_edge: bool,
    #[serde(default)]
    pub dock_edge: String,
    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_editor_height")]
    pub editor_height: f32,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_quick_tags")]
    pub quick_tags: Vec<String>,
}

fn default_hotkey() -> String {
    "Alt+M".to_string()
}

fn default_theme() -> String {
    "light".to_string()
}

fn default_true() -> bool {
    true
}

fn default_window_width() -> f32 {
    444.0
}

fn default_editor_height() -> f32 {
    92.0
}

fn default_quick_tags() -> Vec<String> {
    vec!["#AI对话".to_string(), "#工作".to_string()]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            api_token: String::new(),
            space_uid: String::new(),
            hotkey: default_hotkey(),
            theme: default_theme(),
            always_on_top: true,
            auto_hide_edge: true,
            dock_edge: String::new(),
            window_width: default_window_width(),
            editor_height: default_editor_height(),
            start_minimized: false,
            quick_tags: default_quick_tags(),
        }
    }
}

impl AppConfig {
    pub fn is_configured(&self) -> bool {
        let url = self.base_url.trim();
        let tok = self.api_token.trim();
        let uid = self.space_uid.trim();
        (url.starts_with("http://") || url.starts_with("https://"))
            && !tok.is_empty()
            && !tok.contains("replace_me")
            && !uid.is_empty()
            && !uid.contains("replace-with")
    }

    pub fn space_resource_name(&self) -> String {
        let uid = self.space_uid.trim();
        if uid.starts_with("spaces/") {
            uid.to_string()
        } else {
            format!("spaces/{}", uid)
        }
    }

    pub fn raw_space_uid(&self) -> String {
        let uid = self.space_uid.trim();
        uid.strip_prefix("spaces/").unwrap_or(uid).to_string()
    }

    pub fn normalized_base_url(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }

    pub fn theme_kind(&self) -> ThemeKind {
        ThemeKind::from_str(&self.theme)
    }

    pub fn set_theme(&mut self, kind: ThemeKind) {
        self.theme = kind.as_str().to_string();
    }

    pub fn parse_hotkey(&self) -> (HOT_KEY_MODIFIERS, u32) {
        let mut mods = MOD_NOREPEAT;
        let mut vk: u32 = b'M' as u32;

        for part in self.hotkey.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            match part.to_ascii_uppercase().as_str() {
                "ALT" => mods |= MOD_ALT,
                "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
                "SHIFT" => mods |= MOD_SHIFT,
                "WIN" | "SUPER" => mods |= MOD_WIN,
                s if s.len() == 1 => {
                    let ch = s.as_bytes()[0];
                    if ch.is_ascii_alphanumeric() {
                        vk = ch as u32;
                    }
                }
                s if s.starts_with('F') => {
                    if let Ok(n) = s[1..].parse::<u32>() {
                        if (1..=12).contains(&n) {
                            vk = 0x70 + (n - 1);
                        }
                    }
                }
                "SPACE" => vk = 0x20,
                _ => {}
            }
        }

        if mods == MOD_NOREPEAT {
            mods |= MOD_ALT;
        }
        (mods, vk)
    }

    /// Loads existing config.toml or returns an unconfigured default so the GUI can prompt Settings.
    pub fn load_or_default() -> (Self, PathBuf, bool) {
        let candidates = config_candidates();
        for path in &candidates {
            if path.exists() {
                if let Ok(raw) = fs::read_to_string(path) {
                    if let Ok(cfg) = toml::from_str::<AppConfig>(&raw) {
                        let needs_setup = !cfg.is_configured();
                        return (cfg, path.clone(), needs_setup);
                    }
                }
            }
        }

        let target = candidates
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from("config.toml"));
        (AppConfig::default(), target, true)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let text = toml::to_string_pretty(self)
            .map_err(|e| format!("序列化配置失败: {}", e))?;
        fs::write(path, text).map_err(|e| format!("保存配置失败: {}", e))
    }
}

fn config_candidates() -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            list.push(dir.join("config.toml"));
            // When running from target/debug or target/release during dev, also check workspace root
            if let Some(parent1) = dir.parent() {
                if let Some(parent2) = parent1.parent() {
                    list.push(parent2.join("config.toml"));
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let p = cwd.join("config.toml");
        if !list.contains(&p) {
            list.push(p);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let p = PathBuf::from(appdata).join("bianxie").join("config.toml");
        if !list.contains(&p) {
            list.push(p);
        }
    }
    list
}
