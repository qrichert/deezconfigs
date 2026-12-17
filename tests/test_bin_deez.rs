mod utils;

use utils::run::{run, run_in_dir};
use utils::{conf, files, mock_bin, output_file_exists, read_output_file, remove_output_file};

#[test]
fn help() {
    let output = run(&["--help"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("-h, --help"));
    assert!(output.stdout.contains("-V, --version"));
    assert!(output.stdout.contains("-v, --verbose"));
    assert!(output.stdout.contains("sync [<root>|<git>]"));
    assert!(output.stdout.contains("rsync [<root>]"));
    assert!(output.stdout.contains("link [<root>]"));
    assert!(output.stdout.contains("-r, --reversed"));
    assert!(output.stdout.contains("-i, --incoming"));
    assert!(output.stdout.contains("-m, --modified"));
    let (_, status_and_following) = output.stdout.split_once("  status [<root>|<git>]").unwrap();
    let (status_help, diff_and_following) = status_and_following
        .split_once("\n  diff [<root>|<git>]")
        .unwrap();
    assert!(status_help.contains("-i, --incoming"));
    let (before_clean, _) = diff_and_following
        .split_once("\n  clean [<root>|<git>]")
        .unwrap();
    assert!(before_clean.contains("\n  add <file>"));
    assert!(
        output
            .stdout
            .contains("# See which files `git pull` would affect.\n      $ deez status -i\n")
    );
    assert!(output.stdout.contains("[-- <pathspec>...]"));
    assert!(output.stdout.contains("Filtering:"));
    // Pin the direction of `diff`, not just the flag's existence. Both
    // comments exist either way; only their pairing with the example
    // command tells the two directions apart. The trailing newline
    // matters: `$ deez diff` is a prefix of `$ deez diff -r`.
    assert!(
        output
            .stdout
            .contains("# Compare the home (old) to the config root (new).\n      $ deez diff\n")
    );
    assert!(
        output
            .stdout
            .contains("# Compare the config root (old) to the home (new).\n      $ deez diff -r\n")
    );
    assert!(
        output
            .stdout
            .contains("`rdiff` (`rdf` for short) is an alias for `diff -r`.")
    );
    let (_, after_diff) = output.stdout.split_once("\nDiff:\n").unwrap();
    let (before_clean, _) = after_diff.split_once("\nClean:\n").unwrap();
    assert!(before_clean.contains("\nAdd:\n"));
    assert!(before_clean.contains("$ deez add .config/fish/config.fish"));
    assert!(before_clean.contains("$ deez rsync -- .config/fish/config.fish"));
    assert!(output.stdout.contains(
        "\
  Available hooks:

      pre-sync    post-sync
      pre-rsync   post-rsync
      pre-link    post-link
      pre-status  post-status
      pre-diff    post-diff
      pre-clean   post-clean"
    ));
}

#[test]
fn no_args_shows_help() {
    let output = run(&[]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("-h, --help"));
    assert!(!output.stdout.contains("rdiff"));
}

#[test]
fn version() {
    let output = run(&["--version"]);

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains(env!("CARGO_PKG_VERSION")));

    let output = run(&["-V"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn bad_argument() {
    let output = run(&["--bad-argument"]);
    dbg!(&output.stdout);
    dbg!(&output.stderr);

    assert_eq!(output.exit_code, 2);
    assert!(output.stderr.contains("'--bad-argument'"));
}

/// Commands that replicate the root into the home.
const MIRRORING_COMMANDS: [&str; 6] = ["sync", "rsync", "link", "status", "diff", "clean"];
const HOME_OR_PARENT: &str = "fatal: Root cannot be home or one of its parents:";

#[test]
fn mirroring_commands_refuse_home_or_parent_as_root() {
    conf::init();
    conf::create_file_in_home("file", Some("keep me"));
    let home_parent = env!("CARGO_TARGET_TMPDIR");

    for command in MIRRORING_COMMANDS {
        // Implicit cwd fallback (no `.deez` or `$DEEZ_ROOT`), relative,
        // the home itself, and a parent of it.
        for args in [
            vec![command],
            vec![command, "."],
            vec![command, conf::HOME],
            vec![command, home_parent],
        ] {
            let output = run_in_dir(&args, conf::HOME);
            dbg!(&args, &output.stdout, &output.stderr);

            assert_eq!(output.exit_code, 1);
            assert!(output.stderr.contains(HOME_OR_PARENT));
            assert!(!output.stdout.contains("Proceed?"));
        }
    }

    assert_eq!(files::read_in_home("file"), "keep me");
}

#[test]
fn marked_home_is_still_refused() {
    conf::init();
    conf::create_file_in_home(".deez", None);

    for command in MIRRORING_COMMANDS {
        let output = run_in_dir(&[command], conf::HOME);
        dbg!(command, &output.stdout, &output.stderr);

        assert_eq!(output.exit_code, 1);
        assert!(output.stderr.contains(HOME_OR_PARENT));
    }
}

#[test]
fn pull_refuses_home_or_parent_before_pulling() {
    conf::init();
    mock_bin("git", "bin_output_args_to_file");

    for command in MIRRORING_COMMANDS {
        remove_output_file("output_args");

        let output = run_in_dir(&[command, "--pull"], conf::HOME);
        dbg!(command, &output.stdout, &output.stderr);

        assert_eq!(output.exit_code, 1);
        assert!(output.stderr.contains(HOME_OR_PARENT));
        assert!(!output_file_exists("output_args"));
    }
}

#[test]
fn diff_incoming_accepts_home_as_root() {
    conf::init();
    mock_bin("git", "bin_output_args_to_file");
    remove_output_file("output_args");

    let output = run_in_dir(&["diff", "--incoming"], conf::HOME);
    dbg!(&output.stdout, &output.stderr);

    assert_eq!(output.exit_code, 0);
    assert!(!output.stderr.contains(HOME_OR_PARENT));
    assert!(read_output_file("output_args").starts_with("diff"));
}
