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

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 执行外部命令并等待完成，带超时保护
pub async fn run(
    program: &str,
    args: &[&str],
    cwd: &str,
    timeout_secs: u64,
) -> Result<CmdOutput, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    // 隔离 stdin：防止 git（gpg 签名）/ svn（凭据提示）等待交互输入而挂起
    cmd.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let fut = async {
        let out = cmd
            .output()
            .await
            .map_err(|e| format!("无法启动命令 {}: {}", program, e))?;
        Ok::<CmdOutput, String>(CmdOutput {
            code: out.status.code(),
            stdout: decode(&out.stdout),
            stderr: decode(&out.stderr),
        })
    };

    timeout(Duration::from_secs(timeout_secs), fut)
        .await
        .map_err(|_| format!("命令执行超时（{} 秒）: {}", timeout_secs, program))?
}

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
