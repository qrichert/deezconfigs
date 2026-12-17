use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{self, Path, PathBuf};

use deezconfigs::{ui, walk};

use super::common::{
    get_home_directory, resolve_and_pull_config_root,
    resolve_config_root_ensuring_is_not_home_or_parent_of_home,
};

/// Copy a single file from home into the selected config root.
pub fn add(file: &str, verbose: bool, pull_before_command: bool) -> Result<(), i32> {
    let root = if pull_before_command {
        resolve_and_pull_config_root(None)?
    } else {
        resolve_config_root_ensuring_is_not_home_or_parent_of_home(None, true)?
    };
    let home = get_home_directory()?;
    let relative = add_file(Path::new(file), &home, &root).map_err(|err| {
        eprintln!("{error}: {err}", error = ui::Color::error("error"));
        1
    })?;

    if verbose {
        println!("{}", relative.display());
    }
    println!("Added 1 file.");
    Ok(())
}

fn add_file(source: &Path, home: &Path, root: &Path) -> Result<PathBuf, String> {
    let resolved_home = canonicalize(home)?;
    let resolved_root = canonicalize(root)?;
    let metadata = source
        .symlink_metadata()
        .map_err(|err| path_error("Could not inspect", source, &err))?;
    if metadata.is_dir() {
        // TODO: Before supporting recursive add, decide whether to skip existing
        // files or fail the whole add, which ignore rules to apply (home, root,
        // or both), and how to avoid importing caches, generated files or secrets.
        return Err(format!("Cannot add a directory: '{}'.", source.display()));
    }
    if !metadata.is_file() {
        return Err(format!(
            "Source must be a regular file: '{}'.",
            source.display()
        ));
    }

    let resolved_source = canonicalize(source)?;
    let relative = resolved_source
        .strip_prefix(&resolved_home)
        .map_err(|_| format!("Source is outside home: '{}'.", source.display()))?;
    if resolved_source.starts_with(&resolved_root) {
        return Err(format!(
            "Source is inside the config root: '{}'.",
            source.display()
        ));
    }

    check_source_parents(source, home, &resolved_home)?;
    let first = relative
        .components()
        .next()
        .ok_or_else(|| format!("Home must be a directory: '{}'.", home.display()))?;
    // Reserve Git metadata even when the filesystem is case-insensitive.
    if first.as_os_str().eq_ignore_ascii_case(".git") {
        return Err(format!(
            "Path is reserved for Git: '{}'.",
            relative.display()
        ));
    }
    check_destination_parents(&resolved_root, relative)?;
    if !walk::would_walk_file(root, relative) {
        return Err(format!(
            "Path is ignored or reserved: '{}'.",
            relative.display()
        ));
    }

    copy_new_file(
        source,
        &resolved_root.join(relative),
        metadata.permissions(),
    )?;
    Ok(relative.to_path_buf())
}

fn check_source_parents(source: &Path, home: &Path, resolved_home: &Path) -> Result<(), String> {
    let absolute = path::absolute(source)
        .map_err(|err| path_error("Could not make path absolute", source, &err))?;

    // Inspect the path as given, since canonicalizing it hides any links.
    // Home itself can be a symlink, and the cwd can use its resolved name.
    for parent in absolute.ancestors().skip(1) {
        if parent == home || parent == resolved_home {
            break;
        }
        if parent.is_symlink() {
            return Err(format!(
                "Source path traverses a symbolic link: '{}'.",
                parent.display()
            ));
        }
    }
    Ok(())
}

fn check_destination_parents(root: &Path, relative: &Path) -> Result<(), String> {
    let mut ancestor = root.to_path_buf();
    let parent = relative.parent().expect("a relative file has a parent");
    for component in parent.components() {
        ancestor.push(component);
        match ancestor.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                return Err(format!(
                    "Destination parent must be a directory without symbolic links: '{}'.",
                    ancestor.display(),
                ));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) => return Err(path_error("Could not inspect", &ancestor, &err)),
        }
    }

    Ok(())
}

fn copy_new_file(
    source: &Path,
    destination: &Path,
    permissions: Permissions,
) -> Result<(), String> {
    let mut source =
        File::open(source).map_err(|err| path_error("Could not open", source, &err))?;
    let parent = destination
        .parent()
        .expect("the destination is inside the root");
    fs::create_dir_all(parent).map_err(|err| path_error("Could not create", parent, &err))?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .open(destination)
        .map_err(|err| destination_error(destination, &err))?;

    let copied = io::copy(&mut source, &mut file).and_then(|_| file.set_permissions(permissions));
    if let Err(err) = copied {
        drop(file);
        let mut message = path_error("Could not copy to", destination, &err);
        if let Err(err) = fs::remove_file(destination) {
            let cleanup = path_error("Could not remove partial file", destination, &err);
            message.push('\n');
            message.push_str(&cleanup);
        }
        return Err(message);
    }

    Ok(())
}

fn canonicalize(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|err| path_error("Could not resolve", path, &err))
}

fn destination_error(destination: &Path, err: &io::Error) -> String {
    if let Ok(metadata) = destination.symlink_metadata() {
        let mut message = format!("Destination already exists: '{}'.", destination.display());
        if metadata.is_file() {
            message.push_str(" Use a targeted 'deez rsync' to update a managed file.");
        }
        message
    } else {
        path_error("Could not create", destination, err)
    }
}

fn path_error(action: &str, path: &Path, err: &io::Error) -> String {
    format!("{action} '{}': {err}", path.display())
}
