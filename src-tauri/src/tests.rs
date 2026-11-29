#[cfg(test)]
mod tests {
    use crate::vcs::{parse_conflict_blocks, resolve_blocks_in_file};
    use crate::models::BlockChoice;

    // ---------- 集成测试：对真实测试仓库验证 VCS 命令链路 ----------
    // 以下集成测试依赖本机测试仓库（git: D:\code\git\test-repo-a/b/c，
    // svn: D:\code\svn\wc-main），因此标注 #[ignore]。
    // 在本机完整构建测试仓库后用 `cargo test --lib -- --ignored` 运行。

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_status_repo_b() {
        let st = crate::vcs::git::status("D:\\code\\git\\test-repo-b").await;
        assert!(st.error.is_none(), "error: {:?}", st.error);
        assert_eq!(st.branch, "main");
        let paths: Vec<_> = st.changes.iter().map(|c| c.path.as_str()).collect();
        assert!(paths.contains(&"app.txt"), "changes: {:?}", paths);
        assert!(paths.contains(&"new-idea.txt"), "changes: {:?}", paths);
        assert_eq!(st.conflict_count, 0);
        assert!(!st.clean);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_status_repo_c_conflict() {
        let st = crate::vcs::git::status("D:\\code\\git\\test-repo-c").await;
        assert!(st.error.is_none(), "error: {:?}", st.error);
        assert_eq!(st.conflict_count, 1, "changes: {:?}", st.changes);
        let c = &st.changes[0];
        assert_eq!(c.path, "conflict.txt");
        assert!(c.conflict);
        assert_eq!(c.status, "conflict");
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_status_repo_a_clean() {
        let st = crate::vcs::git::status("D:\\code\\git\\test-repo-a").await;
        assert!(st.error.is_none(), "error: {:?}", st.error);
        assert!(st.clean);
        assert!(st.changes.is_empty());
        assert!(st.behind == 0 && st.ahead == 0);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_log_repo_a() {
        let logs = crate::vcs::git::log("D:\\code\\git\\test-repo-a", 10)
            .await
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].message, "init repo-a");
        assert_eq!(logs[0].author, "tester");
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_diff_repo_b() {
        let d = crate::vcs::git::diff("D:\\code\\git\\test-repo-b", "app.txt", false)
            .await
            .unwrap();
        assert!(d.text.contains("+line2"), "diff: {}", d.text);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_diff_untracked() {
        let d = crate::vcs::git::diff("D:\\code\\git\\test-repo-b", "new-idea.txt", true)
            .await
            .unwrap();
        assert!(d.untracked);
        assert!(d.full_content.as_deref().unwrap_or("").contains("new stuff"));
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_svn_status_conflict() {
        let exe = crate::commands::detect_svn().expect("svn.exe 未找到");
        let st = crate::vcs::svn::status("D:\\code\\svn\\wc-main", &exe).await;
        assert!(st.error.is_none(), "error: {:?}", st.error);
        assert!(st.branch.contains("r5"), "branch: {}", st.branch);
        assert_eq!(st.conflict_count, 1, "changes: {:?}", st.changes);
        assert_eq!(st.changes[0].path, "demo.txt");
        assert!(st.changes[0].conflict);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_svn_log() {
        let exe = crate::commands::detect_svn().expect("svn.exe 未找到");
        let logs = crate::vcs::svn::log("D:\\code\\svn\\wc-main", 10, &exe)
            .await
            .unwrap();
        assert!(logs.len() >= 4, "logs: {:?}", logs.iter().map(|l| &l.message).collect::<Vec<_>>());
        assert!(logs[0].hash.starts_with('r'));
        assert!(!logs[0].message.is_empty());
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_svn_diff_conflict_file() {
        let exe = crate::commands::detect_svn().expect("svn.exe 未找到");
        let d = crate::vcs::svn::diff("D:\\code\\svn\\wc-main", "demo.txt", false, &exe)
            .await
            .unwrap();
        assert!(!d.text.is_empty());
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_svn_conflict_file_parse() {
        use crate::vcs::read_conflict_file;
        let cf = read_conflict_file("D:\\code\\svn\\wc-main", "demo.txt").unwrap();
        assert_eq!(cf.blocks.len(), 1, "blocks: {:?}", cf.blocks);
        assert_eq!(cf.blocks[0].ours, vec!["LOCAL CHANGE header"]);
        assert_eq!(cf.blocks[0].theirs, vec!["REMOTE CHANGE v2 header"]);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_conflict_file_parse() {
        use crate::vcs::read_conflict_file;
        let cf = read_conflict_file("D:\\code\\git\\test-repo-c", "conflict.txt").unwrap();
        assert_eq!(cf.blocks.len(), 1, "blocks: {:?}", cf.blocks);
        assert_eq!(cf.blocks[0].ours, vec!["LOCAL CHANGE"]);
        assert_eq!(cf.blocks[0].theirs, vec!["REMOTE CHANGE"]);
    }

    #[test]
    fn test_normalize_remote_url() {
        use crate::vcs::git::normalize_remote_url;
        assert_eq!(
            normalize_remote_url("git@github.com:user/repo.git"),
            "https://github.com/user/repo"
        );
        assert_eq!(
            normalize_remote_url("https://github.com/user/repo.git"),
            "https://github.com/user/repo"
        );
        assert_eq!(
            normalize_remote_url("https://gitlab.com/group/sub/repo"),
            "https://gitlab.com/group/sub/repo"
        );
        assert_eq!(
            normalize_remote_url("file:///D:/code/git/_remote_test_a.git"),
            "file:///D:/code/git/_remote_test_a"
        );
    }

    // ---------- 冲突自动求解引擎 ----------

    #[test]
    fn test_auto_resolve_one_side_change() {
        use crate::conflict_engine::auto_resolve_file;
        // base 含 func 旧实现；ours 段（"old body"）在 base 中存在 → 本地未改 → 取传入
        let base = "line1\nfunc:\nold body\nline4\n";
        let working = "line1\n<<<<<<< HEAD\nold body\n=======\nnew body\n>>>>>>> remote\nline4\n";
        let r = auto_resolve_file("a.txt", working, Some(base));
        assert_eq!(r.total_blocks, 1);
        assert_eq!(r.resolved_blocks, 1);
        assert_eq!(r.decisions[0].choice, "theirs");
    }

    #[test]
    fn test_auto_resolve_whitespace_only() {
        use crate::conflict_engine::auto_resolve_file;
        let base = "a\nb\nc\n";
        let working = "a\n<<<<<<< HEAD\nb\n=======\n  b  \n>>>>>>> remote\nc\n";
        let r = auto_resolve_file("a.txt", working, Some(base));
        assert_eq!(r.resolved_blocks, 1);
        assert_eq!(r.decisions[0].choice, "ours");
    }

    #[test]
    fn test_auto_resolve_protected_file() {
        use crate::conflict_engine::auto_resolve_file;
        let working = "<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> r\n";
        let r = auto_resolve_file("proj.csproj", working, Some("base"));
        assert!(r.skipped);
        assert!(r.skip_reason.contains("工程文件保护"));
    }

    #[test]
    fn test_auto_resolve_no_base() {
        use crate::conflict_engine::auto_resolve_file;
        let working = "<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> r\n";
        let r = auto_resolve_file("a.txt", working, None);
        assert!(r.skipped);
        assert!(r.skip_reason.contains("无 base"));
    }

    #[test]
    fn test_auto_resolve_real_conflict_skipped() {
        use crate::conflict_engine::auto_resolve_file;
        let base = "a\nb\nc\n";
        // 双方都改了 b 且内容都不在 base 中 → 需人工
        let working = "a\n<<<<<<< HEAD\nLOCAL\n=======\nREMOTE\n>>>>>>> r\nc\n";
        let r = auto_resolve_file("a.txt", working, Some(base));
        assert_eq!(r.resolved_blocks, 0);
        assert!(r.skipped);
    }

    #[tokio::test]
    #[ignore = "依赖本机测试仓库，见上方说明"]
    async fn test_git_remote_url_repo_a() {
        let url = crate::vcs::git::remote_url("D:\\code\\git\\test-repo-a")
            .await
            .expect("remote url 失败");
        assert!(url.starts_with("file:///") || url.contains("_remote_test_a"), "url: {}", url);
    }


    #[test]
    fn test_parse_conflict_blocks_basic() {
        let content = "line1\n<<<<<<< HEAD\nours A\nours B\n=======\ntheirs A\n>>>>>>> feature\nline3\n";
        let blocks = parse_conflict_blocks(content);
        assert_eq!(blocks.len(), 1);
        let b = &blocks[0];
        assert_eq!(b.start_line, 2);
        assert_eq!(b.end_line, 7);
        assert_eq!(b.ours, vec!["ours A", "ours B"]);
        assert_eq!(b.theirs, vec!["theirs A"]);
    }

    #[test]
    fn test_parse_conflict_blocks_diff3() {
        let content = "<<<<<<< .mine\nmine\n||||||| base\nbase\n=======\nremote\n>>>>>>> .r12\n";
        let blocks = parse_conflict_blocks(content);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].ours, vec!["mine"]);
        assert_eq!(blocks[0].theirs, vec!["remote"]);
    }

    #[test]
    fn test_parse_multiple_blocks() {
        let content = "a\n<<<<<<<\n1\n=======\n2\n>>>>>>>\nb\n<<<<<<<\n3\n=======\n4\n>>>>>>>\n";
        let blocks = parse_conflict_blocks(content);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].ours, vec!["3"]);
        assert_eq!(blocks[1].theirs, vec!["4"]);
    }

    #[test]
    fn test_resolve_blocks_ours() {
        let dir = std::env::temp_dir().join(format!("codemgr_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("c.txt");
        std::fs::write(
            &f,
            "head\n<<<<<<< HEAD\nours line\n=======\ntheirs line\n>>>>>>> other\ntail\n",
        )
        .unwrap();

        resolve_blocks_in_file(
            f.to_str().unwrap(),
            &[BlockChoice {
                start_line: 2,
                choice: "theirs".into(),
            }],
        )
        .unwrap();

        let out = std::fs::read_to_string(&f).unwrap();
        assert_eq!(out, "head\ntheirs line\ntail\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_blocks_both() {
        let dir = std::env::temp_dir().join(format!("codemgr_test_both_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("c.txt");
        std::fs::write(
            &f,
            "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> x\n",
        )
        .unwrap();

        resolve_blocks_in_file(
            f.to_str().unwrap(),
            &[BlockChoice {
                start_line: 1,
                choice: "both".into(),
            }],
        )
        .unwrap();

        let out = std::fs::read_to_string(&f).unwrap();
        assert_eq!(out, "ours\ntheirs\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
