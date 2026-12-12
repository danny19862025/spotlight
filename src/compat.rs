//! Small platform layer so the launcher builds on both Linux and Windows.
//!
//! On Unix everything re-exports the standard library traits, so Linux keeps
//! exactly the same behaviour. On Windows the Unix-only permission helpers
//! become no-ops (files under the user profile are already private to the
//! account), and "do not follow symbolic links" maps to opening reparse points
//! instead of their targets.

/// Flags passed to `custom_flags` when a file must be a regular, non-linked file.
#[cfg(unix)]
pub const NOFOLLOW_NONBLOCK: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK;
#[cfg(windows)]
pub const NOFOLLOW_NONBLOCK: i32 = 1;

#[cfg(unix)]
pub mod fs {
    pub use std::os::unix::fs::{
        DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink,
    };
}

#[cfg(windows)]
pub mod fs {
    use std::{fs, io, path::Path, time::UNIX_EPOCH};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    pub trait OpenOptionsExt {
        fn mode(&mut self, mode: u32) -> &mut Self;
        fn custom_flags(&mut self, flags: i32) -> &mut Self;
    }
    impl OpenOptionsExt for fs::OpenOptions {
        fn mode(&mut self, _mode: u32) -> &mut Self {
            self
        }
        fn custom_flags(&mut self, flags: i32) -> &mut Self {
            if flags != 0 {
                // Open a symbolic link itself so callers that check `is_file`
                // reject it, matching O_NOFOLLOW on Linux.
                std::os::windows::fs::OpenOptionsExt::custom_flags(
                    self,
                    FILE_FLAG_OPEN_REPARSE_POINT,
                );
            }
            self
        }
    }

    pub trait DirBuilderExt {
        fn mode(&mut self, mode: u32) -> &mut Self;
    }
    impl DirBuilderExt for fs::DirBuilder {
        fn mode(&mut self, _mode: u32) -> &mut Self {
            self
        }
    }

    pub trait PermissionsExt {
        fn from_mode(mode: u32) -> Self;
        fn mode(&self) -> u32;
    }
    impl PermissionsExt for fs::Permissions {
        fn from_mode(mode: u32) -> Self {
            // Only the read-only bit exists on Windows; keep files writable
            // for the owner exactly like the Unix modes Spotlight uses.
            let mut permissions = fs::metadata(std::env::temp_dir())
                .or_else(|_| fs::metadata("."))
                .expect("a readable temporary or working folder")
                .permissions();
            permissions.set_readonly(mode & 0o200 == 0);
            permissions
        }
        fn mode(&self) -> u32 {
            if self.readonly() { 0o555 } else { 0o755 }
        }
    }

    pub trait MetadataExt {
        #[allow(dead_code)]
        fn uid(&self) -> u32;
        fn dev(&self) -> u64;
        fn ino(&self) -> u64;
        fn mtime(&self) -> i64;
        fn mtime_nsec(&self) -> i64;
        fn nlink(&self) -> u64;
    }
    impl MetadataExt for fs::Metadata {
        fn uid(&self) -> u32 {
            0
        }
        fn dev(&self) -> u64 {
            0
        }
        fn ino(&self) -> u64 {
            0
        }
        fn mtime(&self) -> i64 {
            self.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64)
        }
        fn mtime_nsec(&self) -> i64 {
            self.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| i64::from(d.subsec_nanos()))
        }
        fn nlink(&self) -> u64 {
            1
        }
    }

    /// Symbolic links need Developer Mode on Windows, so fall back to a hard
    /// link and finally a copy.
    pub fn symlink(original: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
        let (original, link) = (original.as_ref(), link.as_ref());
        let made = if original.is_dir() {
            std::os::windows::fs::symlink_dir(original, link)
        } else {
            std::os::windows::fs::symlink_file(original, link)
        };
        made.or_else(|_| fs::hard_link(original, link))
            .or_else(|_| fs::copy(original, link).map(|_| ()))
    }
}

/// Hide the console window of helper processes on Windows.
#[cfg(windows)]
pub fn no_window(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000)
}
