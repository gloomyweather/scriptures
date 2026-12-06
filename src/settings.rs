use gtk::glib;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Fast,
    #[default]
    Balanced,
    Advanced,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Balanced, Self::Advanced];

    fn key(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Advanced => "advanced",
        }
    }

    fn from_contents(contents: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.key() == contents.trim())
            .unwrap_or_default()
    }

    fn path() -> PathBuf {
        glib::user_config_dir().join("scriptures/mode")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path())
            .map(|value| Self::from_contents(&value))
            .unwrap_or_default()
    }

    pub fn save(self) -> Result<(), String> {
        self.save_to(&Self::path())
    }

    fn save_to(self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        glib::file_set_contents(path, self.key().as_bytes()).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_unknown_mode_is_balanced() {
        assert_eq!(Mode::from_contents(""), Mode::Balanced);
        assert_eq!(Mode::from_contents("unknown"), Mode::Balanced);
        assert_eq!(Mode::from_contents("advanced\n"), Mode::Advanced);
    }

    #[test]
    fn saves_and_replaces_preferences_in_a_private_test_directory() {
        let dir = std::env::temp_dir().join(format!("scriptures-test-mode-{}", std::process::id()));
        let path = dir.join("config/mode");
        fs::create_dir(&dir).unwrap();
        for mode in Mode::ALL {
            mode.save_to(&path).unwrap();
            assert_eq!(
                Mode::from_contents(&fs::read_to_string(&path).unwrap()),
                mode
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
