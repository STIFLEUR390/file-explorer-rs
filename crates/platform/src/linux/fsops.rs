//! Copying, moving and removing files and whole folders, on plain `std::fs`.
//!
//! The rules Arke relies on: a copy keeps the tree (links stay links), a move on the same file
//! system is a rename and costs nothing, a move to another one is a copy then a removal, and a
//! removal takes the whole tree. Nothing here prompts or overwrites: the caller settled the
//! destination first.

use std::io::Result;
use std::path::Path;

/// Copies a file or a whole folder, returning the bytes copied.
pub fn copy_item(source: &Path, target: &Path) -> Result<u64> {
    let meta = std::fs::symlink_metadata(source)?;
    if meta.is_dir() {
        std::fs::create_dir_all(target)?;
        let mut bytes = 0;
        for item in std::fs::read_dir(source)? {
            let item = item?;
            bytes += copy_item(&item.path(), &target.join(item.file_name()))?;
        }
        return Ok(bytes);
    }
    if meta.file_type().is_symlink() {
        // The link itself, not what it points at: a copy of a link is a link.
        std::os::unix::fs::symlink(std::fs::read_link(source)?, target)?;
        return Ok(0);
    }
    std::fs::copy(source, target)
}

/// Moves a file or folder, renaming when both are on the same file system.
pub fn move_item(source: &Path, target: &Path) -> Result<u64> {
    match std::fs::rename(source, target) {
        Ok(()) => Ok(0),
        Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
            let bytes = copy_item(source, target)?;
            remove(source)?;
            Ok(bytes)
        }
        Err(err) => Err(err),
    }
}

/// Removes a file, a link, or a folder and everything in it.
pub fn remove(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_copied_with_its_tree() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        std::fs::create_dir(from.path().join("sub")).expect("mkdir");
        std::fs::write(from.path().join("sub/a.txt"), b"hello").expect("write");
        let bytes = copy_item(&from.path().join("sub"), &to.path().join("sub")).expect("copied");
        assert_eq!(bytes, 5);
        assert_eq!(
            std::fs::read(to.path().join("sub/a.txt")).expect("read"),
            b"hello"
        );
    }

    #[test]
    fn a_link_is_copied_as_a_link() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        let file = from.path().join("a.txt");
        std::fs::write(&file, b"hello").expect("write");
        std::os::unix::fs::symlink("a.txt", from.path().join("link")).expect("symlink");
        copy_item(&from.path().join("link"), &to.path().join("link")).expect("copied");
        assert!(
            std::fs::symlink_metadata(to.path().join("link"))
                .expect("metadata")
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn a_move_takes_the_original_away() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        let source = from.path().join("a.txt");
        std::fs::write(&source, b"hello").expect("write");
        move_item(&source, &to.path().join("a.txt")).expect("moved");
        assert!(!source.exists());
        assert!(to.path().join("a.txt").exists());
    }

    #[test]
    fn a_removal_takes_the_tree() {
        let folder = tempfile::tempdir().expect("a temp folder");
        std::fs::create_dir(folder.path().join("sub")).expect("mkdir");
        std::fs::write(folder.path().join("sub/a.txt"), b"x").expect("write");
        remove(&folder.path().join("sub")).expect("removed");
        assert!(!folder.path().join("sub").exists());
    }

    #[test]
    fn a_missing_item_is_an_error() {
        let folder = tempfile::tempdir().expect("a temp folder");
        assert!(remove(&folder.path().join("gone")).is_err());
    }
}
