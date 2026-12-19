# CodeMgr 代码项目管理工具

统一管理本机多个 git / svn 项目的桌面工具：一屏查看所有项目状态、批量更新、快速提交、内置冲突处理，不用再逐个打开文件夹找菜单。

基于 **Tauri 2 + Rust + Vue 3 + Naive UI**，安装包约 10MB，常驻系统托盘。

## 功能

- **项目列表**：手动添加单个仓库，或按目录递归批量扫描发现 git / svn 仓库；支持分组与名称/路径搜索。批量模式的全选、半选、计数和更新目标仅针对当前搜索结果；隐藏的勾选在清除搜索后恢复 拖入多个路径时一次识别仓库根、按 Windows 路径去重，并一次保存全部新增项目；全是重复项时不写盘。扫描结果和勾选不会带到下次打开的弹窗。
- **状态总览**：并行扫描所有项目（分支、变更数、冲突数、领先/落后），徽标一眼看清；支持定时自动刷新。登记项目通过进程内索引校验，不会为每个仓库重复读取清单；应用外编辑清单后需重新加载或重启。SVN 状态刷新用一次 `svn info --xml` 同时取得工作版本和 URL。冲突文件的读取、解析及写回使用阻塞线程池，以免拖住其他异步请求
- **更新/拉取**：单项目 pull / svn update；批量模式勾选多个项目一键更新，逐项汇报结果。同一工作副本在更新中时拒绝重复发起，不排队；不同工作副本可同时更新。定时刷新或拉取会等本轮结束，再计算下一轮间隔
- **变更与提交**：文件级变更列表（含未跟踪）、单文件 diff 高亮视图（预览正文上限 256 KiB、最多 2,000 行；过长单行会折短并提示，不修改原文件）、勾选文件填写信息提交（Git 可选推送，SVN 自动处理未版本控制文件）。Git 有未解决冲突或未勾选的已暂存文件时拒绝提交，不自动清空暂存区。若仓库启用了可能修改待提交内容的提交钩子，请使用 Git 客户端完成提交（不会禁用钩子）。撤销只针对本会话在原仓库、原分支创建且未尝试推送的提交；若 HEAD 已变化、提交已有远程跟踪记录，或处于合并/变基等状态，会拒绝撤销。首次提交和合并提交不支持此快捷撤销
- **冲突处理**：识别冲突文件，解析 git / svn（含 diff3 格式）冲突标记，逐块选择保留本地/传入/两者后写回并标记解决；提供「双栏对比」视图（左本地 / 右传入，类似 Beyond Compare，按冲突块一键选择保留侧）；保存时校验打开预览时的文件快照，冲突标记不完整或文件已变化则拒绝写回；自动解决仅接受两侧内容完全相同，或一侧与本块 diff3 祖先完全相同的非空块。删除与修改冲突、仅缩进不同等情况留给人工；部分解决不标记整个文件；也支持跳转 VS Code 手动编辑
- **提交历史**：git log / svn log 最近记录
- **快捷打开**：资源管理器 / VS Code / 终端 一键打开项目目录；仓库主页和更新链接仅使用 HTTP/HTTPS，在 Windows 上通过系统默认浏览器打开。仓库主页不显示内嵌账号、密码或查询参数，本地仓库请用“目录”打开。
- **托盘常驻**：关闭窗口隐藏到托盘，托盘菜单可恢复或退出

### 文本冲突：选择与恢复

- 双栏按对齐行分页，每页最多 120 行；可按冲突编号跳转。跨页选择仍作用于整块，分页不截断文件内容。
- 打开文件时没有默认选中的一侧。逐块选择，或显式点“全部保留本地／传入”；所有块都有选择后才可以写入。 仅当前文件没有双栏数据时会临时显示逐块视图，不改下次打开的偏好；“用 VS Code 手动编辑”定位到第一处文本冲突，逐块视图还可以点击行号定位到指定块。
- 若工作文件已写入，但 Git 暂存或 SVN 标记失败，请先排除报错原因（例如等待另一项 Git 操作结束），再点“仅重试标记”。重试不会重新写工作文件。自动解决报告会把这类文件列为“已写入，待标记”。
- 重试仅对本次应用运行中记录的原仓库、原文件、原写入内容有效。文件又被编辑、冲突已消失、凭据失效或应用已重启时，请刷新状态并用 Git/SVN 工具核对，不要重新覆盖文件。

