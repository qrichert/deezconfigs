mod utils;

#[path = "utils/hook_macros.rs"]
mod hook_macros;

// Generate shared hook tests for this command.
hook_macros::hook_tests!(status);

use std::env;
use std::path::Path;

use utils::conf;
use utils::files;
use utils::run::{run, run_in_dir, run_with_env, run_with_input};
use utils::{empty_bin_dir, mock_bin, output_file_exists, read_output_file, remove_output_file};

// Warning: These tests MUST be run sequentially. Running them in
// parallel threads may cause conflicts with environment variables,
// as a variable may be overridden before it is used.
//
// `just test` already runs the suite with `--test-threads=1`. If we
// need parallel-safe tests later, the migration path is to allocate a
// per-test temp bin dir and thread it into process-local env setup
// instead of mutating the global env.

#[test]
fn status_regular() {
    conf::init();

    conf::create_file_in_configs("foo.txt", Some("this is foo"));
    conf::create_file_in_configs("bar/baz.txt", Some("this is bar/baz"));
    conf::create_symlink_in_configs("biz.txt", Some("bar/baz.txt"));
    conf::create_symlink_in_configs("buz.txt", Some("foo.txt"));
    conf::create_file_in_configs("boz.txt", None);

    conf::create_file_in_home("foo.txt", Some("this is foo")); // Equal.
    conf::create_file_in_home("bar/baz.txt", Some("not equal")); // Different.
    conf::create_symlink_in_home("biz.txt", Some("bar/baz.txt")); // Symlink to different.
    conf::create_symlink_in_home("buz.txt", Some("foo.txt")); // Symlink to equal.
    // conf::create_file_in_home("boz.txt", None); // Missing.

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert_eq!(
        output.stdout,
        "\
Files
  M  bar/baz.txt
  M  biz.txt@
  !  boz.txt
  S  buz.txt@
  S  foo.txt
2 in sync, 2 modified, 1 missing.
"
    );
}

#[test]
fn status_modified_lists_modified_and_missing_files() {
    conf::init();

    conf::create_file_in_configs("same.txt", Some("same"));
    conf::create_file_in_configs("changed.txt", Some("original"));
    conf::create_file_in_configs("missing.txt", None);
    conf::create_symlink_in_configs("changed-link.txt", Some("changed.txt"));
    conf::create_symlink_in_configs("same-link.txt", Some("same.txt"));

    conf::create_file_in_home("same.txt", Some("same"));
    conf::create_file_in_home("changed.txt", Some("changed"));
    conf::create_symlink_in_home("changed-link.txt", Some("changed.txt"));
    conf::create_symlink_in_home("same-link.txt", Some("same.txt"));

    let output = run(&["st", "-m", &conf::root()]);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "\
Files
  M  changed-link.txt@
  M  changed.txt
  !  missing.txt
2 in sync, 2 modified, 1 missing.
"
    );

    let long_output = run(&["status", &conf::root(), "--modified"]);
    assert_eq!(long_output.exit_code, 0);
    assert_eq!(long_output.stdout, output.stdout);
}

#[test]
fn status_modified_with_only_in_sync_files_keeps_hooks_and_counts() {
    conf::init();

    conf::create_file_in_configs("same.txt", Some("same"));
    conf::create_file_in_home("same.txt", Some("same"));
    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);

    let output = run(&["--verbose", "status", "-m", &conf::root()]);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "\
hook: pre-status.sh
Files
  No modified or missing files.
Hooks
  pre-status.sh
  post-status.sh
1 in sync, 0 modified, 0 missing.
hook: post-status.sh
Ran 2 hooks.
"
    );
}

#[test]
fn status_modified_with_no_files_keeps_empty_root_message() {
    conf::init();

    let output = run(&["status", "-m", &conf::root()]);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "Files\n  No files.\n0 in sync, 0 modified, 0 missing.\n"
    );
}

