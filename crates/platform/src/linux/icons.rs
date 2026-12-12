//! Icons from the desktop's icon theme: the picture a file manager shows for a file's type.
//!
//! The chain is the freedesktop one, and nothing more: a file's name gives its type through the
//! shared MIME database's glob table (`~/.local/share/mime`, `/usr/share/mime`), the type's icon
//! is its name with `/` turned into `-` (`application/pdf` → `application-pdf`), and that name is
//! looked up in the user's icon theme, then in what the theme inherits, then in `hicolor`.
//!
//! Only PNG pictures are returned: a theme that ships a type's icon as SVG only falls through to
//! Arke's own icon, which is better than nothing and keeps the SVG renderer out of here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The PNG bytes of the icon for `name`'s type, at the closest size to `size` (pixels).
pub fn icon_png(name: &Path, size: u32) -> Option<Vec<u8>> {
    let mime = mime_of(name)?;
    png_for_mime(&mime, size)
}

/// The PNG bytes of `mime`'s icon at the closest size to `size`.
pub fn png_for_mime(mime: &str, size: u32) -> Option<Vec<u8>> {
    let icon = mime.replace('/', "-");
    for theme in themes() {
        if let Some(path) = find(&theme, &icon, size) {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
    }
    None
}

/// The MIME type of `name`, from its extension through the shared MIME database.
pub fn mime_of(name: &Path) -> Option<&'static str> {
    let extension = name.extension()?.to_str()?.to_ascii_lowercase();
    globs().get(&extension).map(String::as_str)
}

/// Extension → MIME type, read once from the shared MIME database.
fn globs() -> &'static HashMap<String, String> {
    static GLOBS: OnceLock<HashMap<String, String>> = OnceLock::new();
    GLOBS.get_or_init(|| {
        // Each type claims extensions with a weight: the heaviest claim wins, so a type that
        // strongly owns `.svg` beats one that merely tolerates it.
        let mut best: HashMap<String, (u32, String)> = HashMap::new();
        for dir in mime_dirs() {
            // `globs2` carries the weight, `globs` is the older weightless form: where the first
            // exists it answers, since the weightless file would give every claim the same weight
            // and let a weak one (`*.md` as a Sega ROM) win on order alone.
            let mut weighted = false;
            if let Ok(text) = std::fs::read_to_string(dir.join("globs2")) {
                weighted = true;
                for line in text.lines() {
                    let mut fields = line.splitn(3, ':');
                    if let (Some(weight), Some(mime), Some(glob)) =
                        (fields.next(), fields.next(), fields.next())
                        && let Ok(weight) = weight.parse::<u32>()
                    {
                        claim(&mut best, mime, glob, weight);
                    }
                }
            }
            if !weighted && let Ok(text) = std::fs::read_to_string(dir.join("globs")) {
                for line in text.lines() {
                    if let Some((mime, glob)) = line.split_once(':') {
                        claim(&mut best, mime, glob, 50);
                    }
                }
            }
        }
        best.into_iter()
            .map(|(extension, (_, mime))| (extension, mime))
            .collect()
    })
}

/// Records `glob` when it is a plain `*.extension`, keeping the heaviest claim on that extension.
fn claim(best: &mut HashMap<String, (u32, String)>, mime: &str, glob: &str, weight: u32) {
    let Some(extension) = glob.strip_prefix("*.") else {
        return;
    };
    // A pattern with another wildcard (`*.tar.*`) isn't an extension a name can be matched by.
    if extension.is_empty() || extension.contains('*') || extension.contains('/') {
        return;
    }
    let extension = extension.to_ascii_lowercase();
    // Strictly heavier: at equal weight the first claim (the database's own order) stands, not
    // the last file read.
    let heavier = best.get(&extension).is_none_or(|(seen, _)| weight > *seen);
    if heavier {
        best.insert(extension, (weight, mime.to_owned()));
    }
}

/// Where the shared MIME database lives.
fn mime_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::paths::home_dir().map(|home| home.join(".local/share")))
    {
        dirs.push(data.join("mime"));
    }
    dirs.extend(data_dirs().into_iter().map(|dir| dir.join("mime")));
    dirs
}

/// The icon theme to ask first, then what it inherits, then `hicolor`.
fn themes() -> Vec<String> {
    static THEMES: OnceLock<Vec<String>> = OnceLock::new();
    THEMES
        .get_or_init(|| {
            let mut themes = Vec::new();
            if let Some(current) = current_theme() {
                themes.push(current);
            }
            for fallback in ["Adwaita", "gnome", "hicolor"] {
                if !themes.iter().any(|theme| theme == fallback) {
                    themes.push(fallback.to_owned());
                }
            }
            themes
        })
        .clone()
}

/// The desktop's icon theme, from the settings GNOME keeps it in.
fn current_theme() -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&output.stdout)
        .trim()
        .trim_matches('\'')
        .to_owned();
    (!name.is_empty()).then_some(name)
}

/// The picture of `icon` in `theme`, closest above `size` first (a smaller one is stretched, which
/// looks worse than a larger one shrunk), as `mimetypes` holds a type's icon.
fn find(theme: &str, icon: &str, size: u32) -> Option<PathBuf> {
    // The sizes the icon themes use, smallest first; the answer is the first that fits.
    const SIZES: [u32; 12] = [16, 22, 24, 32, 48, 64, 96, 128, 256, 512, 1024, 2048];
    for dir in icon_dirs() {
        let theme_dir = dir.join(theme);
        if !theme_dir.is_dir() {
            continue;
        }
        // Larger than asked first, then the biggest smaller one.
        let mut candidates: Vec<u32> = SIZES.iter().copied().filter(|s| *s >= size).collect();
        candidates.extend(SIZES.iter().copied().filter(|s| *s < size).rev());
        for side in candidates {
            for folder in [
                format!("{side}x{side}/mimetypes"),
                format!("{side}/mimetypes"),
                // Icon themes also ship symbols at a fixed size in `scalable`.
                "scalable/mimetypes".to_owned(),
            ] {
                let path = theme_dir.join(&folder).join(format!("{icon}.png"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// Every folder an icon theme may live in.
fn icon_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = crate::paths::home_dir() {
        dirs.push(home.join(".icons"));
    }
    dirs.extend(data_dirs().into_iter().map(|dir| dir.join("icons")));
    dirs
}

/// `$XDG_DATA_DIRS`, with the specification's default.
fn data_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|dirs| std::env::split_paths(&dirs).collect::<Vec<_>>())
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_is_an_application_pdf() {
        assert_eq!(mime_of(Path::new("report.PDF")), Some("application/pdf"));
        assert_eq!(mime_of(Path::new("notes.md")), Some("text/markdown"));
        assert_eq!(mime_of(Path::new("no-extension")), None);
    }

    #[test]
    fn a_type_icon_is_its_name() {
        assert_eq!("application/pdf".replace('/', "-"), "application-pdf");
    }

    #[test]
    fn this_machine_has_a_pdf_icon() {
        // Not every machine ships an icon theme: no answer is not a failure.
        if let Some(bytes) = png_for_mime("application/pdf", 48) {
            assert_eq!(&bytes[..4], b"\x89PNG", "the icon is a PNG");
        }
    }

    #[test]
    fn a_known_extension_resolves() {
        if globs().is_empty() {
            return;
        }
        assert!(globs().contains_key("txt"));
    }
}