## 开发

```bash
pnpm install        # 安装前端依赖
pnpm tauri dev      # 开发运行（需要 Rust MSVC 工具链）
pnpm tauri build    # 打包 NSIS 安装包
```

页面交互回归（无需启动桌面程序）：`node --test scripts/test-*.mjs`。

Rust 端测试：

```bash
cd src-tauri
cargo test --lib                 # 单元测试及独立临时 Git 工作区测试（需要 git）
cargo test --lib test_repo_c_copy -- --ignored  # 设置 CODEMGR_CONFLICT_FIXTURE 为 test-repo-c 路径；只操作副本
cargo test --lib svn_text_resolution_marks_only_selected_path -- --ignored  # 需 svn、svnadmin，使用临时库
```

### 桌面 WebView 的内容安全策略

生产窗口只加载随应用提供的脚本；网络连接限于同源、Tauri IPC 和本项目的 GitHub Releases 最新版本查询。Windows 的 IPC 桥使用 `http://ipc.localhost`，不是普通远端站点。Naive UI 运行时生成样式，因此仅样式元素和样式属性允许内联，脚本不允许内联或 eval。下载页交由系统浏览器打开，不扩大 WebView 网络权限。

Vite 开发响应复用生产策略，单独允许当前开发主机的 HMR WebSocket；该例外不会进入生产配置。可用 `node --test scripts/test-csp-config.mjs scripts/test-csp-browser.mjs` 验证策略及浏览器行为；浏览器用例未安装 Chrome/Edge 时会明确跳过。

## 配置与数据存储

- **标准版**（NSIS 安装包）：数据存于 `%APPDATA%\com.lhfly.codemgr\`（`projects.json` / `settings.json`）
- **便携版**（zip，解压即用）：exe 同目录带 `portable` 标志文件，数据保存在 `exe目录\data\`，随程序移动，不写入系统目录；删除 `portable` 文件并重启后切回标准模式
- 数据目录和模式由本次启动一起确定；启动时会实际检查目录能否写入。更新时间和最近 100 条更新日志通过临时文件原子替换，损坏或只读时保留原件并报告原因。仓库更新成功但辅助记录写入失败时，不会把更新误报为失败。
- 设置页可查看当前数据目录与模式。项目清单或设置无法读取时，启动页会显示具体路径和原因并暂停项目操作；请先备份原件，修复 JSON 或访问权限后点“重新读取”。仅文件缺失时使用默认值；保存失败不会把未保存的更改显示成成功。
- Git/SVN 命令超时时会尝试终止并等待其进程树退出。超时不等于回滚：已写入的工作区改动、已创建的提交或已到达远端的推送不会被撤回；请先刷新状态，再决定是否重试。
- 检查更新：设置页手动检查 GitHub Releases 的网络请求最多等待 8 秒（含响应体），超时后可重试；启动时自动检查失败保持静默。发布标签有无 `v` 前缀都只显示一个 `v`，无法识别的版本号不会被当成“已是最新”。

- `svn.exe` 不在 PATH 时，可在设置页手动指定（TortoiseSVN 安装含命令行组件的默认路径为 `C:\Program Files\TortoiseSVN\bin\svn.exe`）
- VS Code 路径同理。自动探测结果（包括未找到）会在当前进程内缓存；安装或移动工具后可在设置中点击“重新探测工具路径”，不会覆盖手动填写的路径。

## 打包发布

`pnpm run check:versions` 可单独核对前端、Rust 与 Tauri 三处版本，不会构建或打包。若已有 release EXE，可用 `powershell -File scripts/build-portable.ps1 -DryRun` 验证便携版暂存内容，不生成 ZIP。

```bash
pnpm tauri build                        # 标准版 NSIS 安装包
powershell -File scripts/build-portable.ps1   # 便携版 zip（依赖上一步的 release exe）
```

## 结构

```
src/                  前端（Vue 3）
  api.ts              Tauri command 调用封装与类型
  stores/             Pinia（projects / settings）
  components/         MainWindow、ProjectSidebar、DiffViewer、ConflictViewer、各对话框与 Tab
src-tauri/            后端（Rust）
  src/commands.rs     Tauri commands
  src/vcs/            git.rs / svn.rs（CLI 子进程封装）+ 冲突标记解析
  src/scan.rs         仓库递归扫描
  src/store.rs        JSON 存储
```
