mod utils;

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use utils::conf;
use utils::files;
use utils::run::{Output, run_in_dir, run_with_env};
use utils::{empty_bin_dir, mock_bin};

// These tests share fixture directories. Run them with --test-threads=1.

#[test]
fn added_file_is_managed_by_status_and_rsync() {
    conf::init();

    let relative = ".config/fish/config.fish";
    let source = conf::create_file_in_home(relative, None);
    let original = b"original\0\xff";
    fs::write(&source, original).unwrap();
    conf::create_file_in_home(".config/fish/sibling.fish", None);

    #[cfg(unix)]
    fs::set_permissions(&source, fs::Permissions::from_mode(0o4750)).unwrap();

    let output = run_with_env(
        &["add", "-v", "config.fish"],
        source.parent().unwrap(),
        &[
            ("DEEZ_ROOT", Some(conf::CONFIGS)),
            ("PATH", Some(empty_bin_dir())),
        ],
    );
    assert_eq!(output.exit_code, 0, "{output:?}");
    let relative = Path::new(relative).components().collect::<PathBuf>();
    let relative = relative.to_str().unwrap();
    assert_eq!(output.stdout, format!("{relative}\nAdded 1 file.\n"));

    let destination = Path::new(conf::CONFIGS).join(relative);
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&destination).unwrap(), original);
    assert!(files::have_equal_permissions(&source, &destination));
    assert!(!files::file_exists_in_configs(".config/fish/sibling.fish"));

    assert_status(relative, "S");
    fs::write(&source, "changed").unwrap();
    assert_status(relative, "M");

    let output = run_in_dir(&["rsync", "--", ".config/fish/config.fish"], conf::CONFIGS);
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(files::read(&destination), "changed");
    assert_status(relative, "S");
}

#[test]
fn add_uses_the_marked_root_and_rejects_sources_inside_it() {
    conf::init();

    let marker = conf::create_file_in_home("configs/.deez", None);
    let root = marker.parent().unwrap();
    let tracked = conf::create_file_in_home("configs/.vimrc", Some("already tracked"));
    let sibling = conf::create_file_in_home("configs-old/.vimrc", Some("new"));

    let env = [("DEEZ_ROOT", Some(conf::CONFIGS))];
    let output = run_with_env(&["add", tracked.to_str().unwrap()], root, &env);
    assert_eq!(output.exit_code, 1, "{output:?}");
    assert!(
        output.stderr.contains("inside the config root"),
        "{output:?}"
    );
    assert!(!root.join("configs").exists());

    // The sibling shares a string prefix with the root, but no path component.
    let output = run_with_env(&["a", sibling.to_str().unwrap()], root, &env);
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(files::read(&root.join("configs-old/.vimrc")), "new");
    assert!(!files::dir_exists_in_configs("configs-old"));
}

#[test]
fn add_treats_the_operand_literally() {
    conf::init();

    for file in ["file[1]", "-v"] {
        conf::create_file_in_home(file, Some("literal"));
        let output = add_from_home(&["add", "--", file]);
        assert_eq!(output.exit_code, 0, "{output:?}");
        assert_eq!(output.stdout, "Added 1 file.\n");
        assert_eq!(files::read_in_configs(file), "literal");
    }
}

#[test]
fn add_rejects_existing_destinations() {
    conf::init();

    conf::create_file_in_home("existing", Some("home"));
    conf::create_file_in_configs("existing", Some("configs"));
    let output = assert_add_error("existing", "Destination already exists");
    assert!(output.stderr.contains("deez rsync"), "{output:?}");
    assert_eq!(files::read_in_configs("existing"), "configs");

    conf::create_file_in_home("directory", None);
    let directory = conf::create_dir_in_configs("directory");
    assert_add_error("directory", "Destination already exists");
    assert!(directory.is_dir());

    conf::create_file_in_home("dangling", None);
    conf::create_file_in_configs("target", None);
    let (link, target) = conf::create_symlink_in_configs("dangling", Some("target"));
    fs::remove_file(&target).unwrap();
    assert_add_error("dangling", "Destination already exists");
    assert_eq!(fs::read_link(link).unwrap(), target);
    assert!(!target.exists());
}

