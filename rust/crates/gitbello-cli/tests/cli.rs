use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_gitbello-cli"))
}

#[test]
fn version_prints_core_version() {
    let output = cli().arg("version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(gitbello_core::VERSION));
}

#[test]
fn unknown_command_fails() {
    let output = cli().arg("no-such-command").output().unwrap();
    assert!(!output.status.success());
}

/// A fresh repository in a temp dir with a space and non-ASCII in its path.
fn temp_repo(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gitbello clï {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    gitbello_core::git::GitRunner::discover()
        .expect("git on PATH")
        .write(&dir)
        .args(["init", "--quiet", "--initial-branch=main"])
        .run()
        .expect("git init");
    dir
}

#[test]
fn status_refs_worktrees_and_op_state_work_on_a_new_repo() {
    let repo = temp_repo("cmds");
    std::fs::write(repo.join("new file.txt"), "x").unwrap();
    let run = |cmd: &str| {
        let out = cli().arg(cmd).arg(&repo).output().unwrap();
        assert!(
            out.status.success(),
            "{cmd}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let status = run("status");
    assert!(
        status.contains("On branch main (no commits yet)"),
        "{status}"
    );
    assert!(status.contains("new file.txt"), "{status}");
    assert!(run("worktrees").contains("main"));
    assert!(run("op-state").contains("operation   none"));
    assert!(run("stashes").contains("No stashes"));
    run("refs");
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn repo_commands_fail_outside_a_repository() {
    let dir = std::env::temp_dir();
    let out = cli()
        .args(["status"])
        .arg(dir.join("gitbello-definitely-missing"))
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn stack_and_stack_push_dry_run_show_a_stack_without_changing_it() {
    let repo = temp_repo("stack");
    let remote = repo.with_file_name(format!(
        "{} remote.git",
        repo.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&remote);
    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = gitbello_core::git::GitRunner::discover()
            .expect("git on PATH")
            .write(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .run()
            .unwrap_or_else(|err| panic!("git {args:?}: {err}"));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let commit = |file: &str, message: &str| {
        std::fs::write(repo.join(file), message).unwrap();
        git(&repo, &["add", "--", file]);
        git(&repo, &["commit", "--quiet", "-m", message]);
    };
    commit("base.txt", "base");
    let remote_arg = remote.to_string_lossy().replace('\\', "/");
    git(
        &repo,
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            &remote_arg,
        ],
    );
    git(&repo, &["remote", "add", "origin", &remote_arg]);
    git(&repo, &["push", "--quiet", "-u", "origin", "main"]);
    git(&repo, &["switch", "--quiet", "-c", "feat-a"]);
    commit("a.txt", "a1");
    git(&repo, &["switch", "--quiet", "-c", "feat-b"]);
    commit("b.txt", "b1");

    let run = |args: &[&str]| {
        let out = cli().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let root = repo.to_string_lossy().into_owned();
    let stack = run(&["stack", &root, "--time"]);
    assert!(stack.contains("feat-b +1"), "{stack}");
    assert!(stack.contains("to record: feat-b on feat-a"), "{stack}");
    assert!(stack.contains("2 git processes"), "{stack}");
    // Read-only without --record.
    let config = std::fs::read_to_string(repo.join(".git").join("config")).unwrap();
    assert!(!config.contains("gitbelloParent"), "{config}");

    let plan = run(&["stack-push", &root, "feat-b", "--dry-run"]);
    assert!(
        plan.contains("publish feat-a → origin/feat-a (1 commits)"),
        "{plan}"
    );
    assert!(
        plan.contains("publish feat-b → origin/feat-b (1 commits)"),
        "{plan}"
    );
    assert!(!plan.contains("pushed"), "{plan}");
    let remote_branches = git(&remote, &["branch", "--list", "--format=%(refname:short)"]);
    assert_eq!(remote_branches, "main");
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&remote);
}
