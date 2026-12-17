# deezconfigs

![Crates.io License](https://img.shields.io/crates/l/deezconfigs)
[![GitHub Tag](https://img.shields.io/github/v/tag/qrichert/deezconfigs?sort=semver&filter=*.*.*&label=release)](https://github.com/qrichert/deezconfigs/releases/latest)
[![crates.io](https://img.shields.io/crates/d/deezconfigs?logo=rust&logoColor=white&color=orange)](https://crates.io/crates/deezconfigs)
[![GitHub Actions Workflow Status](https://img.shields.io/github/actions/workflow/status/qrichert/deezconfigs/ci.yml?label=tests)](https://github.com/qrichert/deezconfigs/actions)

_Manage deez config files._

_deezconfigs_ will mirror your config files to your `$HOME` directory
(`sync`) and synchronize them back (`rsync`). Additionally, you can
choose to symlink the files instead (`link`).

Same idea as _GNU Stow_ or _chezmoi_, but fits my mental model better,
requiring less neuron activation to operate.

## Get `--help`

```
Manage deez config files.

Usage: deez [<options>] <command> [<args>] [-- <pathspec>...]

Commands:
  sync [<root>|<git>]    Update home from configs
  rsync [<root>]         Update existing configs from home
  link [<root>]          Symlink configs to home

  status [<root>|<git>]  List files and their status
    -m, --modified
    -i, --incoming
  diff [<root>|<git>]    Show what has changed
    -r, --reversed
    -i, --incoming
  add <file>             Add a file from home to configs
  clean [<root>|<git>]   Remove all configs from home

  run                    Run command inside the root

Options:
  -p, --pull             Git-pull the root first
  -v, --verbose          Show files being copied

  -h, --help             Show this message and exit
  -V, --version          Show the version and exit
```

### What does deezconfigs do?

The core of deezconfigs is to replicate the file structure of a given
directory (i.e., the config root), inside the home. The main purpose of
this is to keep all the config files in one place, making it easy to
version them.

deezconfigs is very unopinionated by default. It tries to do its job
well (syncing config files), while avoiding doing what other tools do
better. For instance, there is no automatic versioning, no embedded text
editor, and no templating. You absolutely _can_ do all of the above, but
it's not something that's forced on you. It's _your_ processes, _your_
tools. All the extensibility power lies in hooks (read further below).

### Copying vs. Linking

deezconfigs supports two configuration models: copying and linking. Both
models come with different trade-offs. For instance, linking ensures
files are always up-to-date, but on the flip-side, you can't really have
machine-specific configuration. On the other hand, copied files need to
be kept up-to-date manually by `sync`ing or `rsync`ing all changes. But,
having separate copies makes it easier to keep configuration generic in
the root, and specific in the home.

### The Config Root

As mentioned before, the config root is any directory whose structure
you want to replicate in the home directory.

deezconfigs will use the root you provide as an argument on the CLI, or
default to the current working directory.

You _should_, but are not required to, create a `.deez` file in the
root. This lets deezconfigs know that it is safe to use. If deezconfigs
doesn't find a `.deez` file, it will ask for confirmation before
modifying your file system. This is a security feature to prevent you
from accidentally messing up your home if you run `deez` from the wrong
directory.

Another advantage of creating a proper root is that it lets you run
`deez` inside sub-directories as well. Just like you can run Git
commands from anywhere in the repo, deezconfigs is smart enough to
search for a root in parent directories before warning you that the
current directory is not a root.

If you always use the same config root (common case), you can point the
`DEEZ_ROOT` environment variable to it. In this case, deezconfigs will
default to it if no root is given on the CLI, and neither the current
directory, nor its parents are a root. This lets you run `deez` from
anywhere with much less typing.

```console
# Will status `/home/deez/root` wherever you are.
$ export DEEZ_ROOT=/home/deez/root
$ deez status
```

Tip: `cd $DEEZ_ROOT` is then very handy.

### Home

This is the directory where config files are copied or symlinked to. On
Unix, this is read from the `HOME` environment variable, and on Windows
from `USERPROFILE`.

Using a different home is not natively supported by an argument, but you
can override the environment variable to achieve what you want.

```console
$ HOME=/home/other deez sync
```

It doesn't need to be a real home directory either, you can sync from
and to any directory:

```console
$ HOME=$(pwd)/skills deez sync gh:qrichert/configs[.agents/skills]
```

### Sync

Syncing in deezconfigs replicates the file structure from the config
root inside the home directory (minus ignored files).

```console
# Sync current config root.
$ deez sync

# Sync given config root, verbosely.
$ deez --verbose sync ~/configs

# Sync from remote.
$ deez sync https://github.com/qrichert/configs
```

### rSync

Reverse-syncing updates files already in the config root with their
current content from home. Use `add` for the first copy.

```console
# 1. Sync your config file to your home.
$ deez sync

# 2. Make some changes.
$ vim ~/.gitconfig

# 3. rSync the changes back into your root.
$ deez rsync
```

### Link

Linking is the same as syncing, but it creates symbolic links in the
home instead of copying files. Linking has no `rsync` equivalent because
linked files are always up-to-date.

```console
# Symlink current config root.
$ deez link
```

### Status

Status prints the list of configuration files with their respective
state of 'syncness', and also prints your hooks.

Configuration files can be:

```
S  In Sync
M  Modified
!  Missing
```

You can use the `--modified` flag to exclude files in sync from the
report. This is a great way to see what needs attention at a glance.

In addition, `--incoming` shows what your Git remote has that you don't.
It is roughly equivalent to running `git fetch` inside the config root,
followed by `git diff --name-status HEAD...<upstream>`:

```console
# See which files `git pull` would affect.
$ deez status -i
```

### Diff

Diffing prints the line-diff between your config root and your home.
This shows you exactly what has changed and where. There is no merge
feature, however, as merging is best done by your VCS.

By default, `diff` uses the home as the _before_, and the config root as
the _after_. This assumes you make changes inside the config root, and
want to see what would change in your home if you `sync`ed the updates
to it.

```console
# Compare the home (old) to the config root (new).
$ deez diff
```

If you make changes in the home directly, however, it is more natural to
use the config root as the _before_, and the home as the _after_. In
other words, you want to see what would change in your root if you
`rsync`ed the updates back.

To do this, use the `--reversed` flag:

```console
# Compare the config root (old) to the home (new).
$ deez diff -r
```

Note that a config that exists in the root but not in the home is
reported as missing, not shown as a whole new file, even though `sync`
would create it.

Finally, `--incoming` shows what your Git remote has that you don't. It
is roughly equivalent to running `git fetch` inside the config root,
followed by `git diff HEAD...<upstream>`:

```console
# See what a `git pull` would bring in.
$ deez diff -i
```

Combined with `--reversed`, it shows the opposite: what you have that
the upstream doesn't.

```console
# See what you haven't shared yet.
$ deez diff -i -r
```

Tip: `rdiff` (`rdf` for short) is an alias for `diff -r`.

### Add

`add` copies one regular file from home into the config root, preserving
its path relative to home and its permissions. It creates missing parent
directories, leaves the original in place and never stages files in Git.

```console
$ cd ~
$ export DEEZ_ROOT=~/configs
$ deez add .config/fish/config.fish

# After editing the file in home, update the copy in the root.
$ deez rsync -- .config/fish/config.fish
```

Give an absolute path or one relative to your working directory. Use
`--` before a filename starting with `-`. The path is literal. To select
the root, run inside it or set `DEEZ_ROOT`. `add` takes no root
argument.

`add` refuses to overwrite an existing file, follow symlinks, or copy
files from inside the selected root. The root's ignore rules apply.

### Clean

Cleaning is removing all the files and symlinks from the home.

```console
# 1. Link your files to your home.
$ deez link

# 2. Now remove all the links you've just created.
$ deez clean
```

### Filtering

You can narrow the set of files deezconfigs works on with pathspecs.
Pathspecs must be listed at the end of the command, after the `--`
separator.

Pathspecs either select paths for inclusion (whitelist), or exclude
paths from the set (blacklist):

```console
# Sync only fish's config.
$ deez sync -- .config/fish/

# Diff everything except `.gitconfig` (`:!` and `:^` exclude).
$ deez diff -- :!.gitconfig

# rSync everything in Neovim's config, except JSON files.
$ deez rsync -- .config/nvim ':!**/*.json'
```

Syntax: `?` matches any single character. `*` matches zero or more
characters. `**` matches zero or more directories. `{a,b}` matches
pattern `a` or pattern `b`. `[ab]` matches character `a` or character
`b`. `[!ab]` matches any character except for `a` and `b`. To escape a
metacharacter, prefix it with a `\`, or put it in a character class like
this: `[*]` (only the latter will work on Windows).

With `status --incoming` and `diff --incoming`, pathspecs are handed
straight to Git.

### Run

Sometimes, you just want to run a single command in the config root,
like a `git pull` to get the latest changes. It can be annoying to `cd`
into the root just for that, and that's where `run` shines:

```console
# Will run in `/home/deez/root` (unless already in a root).
$ export DEEZ_ROOT=/home/deez/root
$ deez run pwd
/home/deez/root
```

```console
# Run your editor inside the root.
$ deez run $EDITOR

# Start an interactive shell inside the root.
$ deez run $SHELL

# A common combination would be:
$ deez run git pull
$ deez sync
```

### Shortcuts

Each command has a shortcut:

```
sync   s     status  st
rsync  rs    diff    df
link   l     add     a
run    r     clean   c
```

### Ignore some files

By default, deezconfigs ignores all the hook files (at the root), the
`.git` directory at the root (if any), all `.ignore` and `.gitignore`
files, and all `.deez` files, wherever they are (enabling multi-root
repos).

You can extend this list by adding entries to your `.ignore` and/or
`.gitignore` files; they are both respected by deezconfigs.

If you want to both version a file in Git and have it ignored by
deezconfigs, you can either add it to a `.gitignore` and force-add it
with `git add -f`, or you can use a generic `.ignore` file instead.

### Git

Git is optional, but deezconfigs is designed to integrate nicely with
it. Beyond respecting `.gitignore` files, deezconfigs can use any Git
remote as config root with `sync`, `status`, `diff` and `clean`.

To expand on a previous example:

```console
# Sync from remote.
$ deez sync https://github.com/qrichert/configs
```

This will clone the repository to a temporary directory behind the
scenes, and update your home with its contents. This is useful in places
where you don't want to maintain a proper clone, and always just want to
get the latest version.

deezconfigs considers a Git root any root starting with either `git:`,
`ssh://`, `git@`, `https://`, or `http://`. `git:` is a special label
you can use to force a path to be considered a Git root.

In addition, `gh:` will be replaced with `git@github.com:` (e.g.,
`gh:qrichert/configs`).

Furthermore, you can specify a sub-root like this:

```console
# Sync sub-root.
$ deez sync gh:qrichert/configs[sub/directory]
```

Instead of assuming the root to be at the repository root, this allows
using a sub-directory as the root.

If you're using Git, you can also pull and run a command in one shot
with the `--pull` flag:

```console
# Run `git pull` in the config root, then sync.
$ deez sync --pull
```

This flag only works with local roots; remote roots are always freshly
cloned.

And if you only want to _see_ what a pull would bring in, without
pulling anything, use `status --incoming` or `diff --incoming`:

```console
# Fetch, then show the incoming changes.
$ deez status --incoming
$ deez diff --incoming
```

Like `--pull`, this only works with local roots.

### Hooks

deezconfigs lets you run hooks before and after commands. Hooks are
scripts or executables located at the root and whose names match the
following pattern:

```
(pre|post)-<command>[.extension]
```

Available hooks:

```
pre-sync    post-sync
pre-rsync   post-rsync
pre-link    post-link
pre-status  post-status
pre-diff    post-diff
pre-clean   post-clean
```

A common example would be...

```
post-sync.sh
```

...a shell script that gets run after every `deez sync` command.

You can have multiple hooks for the same action; they will be run in
name order (`post-sync.001.sh`, then `post-sync.002.sh`, etc.).

Hooks are executed through `sh`. It is roughly equivalent to:

```console
$ cd <root>
$ export DEEZ_...  # deez environment variables.
$ sh -c "<root>/<hook>"
```

Note that you'll likely want the scripts to start with a shebang (e.g.,
`#!/usr/bin/env python3`).

As an example, here is a script that provisions a local Git
configuration file on `sync`. The idea behind it is to keep the managed
`.gitconfig` stable (clean `deez diff`), while keeping Git's email
address machine-specific (e.g., home vs. work):

```console
$ cat post-sync.sh
#!/usr/bin/env bash

# Load machine-specific variables (like `$EMAIL`).
[[ -f ~/.deezenv ]] && . ~/.deezenv

# Assumes `.gitconfig` has `include.path` set to `~/.gitconfig.local`.
if [[ ! -e ~/.gitconfig.local ]]; then
    [[ -n $DEEZ_VERBOSE ]] && echo "Create local Git config."
    git config --file ~/.gitconfig.local user.email "${EMAIL:-you@example.com}"
fi
```

It makes use of the `DEEZ_VERBOSE` environment variable to enrich the
output of `deez` in verbose mode.

deezconfigs passes a few environment variables to hooks to make your
life easier:

- `DEEZ_ROOT` Absolute path to the config root. This is equal to `pwd`
  on Unix systems, since hooks are run in the root.
- `DEEZ_HOME` Absolute path to the home directory. This is equal to
  `$HOME` on Unix systems.
- `DEEZ_VERBOSE` Will be `true` if run in verbose mode, otherwise it
  will be unset (hint: use `[[ -n $DEEZ_VERBOSE ]]` to test for
  existence).
- `DEEZ_OS` Contains the name of the current operating system (e.g.,
  `linux`, `macos`, `windows`, etc.). The name is a re-export of Rust's
  [`std::consts::OS`].

[`std::consts::OS`]:
  https://doc.rust-lang.org/std/env/consts/constant.OS.html

### Templating

There is no built-in templating in deezconfigs, but hooks let you
implement anything from simple `sed` commands to more advanced
templating with Jinja2 in Python.

### Copy some files, and link others

Use multiple roots. You can have multiple roots (sub-directories) in one
repo. Use `sync` in one, and `link` in the other.

If you need anything more advanced than that, `deezconfigs` is likely
not the right tool for you.

## Installation

Install the `deez` command from [crates.io] with Cargo:

```shell
cargo install deezconfigs
```

Pre-built binaries for Linux and macOS are available on the [latest
GitHub release].

[Documentation] is available on docs.rs.

[crates.io]: https://crates.io/crates/deezconfigs
[latest GitHub release]:
  https://github.com/qrichert/deezconfigs/releases/latest
[Documentation]: https://docs.rs/deezconfigs
