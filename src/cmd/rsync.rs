use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use deezconfigs::pathspec::PathSpec;
use deezconfigs::{ui, utils, walk};

use super::common::{
    get_home_directory, get_hooks_for_command, resolve_and_pull_config_root,
    resolve_config_root_ensuring_is_not_home_or_parent_of_home, run_hooks,
};

/// Sync config from home back into root.
///
/// 1. Collect all files in `configs`.
/// 2. Find matching files in `$HOME`.
/// 3. Replace files in `configs` with files in `$HOME`.
pub fn rsync(
    root: Option<&String>,
    verbose: bool,
    pull_before_command: bool,
    pathspec: &PathSpec,
) -> Result<(), i32> {
    let root = if pull_before_command {
        resolve_and_pull_config_root(root)?
    } else {
        resolve_config_root_ensuring_is_not_home_or_parent_of_home(root, true)?
    };
    let home = get_home_directory()?;
    let hooks = get_hooks_for_command(&root, &home, verbose)?;

    let mut nb_hooks_ran = 0;

    nb_hooks_ran += run_hooks(|| hooks.pre_rsync())?;

    // There will be high contention, but it likely won't matter much
    // given there are rarely _that_ many config files (and the syscalls
    // we issue are a bigger bottleneck anyway).
    let files = Arc::new(Mutex::new(Vec::with_capacity(20)));
    let nb_files_rsynced = AtomicUsize::new(0);
    let nb_files_updated = AtomicUsize::new(0);
    let nb_errors = AtomicUsize::new(0);

    walk::find_files_recursively(&root, pathspec, |p| {
        debug_assert!(!p.is_dir());

        let report_file = |status: &str| {
            if verbose {
                let file_with_status = format!("{status} {file}", file = p.to_string_lossy());
                if let Ok(mut files) = files.lock() {
                    files.push(file_with_status);
                    // Release the lock ASAP.
                    drop(files);
                } else {
                    // It's so unlikely we don't acquire the lock that we
                    // just silently fall back to printing directly.
                    println!("{file_with_status}");
                }
            }
        };

        // Despite `rsync` working in reverse, we keep the same
        // terminology as everywhere else for consistency.
        let source = root.join(p);
        let destination = home.join(p);

        // Note: Here won't don't worry about `source` being a directory
        // because it can't be. If it was, `find_files_recursively()`
        // would not yield it.

        let is_file_updated;

        if destination.is_symlink()
            && match does_symlink_point_to_file(&home, &destination, &source) {
                Ok(points_to_source) => points_to_source,
                Err(err) => {
                    nb_errors.fetch_add(1, Ordering::Relaxed);
                    eprintln!("{err}");
                    report_file(ui::Color::error("E").as_ref());
                    return;
                }
            }
        {
            // No-op: The config file is `link`ed, and so is up-to-date.
            //
            // If a symlink in home links to a file in configs, copying
            // it back to configs (i.e, `cp B A` where `B@ -> A`) would
            // (likely) truncate the file. This behaviour is documented
            // in `std::fs::copy()` (Rust 1.86) and observed at least on
            // macOS. This is a no-op for us since a symlink is always
            // up-to-date.
            is_file_updated = false;
        } else if destination.is_file() {
            is_file_updated = do_source_and_destination_differ(&source, &destination);

            // Follows symlinks.
            // `fs::copy()` follows symlinks. It will create files with
            // the contents of the symlink's target; it will not create
            // a link.
            if let Err(err) = utils::copy_file(&destination, &source) {
                nb_errors.fetch_add(1, Ordering::Relaxed);
                eprintln!(
                    "{error}: Could not copy '{}' from home: {err}",
                    p.display(),
                    error = ui::Color::error("error"),
                );
                report_file(ui::Color::error("E").as_ref());
                return;
            }

            if is_file_updated {
                nb_files_updated.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            is_file_updated = false;
        }

        if verbose {
            let status = if is_file_updated {
                ui::Color::modified("M")
            } else {
                ui::Color::in_sync("S")
            };
            report_file(status.as_ref());
        }

        nb_files_rsynced.fetch_add(1, Ordering::Relaxed);
    });

    let mut files = Arc::try_unwrap(files)
        .expect("processing is over, we're back to a single thread.")
        .into_inner()
        .unwrap();
    // Do not use `sort_unstable()` because the files are likely
    // _partially_ sorted, in which case stable sort is faster,
    // as per the docs.
    files.sort();

    ui::print_files(&files);

    nb_hooks_ran += run_hooks(|| hooks.post_rsync())?;

    let nb_files_rsynced = nb_files_rsynced.into_inner();
    let nb_files_updated = nb_files_updated.into_inner();
    let nb_errors = nb_errors.into_inner();

    ui::print_summary(
        ui::Action::RSync,
        &root,
        nb_files_rsynced,
        Some(nb_files_updated),
        nb_errors,
        nb_hooks_ran,
        verbose,
    );

    if nb_errors > 0 { Err(1) } else { Ok(()) }
}

/// Determine if symlink in home points to file in Configs.
///
/// I.e., check if a config file is `link`ed, and not `sync`ed.
fn does_symlink_point_to_file(home: &Path, symlink: &Path, file: &Path) -> Result<bool, String> {
    let symlink_target = match fs::read_link(symlink) {
        Ok(target) => {
            if target.is_relative() {
                // If the symlink contains a _relative_ path to the
                // target, we make it "canonicalizable" by making it
                // absolute. Since the link lives in home, we know the
                // path it contains is relative to home.
                home.join(target)
            } else {
                target
            }
        }
        Err(err) => {
            return Err(format!(
                "{error}: Symbolic link is broken '{}': {err}",
                symlink.display(),
                error = ui::Color::error("error"),
            ));
        }
    };

    let symlink_target = match symlink_target.canonicalize() {
        Ok(target) => target,
        Err(err) => {
            return Err(format!(
                "{error}: Could not canonicalize symlink target '{}': {err}",
                symlink_target.display(),
                error = ui::Color::error("error"),
            ));
        }
    };
    let file = match file.canonicalize() {
        Ok(file) => file,
        Err(err) => {
            return Err(format!(
                "{error}: Could not canonicalize config file '{}': {err}",
                file.display(),
                error = ui::Color::error("error"),
            ));
        }
    };

    Ok(symlink_target == file)
}

fn do_source_and_destination_differ(source: &Path, destination: &Path) -> bool {
    if !destination.is_file() {
        return true;
    }

    match utils::are_files_equal(source, destination) {
        Ok(equal) => !equal,
        // If can't compare, assume changed.
        Err(_) => true,
    }
}