#[test]
fn add_rejects_home_as_root_and_invalid_sources() {
    conf::init();

    conf::create_file_in_home("file", None);
    let output = run_in_dir(&["add", "file"], conf::HOME);
    assert_eq!(output.exit_code, 1, "{output:?}");
    assert!(output.stderr.contains("Root cannot be home"), "{output:?}");

    let outside = conf::create_file_in_configs("outside", None);
    assert_add_error(outside.to_str().unwrap(), "outside home");
    assert_add_error("missing", "Could not inspect");
    conf::create_dir_in_home("directory");
    assert_add_error("directory", "Cannot add a directory");
    conf::create_symlink_in_home("link", Some("file"));
    assert_add_error("link", "Source must be a regular file");
    assert_eq!(fs::read_dir(conf::CONFIGS).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn add_rejects_symbolic_links_in_source_and_destination_parents() {
    use std::os::unix::fs::symlink;

    conf::init();

    let source = conf::create_file_in_home("real/file", None);
    let symlinked_source = Path::new(conf::HOME).join("alias");
    symlink(source.parent().unwrap(), symlinked_source).unwrap();
    assert_add_error("alias/file", "Source path traverses a symbolic link");
    // Leaving home through `..` must not hide a link back into it.
    symlink(
        source.parent().unwrap(),
        Path::new(conf::CONFIGS).join("back"),
    )
    .unwrap();
    assert_add_error(
        "../configs/back/file",
        "Source path traverses a symbolic link",
    );
    assert!(!files::dir_exists_in_configs("alias"));
    assert!(!files::dir_exists_in_configs("real"));

    let outside = conf::create_dir_in_home("outside");
    let symlinked_destination = Path::new(conf::CONFIGS).join("real");
    symlink(&outside, symlinked_destination).unwrap();
    assert_add_error("real/file", "Destination parent must be a directory");
    assert!(!outside.join("file").exists());
}

#[test]
fn add_rejects_reserved_and_ignored_paths_without_creating_parents() {
    conf::init();

    conf::create_file_in_configs(".ignore", Some("/ignored/\n"));
    conf::create_file_in_configs("existing/.ignore", Some("*.tmp\n"));

    for file in [
        "reserved/.deez",
        "reserved/.gitignore",
        "pre-rsync.sh",
        "ignored/missing/file",
        "existing/missing/file.tmp",
    ] {
        conf::create_file_in_home(file, None);
        assert_add_error(file, "Path is ignored or reserved");
    }
    assert!(!files::dir_exists_in_configs("ignored"));
    assert!(!files::dir_exists_in_configs("existing/missing"));
    assert!(!files::dir_exists_in_configs("reserved"));
    assert!(!files::file_exists_in_configs("pre-rsync.sh"));

    conf::create_file_in_home(".GIT/hooks/pre-commit", None);
    assert_add_error(".GIT/hooks/pre-commit", "Path is reserved for Git");
    assert!(!files::dir_exists_in_configs(".GIT"));
    assert!(!files::dir_exists_in_configs(".git"));
}

#[test]
fn add_pull_propagates_git_failure_before_checking_for_conflicts() {
    conf::init();

    conf::create_file_in_home("file", Some("home"));
    conf::create_file_in_configs("file", Some("configs"));
    mock_bin("git", "bin_exit_non_zero");

    let output = add_from_home(&["add", "--pull", "file"]);
    assert_eq!(output.exit_code, 42, "{output:?}");
    assert_eq!(files::read_in_configs("file"), "configs");
}

fn assert_status(path: &str, state: &str) {
    let output = run_in_dir(&["status"], conf::CONFIGS);
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(
        output.stdout.contains(&format!("  {state}  {path}\n")),
        "{output:?}"
    );
}

fn assert_add_error(file: &str, message: &str) -> Output {
    let output = add_from_home(&["add", file]);
    assert_eq!(output.exit_code, 1, "{output:?}");
    assert!(output.stderr.contains(message), "{output:?}");
    output
}

fn add_from_home(args: &[&str]) -> Output {
    run_with_env(args, conf::HOME, &[("DEEZ_ROOT", Some(conf::CONFIGS))])
}
