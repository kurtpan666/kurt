//! Running external tools with a timeout, capturing their output.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Output {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration: Duration,
}

const MAX_OUTPUT: usize = 4 * 1024 * 1024;

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf.len() < MAX_OUTPUT {
                        buf.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        buf
    })
}

/// Runs `program args...` in `cwd`, killing the whole process group after
/// `timeout` (tools such as Tamarin spawn helper processes).
pub fn run_command(program: &Path, args: &[String], cwd: Option<&Path>, timeout: Duration) -> std::io::Result<Output> {
    run_command_env(program, args, cwd, timeout, &[])
}

/// [`run_command`] with extra environment variables.
pub fn run_command_env(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    env: &[(&str, &str)],
) -> std::io::Result<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let start = Instant::now();
    let mut child = cmd.spawn()?;
    let out = drain(child.stdout.take().ok_or_else(|| std::io::Error::other("no stdout"))?);
    let err = drain(child.stderr.take().ok_or_else(|| std::io::Error::other("no stderr"))?);
    let mut timed_out = false;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if start.elapsed() > timeout {
            timed_out = true;
            kill_group(child.id());
            let _ = child.kill();
            break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let stdout = String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    Ok(Output { exit_code: status.and_then(|s| s.code()), stdout, stderr, timed_out, duration: start.elapsed() })
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    // Negative pid: the process group created with process_group(0).
    let _ = Command::new("kill")
        .arg("-KILL")
        .arg("--")
        .arg(format!("-{pid}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn kill_group(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn captures_output_and_times_out() {
        let sh = Path::new("/bin/sh");
        let o = run_command(sh, &["-c".into(), "echo hi; echo err >&2; exit 3".into()], None, Duration::from_secs(5))
            .unwrap();
        assert_eq!(o.stdout.trim(), "hi");
        assert_eq!(o.stderr.trim(), "err");
        assert_eq!(o.exit_code, Some(3));
        let o = run_command(sh, &["-c".into(), "sleep 5 & sleep 5".into()], None, Duration::from_millis(200)).unwrap();
        assert!(o.timed_out);
        assert!(o.duration < Duration::from_secs(3));
    }
}
