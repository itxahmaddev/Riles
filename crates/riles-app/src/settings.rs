//! User preferences, saved as `key=value` lines.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Details,
    List,
    Grid,
    Columns,
}

impl ThemeChoice {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::System, "Default"),
        (Self::Light, "Light"),
        (Self::Dark, "Dark"),
    ];
}

impl Layout {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Details, "Details"),
        (Self::List, "List"),
        (Self::Grid, "Grid"),
        (Self::Columns, "Columns"),
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub layout: Layout,
    /// 0 (compact) to 4 (extra large).
    pub icon_size: u8,
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub show_sidebar: bool,
    pub show_toolbar: bool,
    pub show_status_bar: bool,
    pub show_info_pane: bool,
    pub confirm_delete: bool,
    pub sidebar_width: f32,
    /// Section names that are folded in the sidebar.
    pub collapsed: Vec<String>,
    /// Folders pinned by the user. `None` means the defaults were never changed.
    pub pinned: Option<Vec<PathBuf>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            layout: Layout::Details,
            icon_size: 2,
            show_hidden: false,
            show_extensions: true,
            show_sidebar: true,
            show_toolbar: true,
            show_status_bar: true,
            show_info_pane: false,
            confirm_delete: true,
            sidebar_width: 240.0,
            collapsed: Vec::new(),
            pinned: None,
        }
    }
}

impl Settings {
    pub fn default_file() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("Riles").join("settings.txt"))
    }

    /// Unknown keys and bad values are ignored, so old and new versions can share the file.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let on = value == "true";
            match key {
                "theme" => {
                    if let Some((theme, _)) = ThemeChoice::ALL.iter().find(|(_, n)| *n == value) {
                        settings.theme = *theme;
                    }
                }
                "layout" => {
                    if let Some((layout, _)) = Layout::ALL.iter().find(|(_, n)| *n == value) {
                        settings.layout = *layout;
                    }
                }
                "icon_size" => settings.icon_size = value.parse().map_or(2, |n: u8| n.min(4)),
                "show_hidden" => settings.show_hidden = on,
                "show_extensions" => settings.show_extensions = on,
                "show_sidebar" => settings.show_sidebar = on,
                "show_toolbar" => settings.show_toolbar = on,
                "show_status_bar" => settings.show_status_bar = on,
                "show_info_pane" => settings.show_info_pane = on,
                "confirm_delete" => settings.confirm_delete = on,
                "sidebar_width" => {
                    if let Ok(width) = value.parse::<f32>() {
                        settings.sidebar_width = width.clamp(180.0, 500.0);
                    }
                }
                "collapsed" => settings.collapsed.push(value.to_owned()),
                // An empty value records that the user unpinned everything.
                "pinned" => {
                    let pinned = settings.pinned.get_or_insert_default();
                    if !value.is_empty() {
                        pinned.push(PathBuf::from(value));
                    }
                }
                _ => {}
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        let theme = ThemeChoice::ALL.iter().find(|(t, _)| *t == self.theme);
        let layout = Layout::ALL.iter().find(|(l, _)| *l == self.layout);
        let mut text = format!(
            "theme={}\nlayout={}\nicon_size={}\nshow_hidden={}\nshow_extensions={}\n\
             show_sidebar={}\nshow_toolbar={}\nshow_status_bar={}\nshow_info_pane={}\n\
             confirm_delete={}\nsidebar_width={}\n",
            theme.map_or("Default", |(_, n)| n),
            layout.map_or("Details", |(_, n)| n),
            self.icon_size,
            self.show_hidden,
            self.show_extensions,
            self.show_sidebar,
            self.show_toolbar,
            self.show_status_bar,
            self.show_info_pane,
            self.confirm_delete,
            self.sidebar_width,
        );
        for name in &self.collapsed {
            text.push_str(&format!("collapsed={name}\n"));
        }
        if let Some(pinned) = &self.pinned {
            if pinned.is_empty() {
                text.push_str("pinned=\n");
            }
            for path in pinned {
                text.push_str(&format!("pinned={}\n", path.display()));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_read_back() {
        let settings = Settings {
            theme: ThemeChoice::Dark,
            layout: Layout::Columns,
            show_hidden: true,
            show_extensions: false,
            collapsed: vec!["Drives".to_owned()],
            pinned: Some(vec![PathBuf::from("C:\\Work = 1")]),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        let none = Settings {
            pinned: Some(Vec::new()),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&none.to_text()), none);
        assert_eq!(Settings::parse("junk\nicon_size=x"), Settings::default());
    }
}
