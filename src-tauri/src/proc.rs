use encoding_rs::GBK;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

/// 子进程输出
pub struct CmdOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    /// 合并 stdout 与 stderr 的完整输出
    pub fn all(&self) -> String {
        let mut s = self.stdout.clone();
        if !self.stderr.is_empty() {
            if !s.is_empty() && !s.ends_with('\n') {
                s.push('\n');
            }
            s.push_str(&self.stderr);
        }
        s
    }

    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// 解码子进程输出：优先 UTF-8，失败时回退 GBK（Windows 控制台程序常见编码）
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (cow, _, _) = GBK.decode(bytes);
            cow.into_owned()
        }
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 捕获原始输出。调用方配置程序、参数、cwd 和环境；管道和进程树由此处管理。
pub(crate) async fn run_output(
    cmd: Command,
    timeout_secs: u64,
) -> Result<std::process::Output, String> {
    capture(cmd, timeout_secs, None)
        .await
        .map(|(output, _, _)| output)
}

// 即使只保留前缀也要读到 EOF；直接关闭管道会使 git/svn 遇到 broken pipe，丢失真实退出状态。
async fn drain(
    mut reader: impl tokio::io::AsyncRead + Unpin,
    limit: Option<usize>,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            return Ok((bytes, truncated));
        }
        let keep = limit.map_or(n, |l| n.min(l.saturating_sub(bytes.len())));
        bytes.extend_from_slice(&buf[..keep]);
        truncated |= keep < n;
    }
}

async fn capture(
    mut cmd: Command,
    timeout_secs: u64,
    limit: Option<usize>,
) -> Result<(std::process::Output, bool, bool), String> {
    use process_wrap::tokio::{CommandWrap, KillOnDrop};
    use std::process::{Output, Stdio};

    let program = cmd.as_std().get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut cmd = CommandWrap::from(cmd);
    cmd.wrap(KillOnDrop);
    #[cfg(windows)]
    cmd.wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW))
        .wrap(process_wrap::tokio::JobObject);
    #[cfg(unix)]
    cmd.wrap(process_wrap::tokio::ProcessGroup::leader());
    let child = cmd
        .spawn()
        .map_err(|e| format!("无法启动命令 {program}: {e}"))?;
    // Windows Job 带 kill-on-close；取消等待时也主动通知整组（包括 Unix）。
    let mut guard = GroupGuard(Some(child));
    let child = guard.0.as_mut().unwrap();

    let out = child.stdout().take().expect("piped stdout");
    let err = child.stderr().take().expect("piped stderr");
    let result = timeout(Duration::from_secs(timeout_secs), async {
        tokio::try_join!(child.wait(), drain(out, limit), drain(err, limit))
    })
    .await;
    let reason = match result {
        Ok(Ok((status, (stdout, out_cut), (stderr, err_cut)))) => {
            guard.0 = None;
            return Ok((
                Output {
                    status,
                    stdout,
                    stderr,
                },
                out_cut,
                err_cut,
            ));
        }
        Ok(Err(e)) => format!("命令执行失败: {program}: {e}"),
        Err(_) => format!("命令执行超时（{timeout_secs} 秒）: {program}"),
    };
    // 先终止整组再等待；Windows 还会确认 Job 活动进程计数为零。
    let cleanup = match child.start_kill() {
        Ok(()) => child.wait().await.map(|_| ()),
        Err(e) => Err(e),
    };
    if cleanup.is_ok() {
        guard.0 = None;
    }
    match cleanup {
        Ok(()) => Err(reason),
        Err(e) => Err(format!("{reason}；终止进程树失败: {e}")),
    }
}

fn decode_preview(bytes: &[u8], cut: bool) -> String {
    if cut {
        if let Err(e) = std::str::from_utf8(bytes) {
            if e.error_len().is_none() {
                return decode(&bytes[..e.valid_up_to()]);
            }
        }
    }
    decode(bytes)
}

pub(crate) async fn run_preview(
    program: &str,
    args: &[&str],
    cwd: &str,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<(CmdOutput, bool), String> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    let (out, out_cut, err_cut) = capture(cmd, timeout_secs, Some(max_bytes)).await?;
    Ok((
        CmdOutput {
            code: out.status.code(),
            stdout: decode_preview(&out.stdout, out_cut),
            stderr: decode_preview(&out.stderr, err_cut),
        },
        out_cut || err_cut,
    ))
}

struct GroupGuard(Option<Box<dyn process_wrap::tokio::ChildWrapper>>);
impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.start_kill();
        }
    }
}

/// 执行外部命令并等待完成，带超时保护
pub async fn run(
    program: &str,
    args: &[&str],
    cwd: &str,
    timeout_secs: u64,
) -> Result<CmdOutput, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    let out = run_output(cmd, timeout_secs).await?;
    Ok(CmdOutput {
        code: out.status.code(),
        stdout: decode(&out.stdout),
        stderr: decode(&out.stderr),
    })
}

#[cfg(test)]
#[path = "proc_tests.rs"]
mod tests;

/// 启动进程但不等待（用于打开资源管理器/编辑器等 GUI 程序，不显示子进程自身窗口）
pub fn spawn_detached(program: &str, args: &[&str], cwd: Option<&str>) -> Result<(), String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("无法启动 {}: {}", program, e))
}

/// 启动控制台程序并显示其窗口（用于打开终端）
pub fn spawn_visible(program: &str, args: &[&str], cwd: Option<&str>) -> Result<(), String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("无法启动 {}: {}", program, e))
}