#[test]
fn status_modified_filters_within_pathspec() {
    conf::init();

    conf::create_file_in_configs("chosen/same.txt", Some("same"));
    conf::create_file_in_configs("chosen/missing.txt", None);
    conf::create_file_in_configs("other/changed.txt", Some("original"));
    conf::create_file_in_home("chosen/same.txt", Some("same"));
    conf::create_file_in_home("other/changed.txt", Some("changed"));

    let output = run(&["status", &conf::root(), "-m", "--", "chosen"]);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "Files\n  !  chosen/missing.txt\n1 in sync, 0 modified, 1 missing.\n"
    );
}

#[test]
fn status_detects_different_contents_with_same_length() {
    conf::init();

    conf::create_file_in_configs("foo.txt", Some("old"));
    conf::create_file_in_home("foo.txt", Some("new"));

    let output = run(&["status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "\
Files
  M  foo.txt
0 in sync, 1 modified, 0 missing.
"
    );
}

#[test]
fn status_detects_different_permissions() {
    conf::init();

    let config = conf::create_file_in_configs("script.sh", Some("same"));
    let home = conf::create_file_in_home("script.sh", Some("same"));
    files::make_permissions_differ(&config, &home);

    let output = run(&["status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    #[cfg(windows)]
    files::make_writable(&[&config, &home]);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "\
Files
  M  script.sh
0 in sync, 1 modified, 0 missing.
"
    );
}

#[test]
fn status_with_pathspec_only_lists_that_subtree() {
    conf::init();

    conf::create_file_in_configs("foo.txt", Some("this is foo"));
    conf::create_file_in_configs("bar/baz.txt", Some("this is bar/baz"));

    conf::create_file_in_home("foo.txt", Some("this is foo"));
    conf::create_file_in_home("bar/baz.txt", Some("this is bar/baz"));

    let output = run(&["status", &conf::root(), "--", "bar"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    // Only `bar/baz.txt` is listed and counted.
    assert_eq!(
        output.stdout,
        "\
Files
  S  bar/baz.txt
1 in sync, 0 modified, 0 missing.
"
    );
}

#[test]
fn status_with_negation_excludes_matching_files() {
    conf::init();

    conf::create_file_in_configs("foo.txt", Some("this is foo"));
    conf::create_file_in_configs("bar/baz.txt", Some("this is bar/baz"));

    conf::create_file_in_home("foo.txt", Some("this is foo"));
    conf::create_file_in_home("bar/baz.txt", Some("this is bar/baz"));

    let output = run(&["status", &conf::root(), "--", ":!foo.txt"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        "\
Files
  S  bar/baz.txt
1 in sync, 0 modified, 0 missing.
"
    );
}

#[test]
fn status_with_pathspec_matching_nothing_shows_placeholder() {
    conf::init();

    conf::create_file_in_configs("foo.txt", Some("this is foo"));
    conf::create_file_in_home("foo.txt", Some("this is foo"));

    let output = run(&["status", &conf::root(), "--", "does-not-exist"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert_eq!(
        output.stdout,
        "\
Files
  No files.
0 in sync, 0 modified, 0 missing.
"
    );
}

#[test]
fn status_with_glob_pathspecs_includes_and_excludes_matching_files() {
    conf::init();

    conf::create_file_in_configs("root.toml", Some("same"));
    conf::create_file_in_configs("nested/keep.toml", Some("same"));
    conf::create_file_in_configs("nested/skip.toml", Some("same"));
    conf::create_file_in_configs("nested/other.txt", Some("same"));

    conf::create_file_in_home("root.toml", Some("same"));
    conf::create_file_in_home("nested/keep.toml", Some("same"));
    conf::create_file_in_home("nested/skip.toml", Some("same"));
    conf::create_file_in_home("nested/other.txt", Some("same"));

    let output = run(&["status", &conf::root(), "--", "**/*.toml", ":!**/skip.*"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("root.toml"));
    assert!(output.stdout.contains("nested/keep.toml"));
    assert!(!output.stdout.contains("nested/skip.toml"));
    assert!(!output.stdout.contains("nested/other.txt"));
    assert!(output.stdout.contains("2 in sync, 0 modified, 0 missing."));
}

#[test]
fn status_with_invalid_pathspec_errors() {
    conf::init();

    let config = conf::create_file_in_configs("foo.txt", Some("this is foo"));

    let output = run(&["status", &conf::root(), "--", ".."]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 2);
    assert!(output.stderr.contains("Invalid pathspec"));
    assert!(config.is_file());
}

const INCOMING_STATUS: &str =
    "A\tadded.txt\nM\t.gitconfig\nD\tdeleted.txt\nR100\told.txt\t\"new\\tname.txt\"\n";

#[test]
fn status_incoming_prints_git_output_between_status_hooks() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_incoming");

    conf::create_file_in_configs(".gitconfig", Some("config"));
    conf::create_file_in_configs(".ignore", Some("added.txt"));
    conf::create_file_in_home(".gitconfig", Some("home"));
    conf::create_file_in_home("deleted.txt", Some("keep in home"));
    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);
    conf::create_executable_file_in_configs("pre-diff.sh", None);
    conf::create_executable_file_in_configs("post-diff.sh", None);

    let output = run(&["--verbose", "status", "--incoming", &conf::root()]);

    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    assert_eq!(
        output.stdout,
        format!("hook: pre-status.sh\n{INCOMING_STATUS}hook: post-status.sh\nRan 2 hooks.\n")
    );
    assert_eq!(files::read_in_home(".gitconfig"), "home");
    assert_eq!(files::read_in_home("deleted.txt"), "keep in home");
    assert!(!files::file_exists_in_home("added.txt"));
}

#[test]
fn status_incoming_runs_git_in_resolved_root_with_raw_pathspecs() {
    conf::init();

    remove_output_file("output_git_args");
    remove_output_file("output_git_pwd");
    mock_bin("git", "bin_git_incoming");

    let marker = conf::create_file_in_configs("subroot/.deez", None);
    let root = marker.parent().unwrap().canonicalize().unwrap();
    let cwd = conf::create_dir_in_configs("subroot/nested");

    let output = run_in_dir(
        &[
            "status",
            "-i",
            "--",
            ":(literal,top)subroot/[draft",
            ":!subroot/excluded",
        ],
        cwd,
    );

    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    assert_eq!(
        read_output_file("output_git_args"),
        "fetch\ndiff --name-status --no-color HEAD...@{u} -- :(literal,top)subroot/[draft :!subroot/excluded\n"
    );
    assert_eq!(
        read_output_file("output_git_pwd"),
        format!("{root}\n{root}\n", root = root.display())
    );
}

#[test]
fn status_incoming_alias_respects_color_setting() {
    conf::init();

    mock_bin("git", "bin_git_incoming");

    let colored_status = "\
\x1b[0;92mA\x1b[0m\tadded.txt\n\
\x1b[0;93mM\x1b[0m\t.gitconfig\n\
\x1b[0;91mD\x1b[0m\tdeleted.txt\n\
\x1b[0;93mR\x1b[0m100\told.txt\t\"new\\tname.txt\"\n";

    for (no_color, expected_status, color_arg) in [
        (None, colored_status, ""),
        (Some(""), colored_status, ""),
        (Some("1"), INCOMING_STATUS, " --no-color"),
    ] {
        remove_output_file("output_git_args");
        let output = run_with_env(
            &["st", "--incoming", &conf::root()],
            conf::root(),
            &[("NO_COLOR", no_color)],
        );

        assert_eq!(output.exit_code, 0, "{}", output.stderr);
        assert_eq!(output.stdout, expected_status);
        assert_eq!(
            read_output_file("output_git_args"),
            format!("fetch\ndiff --name-status{color_arg} HEAD...@{{u}} --\n")
        );
    }
}

#[test]
fn status_incoming_is_empty_when_git_reports_no_changes() {
    conf::init();

    remove_output_file("output_args");
    mock_bin("git", "bin_output_args_to_file");

    conf::create_file_in_configs("local-only.txt", Some("config"));
    conf::create_file_in_home("local-only.txt", Some("home"));

    let output = run(&["st", "-i", &conf::root()]);

    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    assert_eq!(output.stdout, "");
    assert_eq!(
        read_output_file("output_args").trim(),
        "diff --name-status --no-color HEAD...@{u} --"
    );
}

#[test]
fn status_incoming_propagates_fetch_failure_without_running_hooks() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_fetch_fails");

    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);

    let output = run(&["--verbose", "status", "-i", &conf::root()]);

    assert_eq!(output.exit_code, 128);
    assert_eq!(
        output.stderr,
        "fatal: unable to access 'https://example.com/': Could not resolve host\n"
    );
    assert_eq!(output.stdout, "");
    assert_eq!(read_output_file("output_git_args"), "fetch\n");
}

#[test]
fn status_incoming_propagates_diff_failure_without_running_post_hook() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_diff_fails");

    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);

    let output = run(&["--verbose", "status", "-i", &conf::root()]);

    assert_eq!(output.exit_code, 128);
    assert_eq!(
        output.stderr,
        "fatal: no upstream configured for branch 'main'\n"
    );
    assert_eq!(output.stdout, "hook: pre-status.sh\n");
    assert_eq!(
        read_output_file("output_git_args"),
        "fetch\ndiff --name-status --no-color HEAD...@{u} --\n"
    );
}

#[test]
fn status_incoming_rejects_pull() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_incoming");

    let output = run(&["status", "-i", "--pull", &conf::root()]);

    assert_eq!(output.exit_code, 2);
    assert_eq!(
        output.stderr,
        "\
fatal: '--incoming' cannot be combined with '--pull'.
`--pull` merges the incoming changes, leaving nothing to show.
"
    );
    assert!(!output_file_exists("output_git_args"));
}

#[test]
fn status_incoming_rejects_modified_before_git_or_hooks() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_incoming");

    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);

    let root = conf::root();
    for (first, second) in [
        ("--incoming", "--modified"),
        ("--modified", "--incoming"),
        ("-i", "-m"),
        ("-m", "-i"),
    ] {
        let output = run(&["--verbose", "status", first, second, &root]);

        assert_eq!(output.exit_code, 2);
        assert_eq!(
            output.stderr,
            "fatal: '--incoming' cannot be combined with '--modified'.\n"
        );
        assert_eq!(output.stdout, "");
        assert!(!output_file_exists("output_git_args"));
    }
}

