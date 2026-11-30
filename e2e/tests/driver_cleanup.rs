//! P4.3：自启子进程在 Drop / 正常退出 / SIGTERM 后必须被回收；外部进程不被杀。
//! 不启动 Chrome 或 chromedriver。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use e2e::{OwnedChild, pid_is_alive};

fn spawn_sleep() -> OwnedChild {
    let mut command = Command::new("sleep");
    command
        .arg("60")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    OwnedChild::spawn(&mut command).expect("failed to spawn sleep")
}

fn wait_until_dead(pid: u32, limit: Duration) {
    let start = Instant::now();
    while pid_is_alive(pid) {
        assert!(
            start.elapsed() < limit,
            "pid {pid} still alive after {limit:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn pidfile_path(mode: &str) -> PathBuf {
    std::env::temp_dir().join(format!("e2e-cleanup-{}-{}.pid", mode, std::process::id()))
}

fn helper_command(mode: &str, test_name: &str, pidfile: &Path) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "--nocapture", "--test-threads=1", test_name])
        .env("E2E_CLEANUP_HELPER", mode)
        .env("E2E_CLEANUP_PIDFILE", pidfile)
        .env("RUST_TEST_THREADS", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    cmd
}

fn write_announced_pid(pid: u32) {
    let path = std::env::var("E2E_CLEANUP_PIDFILE").expect("E2E_CLEANUP_PIDFILE");
    std::fs::write(&path, format!("{pid}\n")).expect("write pidfile");
}

fn announce_owned_sleep() -> OwnedChild {
    let owned = spawn_sleep();
    write_announced_pid(owned.id());
    owned
}

fn run_helper_and_read_pid(mode: &str, test_name: &str) -> (std::process::Child, u32, PathBuf) {
    let pidfile = pidfile_path(mode);
    let _ = std::fs::remove_file(&pidfile);
    let mut child = helper_command(mode, test_name, &pidfile)
        .spawn()
        .expect("spawn helper");
    let start = Instant::now();
    let pid = loop {
        if let Ok(contents) = std::fs::read_to_string(&pidfile)
            && let Ok(pid) = contents.trim().parse::<u32>()
        {
            break pid;
        }
        if start.elapsed() > Duration::from_millis(200)
            && let Ok(Some(status)) = child.try_wait()
        {
            panic!("helper exited before writing pid: {status}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out waiting for helper pidfile {}",
            pidfile.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    (child, pid, pidfile)
}

/// Send SIGTERM to a single pid (not a name-based pkill).
fn signal_term(pid: u32) {
    let status = Command::new("kill")
        .args(["-s", "TERM", &pid.to_string()])
        .status()
        .expect("run kill -s TERM");
    assert!(status.success(), "kill -s TERM {pid} failed: {status}");
}

#[test]
fn drop_kills_spawned_child_and_leaves_external_alone() {
    if std::env::var_os("E2E_CLEANUP_HELPER").is_some() {
        return;
    }
    let mut external = Command::new("sleep")
        .arg("60")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to spawn external sleep");
    let external_pid = external.id();
    let owned = spawn_sleep();
    let owned_pid = owned.id();
    assert!(pid_is_alive(owned_pid), "spawned child should be alive");
    assert!(pid_is_alive(external_pid), "external child should be alive");
    drop(owned);
    wait_until_dead(owned_pid, Duration::from_secs(2));
    assert!(
        pid_is_alive(external_pid),
        "cleanup must not kill a process we did not start"
    );
    let _ = external.kill();
    let _ = external.wait();
}

#[test]
fn process_exit_kills_spawned_child_via_atexit() {
    match std::env::var("E2E_CLEANUP_HELPER").ok().as_deref() {
        Some("atexit") => {
            let owned = announce_owned_sleep();
            // Drop must not run; atexit should still reap the child.
            std::mem::forget(owned);
            std::process::exit(0);
        }
        Some(_) => return,
        None => {}
    }
    let (mut helper, pid, pidfile) =
        run_helper_and_read_pid("atexit", "process_exit_kills_spawned_child_via_atexit");
    let status = helper.wait().expect("wait atexit helper");
    let _ = std::fs::remove_file(pidfile);
    assert!(
        status.success(),
        "atexit helper should exit 0, got {status}"
    );
    wait_until_dead(pid, Duration::from_secs(2));
}

#[test]
fn sigterm_kills_spawned_child() {
    match std::env::var("E2E_CLEANUP_HELPER").ok().as_deref() {
        Some("sigterm") => {
            let owned = announce_owned_sleep();
            std::mem::forget(owned);
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        Some(_) => return,
        None => {}
    }
    let (mut helper, pid, pidfile) =
        run_helper_and_read_pid("sigterm", "sigterm_kills_spawned_child");
    assert!(
        pid_is_alive(pid),
        "spawned child should be alive before SIGTERM"
    );
    signal_term(helper.id());
    let _status = helper.wait().expect("wait sigterm helper");
    let _ = std::fs::remove_file(pidfile);
    wait_until_dead(pid, Duration::from_secs(2));
}
