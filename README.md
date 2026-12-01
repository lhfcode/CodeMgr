# CodeMgr 代码项目管理工具

统一管理本机多个 git / svn 项目的桌面工具：一屏查看所有项目状态、批量更新、快速提交、内置冲突处理，不用再逐个打开文件夹找菜单。

基于 **Tauri 2 + Rust + Vue 3 + Naive UI**，安装包约 10MB，常驻系统托盘。

## 功能

- **项目列表**：手动添加单个仓库，或按目录递归批量扫描发现 git / svn 仓库；支持分组与名称/路径搜索
- **状态总览**：并行扫描所有项目（分支、变更数、冲突数、领先/落后），徽标一眼看清；支持定时自动刷新
- **更新/拉取**：单项目 pull / svn update；批量模式勾选多个项目一键更新，逐项汇报结果
- **变更与提交**：文件级变更列表（含未跟踪）、单文件 diff 高亮视图、勾选文件填写信息提交（git 可选推送，svn 自动处理未版本控制文件）
- **冲突处理**：识别冲突文件，解析 git / svn（含 diff3 格式）冲突标记，逐块选择保留本地/传入/两者后写回并标记解决；提供「双栏对比」视图（左本地 / 右传入，类似 Beyond Compare，按冲突块一键选择保留侧）；自动解决只处理安全块，剩余块保留冲突标记待人工处理；也支持跳转 VS Code 手动编辑
- **提交历史**：git log / svn log 最近记录
- **快捷打开**：资源管理器 / VS Code / 终端 一键打开项目目录
- **托盘常驻**：关闭窗口隐藏到托盘，托盘菜单可恢复或退出

## 开发

```bash
pnpm install        # 安装前端依赖
pnpm tauri dev      # 开发运行（需要 Rust MSVC 工具链）
pnpm tauri build    # 打包 NSIS 安装包
```

Rust 端测试分两层：

```bash
cd src-tauri
cargo test --lib                 # 纯函数测试（冲突解析、URL 规范化等），默认运行
cargo test --lib -- --ignored    # 集成测试，依赖本机测试仓库（见 src/tests.rs 头部说明）
```

## 配置与数据存储

- **标准版**（NSIS 安装包）：数据存于 `%APPDATA%\com.lhfly.codemgr\`（`projects.json` / `settings.json`）
- **便携版**（zip，解压即用）：exe 同目录带 `portable` 标志文件，数据保存在 `exe目录\data\`，随程序移动，不写入系统目录；删除 `portable` 文件即切回标准模式
- 设置页可查看当前数据目录与模式
- 检查更新：设置页可手动检查新版本（对比 GitHub Releases），也可开启启动时自动检查

- `svn.exe` 不在 PATH 时，可在设置页手动指定（TortoiseSVN 安装含命令行组件的默认路径为 `C:\Program Files\TortoiseSVN\bin\svn.exe`）
- VS Code 路径同理，留空则自动探测

## 打包发布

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