#[test]
fn status_incoming_repetition_restores_modified_status() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_incoming");

    conf::create_file_in_configs("same.txt", Some("same"));
    conf::create_file_in_home("same.txt", Some("same"));
    conf::create_file_in_configs("missing.txt", None);

    let output = run(&["status", "-i", "--modified", "--incoming", &conf::root()]);

    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    assert_eq!(
        output.stdout,
        "Files\n  !  missing.txt\n1 in sync, 0 modified, 1 missing.\n"
    );
    assert!(!output_file_exists("output_git_args"));
}

#[test]
fn status_incoming_rejects_remote_root() {
    conf::init();

    remove_output_file("output_git_args");
    mock_bin("git", "bin_git_incoming");

    let output = run(&["status", "-i", "https://github.com/qrichert/configs"]);

    assert_eq!(output.exit_code, 2);
    assert_eq!(
        output.stderr,
        "fatal: '--incoming' only works with local config roots.\n"
    );
    assert!(!output_file_exists("output_git_args"));
}

#[test]
fn status_incoming_without_git_installed() {
    conf::init();

    let output = run_with_env(
        &["status", "-i", &conf::root()],
        conf::root(),
        &[("PATH", Some(empty_bin_dir()))],
    );

    assert_eq!(output.exit_code, 1);
    assert_eq!(
        output.stderr,
        "\
fatal: Could not run 'git fetch'.
Did not find the 'git' executable. Please ensure Git is properly
installed on your machine.
"
    );
}

