use std::ffi::OsStr;
use std::path::Path;

use ignore::{self, DirEntry, WalkBuilder, WalkState};

use crate::hooks;
use crate::pathspec::PathSpec;

/// Find files recursively, starting from `root` directory.
///
/// For each file found, call `f(path)`, where `path` is the path of the
/// file, relative to `root`.
///
/// For example, let there be a file `/root/foo`. Calling this function
/// passing `/root` will in turn call `f(&Path::from("foo"))` (the
/// `/root/` prefix got stripped).
///
/// This is useful for us, because it makes it easy to join the same
/// path back to `root`, or, back to `$HOME`, without additional logic.
///
/// `pathspec` filters which files reach `f`: only files matching it are
/// yielded. An empty `pathspec` matches everything. We only filter
/// files, not directories.
///
/// # Panics
///
/// This function panics if `root` is not a directory.
pub fn find_files_recursively(
    root: impl AsRef<Path>,
    pathspec: &PathSpec,
    f: impl Fn(&Path) + Sync,
) {
    let root = root.as_ref();

    // Note: We want a dir, not a file, but it's not the job of this
    // function to complain to the user.
    assert!(root.is_dir());

    walk_builder(root).build_parallel().run(|| {
        Box::new(|entry| {
            if let Ok(entry) = entry {
                // Stripping `root` makes `does_entry_match()` much
                // simpler, and returns a clean path to the caller.
                let path = strip_root(root, entry.path());

                if is_dir(&entry) {
                    return if does_dir_entry_match(path) {
                        WalkState::Continue
                    } else {
                        // For example, skip `.git/` dir.
                        WalkState::Skip
                    };
                }
                if does_file_entry_match(path) && pathspec.matches(path) {
                    f(path);
                    return WalkState::Continue;
                }
            }
            WalkState::Skip
        })
    });
}

/// Determine whether the walk would yield a file at a prospective path.
///
/// `path` is relative to `root`, without any `..` components. Existing
/// ancestors below `root` must be directories, not symbolic links.
///
/// # Panics
///
/// Panics if `path` has no file name.
pub fn would_walk_file(root: &Path, path: &Path) -> bool {
    if !path.ancestors().skip(1).all(does_dir_entry_match) || !does_file_entry_match(path) {
        return false;
    }

    let mut matcher = walk_builder(root)
        .build_matchers()
        .pop()
        .expect("one configured root");
    !matcher.matched(path, false).is_ignore()
}

fn walk_builder(root: &Path) -> WalkBuilder {
    let mut builder = WalkBuilder::new(root);
    builder.follow_links(false).hidden(false).max_depth(None);
    builder
}

fn does_dir_entry_match(path: &Path) -> bool {
    // At the root.
    path != Path::new(".git")
}

fn does_file_entry_match(path: &Path) -> bool {
    // At the root.
    let is_at_root = path.components().count() == 1;
    if is_at_root && hooks::is_hook(path) {
        return false;
    }

    // Anywhere.
    let file_name = path.file_name().expect("we don't have `..` here");

    ![".deez", ".ignore", ".gitignore"]
        .map(OsStr::new)
        .contains(&file_name)
}

#[inline]
fn strip_root<'a>(root: &Path, path: &'a Path) -> &'a Path {
    // Since `root` is the root, `path` _always_ contains `root`.
    // By subtracting `root` from `path`, we get the file path
    // relative to `root`, without including `root`:
    //
    // For `root` == `foo/configs`:
    //
    //   foo/configs/.gitignore -> .gitignore
    //   foo/configs/.config/nvim/init.lua -> .config/nvim/init.lua
    path.strip_prefix(root)
        .expect("`path` always contains `root`")
}

fn is_dir(entry: &DirEntry) -> bool {
    entry.file_type().is_some_and(|entry| entry.is_dir())
}
