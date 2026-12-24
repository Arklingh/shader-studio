//! Draft autosave and protection from a shader that took down the GPU driver.

use crate::i18n::Lang;
use std::fs;
use std::path::{Path, PathBuf};

pub struct Session {
    dir: PathBuf,
}

#[derive(Debug, PartialEq)]
pub struct Restored {
    pub source: String,
    pub path: Option<PathBuf>,
    /// The last session didn't end normally: the shader must not run automatically.
    pub crashed: bool,
}

impl Session {
    pub fn open_default() -> Self {
        Self::open(dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("shader-studio"))
    }

    fn open(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self { dir }
    }

    pub fn start(&self) -> Option<Restored> {
        let marker = self.dir.join("running");
        let crashed = marker.exists();
        let _ = fs::write(&marker, "");
        let source = fs::read_to_string(self.dir.join("draft.wgsl")).ok()?;
        let path = fs::read_to_string(self.dir.join("draft.path")).unwrap_or_default();
        Some(Restored { source, path: (!path.is_empty()).then(|| path.into()), crashed })
    }

    pub fn save(&self, source: &str, path: Option<&Path>) {
        let _ = write_atomic(&self.dir.join("draft.wgsl"), source);
        let _ = fs::write(self.dir.join("draft.path"), path.map_or(String::new(), |p| p.display().to_string()));
    }

    pub fn language(&self) -> Option<Lang> {
        Lang::from_code(&fs::read_to_string(self.dir.join("language")).ok()?)
    }

    pub fn save_language(&self, lang: Lang) {
        let _ = fs::write(self.dir.join("language"), lang.code());
    }

    pub fn finish(&self) {
        let _ = fs::remove_file(self.dir.join("running"));
    }
}

/// Writes through a temporary file: a failure midway won't destroy the previous contents.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_draft_and_detects_crash() {
        let dir = std::env::temp_dir().join(format!("shader-studio-session-{}", std::process::id()));
        let session = Session::open(dir.clone());
        assert_eq!(session.start(), None);
        assert_eq!(session.language(), None);
        session.save_language(Lang::Uk);
        assert_eq!(session.language(), Some(Lang::Uk));
        session.save("код", Some(Path::new("a.wgsl")));
        let restored = session.start().unwrap(); // finish() was not called
        assert!(restored.crashed && restored.source == "код" && restored.path == Some("a.wgsl".into()));
        session.finish();
        assert!(!session.start().unwrap().crashed);
        fs::remove_dir_all(dir).unwrap();
    }
}