#[test]
fn status_pull_runs_git_pull() {
    conf::init();

    remove_output_file("output_args");
    mock_bin("git", "bin_output_args_to_file");

    let output = run(&["status", "--pull", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert_eq!(read_output_file("output_args").trim(), "pull");
}

/// `status` normally accepts an unmarked root without confirmation
/// because it is read-only. With `--pull`, it asks first because
/// `git pull` can modify the root.
#[test]
fn status_pull_prompts_once_for_non_config_root() {
    conf::init();

    let root = conf::create_dir_in_configs("unmarked");
    let root = root.display().to_string();

    conf::create_file_in_configs("unmarked/foo.txt", Some("this is foo"));

    // Plain `status` does not prompt for the unmarked root.
    let output = run(&["status", &root]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(!output.stdout.contains("Proceed? (y/N) "));
    assert!(
        !output
            .stderr
            .contains("warning: `root` is not a configuration root.")
    );

    // With `--pull`, it asks exactly once before running `git pull`.
    remove_output_file("output_args");
    mock_bin("git", "bin_output_args_to_file");

    let output = run_with_input(&["status", "--pull", &root], "y\n");
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert_eq!(output.stdout.matches("Proceed? (y/N) ").count(), 1);
    assert_eq!(
        output
            .stderr
            .matches("warning: `root` is not a configuration root.")
            .count(),
        1
    );
    assert_eq!(read_output_file("output_args").trim(), "pull");
}

#[test]
fn status_pull_rejects_remote_root() {
    conf::init();

    remove_output_file("output_args");

    mock_bin("git", "bin_output_args_to_file");

    let output = run(&["status", "--pull", "https://github.com/qrichert/configs"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 2);
    assert!(
        output
            .stderr
            .contains("'--pull' only works with local config roots.")
    );
    assert!(!output_file_exists("output_args"));
}

#[test]
fn status_cleans_up_remote_clone() {
    conf::init();

    remove_output_file("output_clone_path");
    mock_bin("git", "bin_git_clone");

    let output = run(&["--verbose", "status", "git:success[sub/root]"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    let clone_path = read_output_file("output_clone_path");
    assert!(!Path::new(clone_path.trim()).exists());
}

#[test]
fn status_cleans_up_partial_clone_after_git_failure() {
    conf::init();

    remove_output_file("output_clone_path");
    mock_bin("git", "bin_git_clone");

    let output = run(&["--verbose", "status", "git:fail"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 1);

    let clone_path = read_output_file("output_clone_path");
    assert!(!Path::new(clone_path.trim()).exists());
}

#[test]
fn status_with_hooks() {
    conf::init();

    conf::create_file_in_configs("foo.txt", None);

    conf::create_executable_file_in_configs("pre-sync.sh", None);
    conf::create_executable_file_in_configs("post-sync.sh", None);
    conf::create_executable_file_in_configs("pre-rsync.sh", None);
    conf::create_executable_file_in_configs("post-rsync.sh", None);
    conf::create_executable_file_in_configs("pre-link.sh", None);
    conf::create_executable_file_in_configs("post-link.sh", None);
    conf::create_executable_file_in_configs("pre-status.sh", None);
    conf::create_executable_file_in_configs("post-status.sh", None);

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert_eq!(
        output.stdout,
        "\
hook: pre-status.sh
Files
  !  foo.txt
Hooks
  pre-sync.sh
  post-sync.sh
  pre-rsync.sh
  post-rsync.sh
  pre-link.sh
  post-link.sh
  pre-status.sh
  post-status.sh
0 in sync, 0 modified, 1 missing.
hook: post-status.sh
Ran 2 hooks.
"
    );
}

#[test]
fn status_ignores_special_files() {
    conf::init();

    // OK.
    conf::create_file_in_configs("subdir/.git/config", None);
    // NOT OK.
    conf::create_file_in_configs(".ignore", None);
    conf::create_file_in_configs("subdir/.ignore", None);
    conf::create_file_in_configs(".gitignore", None);
    conf::create_file_in_configs(".git/config", None);
    conf::create_file_in_configs("subdir/.gitignore", None);
    conf::create_file_in_configs("subdir/.deez", None);

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    // OK.
    assert!(output.stdout.contains("subdir/.git/config"));
    // NOT OK.
    assert!(!output.stdout.contains(" .ignore"));
    assert!(!output.stdout.contains("subdir/.ignore"));
    assert!(!output.stdout.contains(" .gitignore"));
    assert!(!output.stdout.contains(" .git/config"));
    assert!(!output.stdout.contains("subdir/.gitignore"));
    assert!(!output.stdout.contains("subdir/.deez"));
}

#[test]
fn status_respects_ignore_patters() {
    conf::init();

    conf::create_file_in_configs("foo/a.txt", None);
    conf::create_file_in_configs("bar/b.txt", None);
    conf::create_file_in_configs("baz/c.txt", None);

    conf::create_file_in_configs(".ignore", Some("foo/*"));
    conf::create_file_in_configs(".gitignore", Some("bar/b.txt"));

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert!(!output.stdout.contains("foo/a.txt"));
    assert!(!output.stdout.contains("bar/b.txt"));
    assert!(output.stdout.contains("baz/c.txt"));

    assert!(!output.stdout.contains(".ignore"));
    assert!(!output.stdout.contains(".gitignore"));
}

#[test]
fn status_looks_for_root_in_parents() {
    conf::init();

    let file = conf::create_file_in_configs("foo/bar/baz.txt", None);

    let output = run_in_dir(&["--verbose", "status"], file.parent().unwrap());
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert!(output.stdout.contains("foo/bar/baz.txt"));
}

/// This test is important because the implementation `skip()`s the
/// current dir (if we're looking in parents, _we know_ the current dir
/// isn't a root). This test ensures we're not skipping too far.
#[test]
fn status_looks_for_root_in_direct_parent() {
    conf::init();

    let file = conf::create_file_in_configs("foo/bar.txt", None);

    let output = run_in_dir(&["--verbose", "status"], file.parent().unwrap());
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert!(output.stdout.contains("foo/bar.txt"));
}

#[test]
fn status_uses_deez_root_variable_if_no_root_specified() {
    conf::init();

    conf::create_file_in_configs("bar.txt", None);

    unsafe {
        env::set_var("DEEZ_ROOT", conf::root());
    }

    // Run outside of any root. It should use `DEEZ_ROOT`.
    let output = run_in_dir(
        &["--verbose", "status"],
        Path::new(&conf::root()).parent().unwrap(),
    );
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    assert!(output.stdout.contains("bar.txt"));
}

#[test]
fn status_hooks_are_not_treated_as_config_files() {
    conf::init();

    conf::create_file_in_configs("foo", None);

    utils::create_all_command_hooks(None);

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);

    // Hooks appear under the `Hooks` listing, not as config files.
    utils::assert_hooks_section_listed(&output);
}

#[test]
fn status_hooks_abort_execution_if_exit_code_is_non_zero() {
    conf::init();

    conf::create_file_in_configs(".gitconfig", None);

    conf::create_executable_file_in_configs("pre-status.sh", Some(r"exit 1"));

    let output = run(&["--verbose", "status", &conf::root()]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    utils::assert_aborted_by(&output, "pre-status.sh");

    // The aborted `status` printed nothing about the configs.
    assert!(!output.stdout.contains(".gitconfig"));
}
