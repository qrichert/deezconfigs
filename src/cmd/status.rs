use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use deezconfigs::pathspec::PathSpec;
use deezconfigs::{ui, utils, walk};

use super::common::{
    GitDiffFormat, get_config_root_from_git, get_home_directory, get_hooks_for_command,
    is_git_remote_uri, resolve_and_fetch_incoming_config_root, resolve_and_pull_config_root,
    resolve_config_root_ensuring_is_not_home_or_parent_of_home, run_hooks,
    show_git_diff_against_upstream,
};

#[derive(Debug, Eq, PartialEq)]
enum State {
    InSync,
    Modified,
    Missing,
}

#[derive(Debug, Eq, PartialEq)]
struct Status {
    file: String,
    state: State,
    is_symlinked: bool,
}

impl PartialOrd for Status {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Status {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.file.cmp(&other.file)
    }
}

/// Collect synchronization statuses for config files.
///
/// 1. Collect all files in `configs`.
/// 2. Compare with files in `$HOME` to get status:
///    - In Sync (equal).
///    - Modified (not equal).
///    - Missing (not yet copied).
pub fn status(
    root: Option<&String>,
    verbose: bool,
    pull_before_command: bool,
    modified_only: bool,
    pathspec: &PathSpec,
) -> Result<(), i32> {
    let root = if pull_before_command {
        resolve_and_pull_config_root(root)?.into()
    } else if is_git_remote_uri(root) {
        get_config_root_from_git(root.expect("not empty, contains a `git:` prefix"), verbose)?
    } else {
        resolve_config_root_ensuring_is_not_home_or_parent_of_home(root, false)?.into()
    };
    let root: &Path = root.as_ref();
    let home = get_home_directory()?;
    let hooks = get_hooks_for_command(&root, &home, verbose)?;

    let mut nb_hooks_ran = 0;

    nb_hooks_ran += run_hooks(|| hooks.pre_status())?;

    // There will be high contention, but it likely won't matter much
    // given there are rarely _that_ many config files (and the syscalls
    // we issue are a bigger bottleneck anyway).
    let statuses = Arc::new(Mutex::new(Vec::with_capacity(20)));
    let nb_errors = AtomicUsize::new(0);

    walk::find_files_recursively(root, pathspec, |p| {
        debug_assert!(!p.is_dir());

        let source = root.join(p);
        let destination = home.join(p);

        let status = Status {
            file: p.to_string_lossy().to_string(),
            state: if destination.is_file() {
                match utils::are_files_equal(&source, &destination) {
                    Ok(equal) => {
                        if equal {
                            State::InSync
                        } else {
                            State::Modified
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "{error}: Could not compare '{}': {err}.",
                            source.display(),
                            error = ui::Color::error("error"),
                        );
                        return;
                    }
                }
            } else {
                State::Missing
            },
            is_symlinked: destination.is_symlink(),
        };

        match statuses.lock() {
            Ok(mut statuses) => {
                statuses.push(status);
                // Release the lock ASAP.
                drop(statuses);
            }
            Err(err) => {
                nb_errors.fetch_add(1, Ordering::Relaxed);
                eprintln!(
                    "{error}: Could not acquire lock: {err}.",
                    error = ui::Color::error("error")
                );
                #[allow(clippy::needless_return)] // Keep this one explicit.
                return;
            }
        }
    });

    let mut statuses = Arc::try_unwrap(statuses)
        .expect("processing is over, we're back to a single thread.")
        .into_inner()
        .unwrap();
    // Do not use `sort_unstable()` because the files are likely
    // _partially_ sorted, in which case stable sort is faster,
    // as per the docs.
    statuses.sort();

    print_file_statuses(&statuses, modified_only);
    print_hooks(&hooks.list());
    print_summary_line(&statuses);

    nb_hooks_ran += run_hooks(|| hooks.post_status())?;

    ui::print_hooks_summary(nb_hooks_ran);

    if nb_errors.into_inner() > 0 {
        Err(1)
    } else {
        Ok(())
    }
}

/// Fetch and show the paths changed upstream since the merge base.
pub fn status_incoming(
    root: Option<&String>,
    verbose: bool,
    pull_before_command: bool,
    modified_only: bool,
    pathspecs: &[String],
) -> Result<(), i32> {
    if modified_only {
        eprintln!(
            "{fatal}: '--incoming' cannot be combined with '--modified'.",
            fatal = ui::Color::error("fatal")
        );
        return Err(2);
    }

    let root = resolve_and_fetch_incoming_config_root(root, pull_before_command)?;

    // Only needed to build the hooks' environment.
    let home = get_home_directory()?;
    let hooks = get_hooks_for_command(&root, &home, verbose)?;

    let mut nb_hooks_ran = run_hooks(|| hooks.pre_status())?;

    show_git_diff_against_upstream(&root, false, GitDiffFormat::NameStatus, pathspecs)?;

    nb_hooks_ran += run_hooks(|| hooks.post_status())?;

    ui::print_hooks_summary(nb_hooks_ran);

    Ok(())
}

fn print_file_statuses(statuses: &[Status], modified_only: bool) {
    // The `Files` section is always printed because it's the core of
    // the command (unlinke `Hook`).
    if statuses.is_empty() {
        println!("Files\n  No files.");
        return;
    }

    let summary = statuses
        .iter()
        .filter(|s| !modified_only || s.state != State::InSync)
        .map(|s| {
            format!(
                "  {}  {}{}",
                match &s.state {
                    State::InSync => ui::Color::in_sync("S"),
                    State::Modified => ui::Color::modified("M"),
                    State::Missing => ui::Color::missing("!"),
                },
                s.file,
                if s.is_symlinked {
                    ui::Color::symlink("@")
                } else {
                    ui::Color::none("")
                },
            )
        })
        .collect::<Vec<String>>()
        .join("\n");

    if summary.is_empty() {
        println!("Files\n  No modified or missing files.");
        return;
    }

    println!("Files\n{summary}");
}

fn print_hooks(hooks: &[Cow<str>]) {
    if hooks.is_empty() {
        return;
    }
    let summary = hooks
        .iter()
        .map(|h| format!("  {h}"))
        .collect::<Vec<String>>()
        .join("\n");

    println!("Hooks\n{summary}");
}

fn print_summary_line(statuses: &[Status]) {
    let (mut nb_in_sync, mut nb_modified, mut nb_missing) = (0, 0, 0);
    for s in statuses {
        match &s.state {
            State::InSync => nb_in_sync += 1,
            State::Modified => nb_modified += 1,
            State::Missing => nb_missing += 1,
        }
    }

    println!("{nb_in_sync} in sync, {nb_modified} modified, {nb_missing} missing.");
}
