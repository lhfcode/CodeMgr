#[cfg(test)]
#[path = "mark_contract_tests.rs"]
mod mark_contract_tests;

#[cfg(test)]
mod tests {
    use crate::vcs::{build_compare, parse_conflict_blocks, resolve_blocks_in_file_with_path};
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

    #[test]
    fn test_malformed_tail_rejected_without_truncation() {
        let f = std::env::temp_dir().join(format!("codemgr_tail_{}.txt", std::process::id()));
        let good = "<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> remote\n";
        for bad in ["<<<<<<< open\nimportant tail", "=======\n", ">>>>>>> stray", "||||||| stray",
                    "<<<<<<< a\n<<<<<<< b\n=======\ny\n>>>>>>> r\n",
                    "<<<<<<< a\nx\n=======\ny\n=======\n>>>>>>> r\n"] {
            let content = format!("{good}{bad}");
            std::fs::write(&f, &content).unwrap();
            let r = resolve_blocks_in_file_with_path(&f, &[BlockChoice {start_line: 1, choice: "ours".into()}], &content);
            assert!(r.is_err(), "accepted malformed tail: {bad:?}");
            assert_eq!(std::fs::read_to_string(&f).unwrap(), content);
        }
        std::fs::remove_file(&f).unwrap();
    }

    // ---------- 冲突自动求解引擎 ----------

    #[test]
    fn test_auto_uses_only_current_block_exact_bytes() {
        use crate::conflict_engine::plan_auto_resolution;
        for (ours, base, theirs, chosen) in [
            ("old\n", Some("old\n"), "new\n", Some("new\n")),
            ("mine\n", Some("old\n"), "old\n", Some("mine\n")),
            ("exact\r\n", None, "exact\r\n", Some("exact\r\n")),
            ("elsewhere\n", None, "different\n", None),
            ("elsewhere\n", Some("not here\n"), "different\n", None),
            ("old\n", Some("old\r\n"), "new\n", None),
            ("code\n", Some("code\n"), "  code\n", None),
            ("", Some(""), "inserted\n", None),
            ("deleted\n", Some("deleted\n"), "", None),
            ("", None, "", None),
        ] {
            let ancestor = base.map(|b| format!("||||||| base\n{b}")).unwrap_or_default();
            let content = format!("elsewhere\n<<<<<<< h\n{ours}{ancestor}=======\n{theirs}>>>>>>> r\nend");
            let (r, out) = plan_auto_resolution("notes.txt", &content);
            assert_eq!(r.resolved_blocks, u32::from(chosen.is_some()), "{content:?}");
            assert_eq!(out, chosen.map(|c| format!("elsewhere\n{c}end")));
        }
    }

    #[test]
    fn test_auto_resolve_protected_file() {
        let (r, out) = crate::conflict_engine::plan_auto_resolution("proj.csproj", "<<<<<<< H\nx\n=======\nx\n>>>>>>> r\n");
        assert!(r.skipped && r.skip_reason.contains("工程文件保护") && out.is_none());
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

    // ---------- 冲突双栏对比 ----------

    #[test]
    fn test_build_compare_single_block() {
        let content = "a\n<<<<<<< HEAD\nours1\nours2\n=======\ntheirs1\n>>>>>>> feature\nb\n";
        let c = build_compare(content);
        assert_eq!(c.local, vec!["a", "ours1", "ours2", "b"]);
        assert_eq!(c.remote, vec!["a", "theirs1", "b"]);
        // 冲突块按两侧行数较大者对齐：ours 2 行 vs theirs 1 行 → 2 行
        assert_eq!(c.rows.len(), 4);
        assert_eq!(
            (c.rows[0].local, c.rows[0].remote, c.rows[0].block),
            (Some(1), Some(1), None)
        );
        assert_eq!(
            (c.rows[1].local, c.rows[1].remote, c.rows[1].block),
            (Some(2), Some(2), Some(2))
        );
        // ours 比 theirs 多出的行：右侧为 None 占位
        assert_eq!(
            (c.rows[2].local, c.rows[2].remote, c.rows[2].block),
            (Some(3), None, Some(2))
        );
        assert_eq!(
            (c.rows[3].local, c.rows[3].remote, c.rows[3].block),
            (Some(4), Some(3), None)
        );

        // theirs 比 ours 多行时，左侧多出的行为 None 占位
        let c2 = build_compare("<<<<<<< HEAD\nx\n=======\ny1\ny2\n>>>>>>> r\n");
        assert_eq!(c2.local, vec!["x"]);
        assert_eq!(c2.remote, vec!["y1", "y2"]);
        assert_eq!(c2.rows.len(), 2);
        assert_eq!(
            (c2.rows[0].local, c2.rows[0].remote, c2.rows[0].block),
            (Some(1), Some(1), Some(1))
        );
        assert_eq!(
            (c2.rows[1].local, c2.rows[1].remote, c2.rows[1].block),
            (None, Some(2), Some(1))
        );
    }

    #[test]
    fn test_build_compare_multiple_blocks_diff3() {
        let content = "<<<<<<< .mine\nmine\n||||||| base\nbase\n=======\nremote\n>>>>>>> .r12\nmid\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> other\n";
        let c = build_compare(content);
        assert_eq!(c.local, vec!["mine", "mid", "x"]);
        assert_eq!(c.remote, vec!["remote", "mid", "y"]);
        assert_eq!(c.rows.len(), 3);
        // 两个冲突块分别以各自 start_line 标注；中间上下文行 block 为 None
        assert_eq!(c.rows[0].block, Some(1));
        assert_eq!(c.rows[1].block, None);
        assert_eq!(c.rows[2].block, Some(9));
        assert_eq!(
            (c.rows[0].local, c.rows[0].remote),
            (Some(1), Some(1))
        );
        assert_eq!(
            (c.rows[1].local, c.rows[1].remote),
            (Some(2), Some(2))
        );
        assert_eq!(
            (c.rows[2].local, c.rows[2].remote),
            (Some(3), Some(3))
        );
    }

    #[test]
    fn test_build_compare_no_conflict() {
        let content = "only\nlines\n";
        let c = build_compare(content);
        assert_eq!(c.local, vec!["only", "lines"]);
        assert_eq!(c.remote, vec!["only", "lines"]);
        assert_eq!(c.rows.len(), 2);
        assert!(c.rows.iter().all(|r| r.block.is_none()));
        assert_eq!(
            (c.rows[0].local, c.rows[0].remote),
            (Some(1), Some(1))
        );
        assert_eq!(
            (c.rows[1].local, c.rows[1].remote),
            (Some(2), Some(2))
        );

        // 空内容返回默认空数据
        let empty = build_compare("");
        assert!(empty.local.is_empty() && empty.remote.is_empty() && empty.rows.is_empty());
    }

    #[test]
    fn test_build_compare_empty_block() {
        // 两侧都为空的冲突块（手改标记等极端情况）：保留一行占位，块头仍可见
        let c = build_compare("<<<<<<< HEAD\n=======\n>>>>>>> r\n");
        assert!(c.local.is_empty() && c.remote.is_empty());
        assert_eq!(c.rows.len(), 1);
        assert_eq!(
            (c.rows[0].local, c.rows[0].remote, c.rows[0].block),
            (None, None, Some(1))
        );
    }

    #[test]
    fn test_build_compare_crlf_and_unclosed() {
        // CRLF 文件：行文本不应残留 \r
        let content = "a\r\n<<<<<<< H\r\nL\r\n=======\r\nR\r\n>>>>>>> X\r\nb\r\n";
        let c = build_compare(content);
        assert_eq!(c.local, vec!["a", "L", "b"]);
        assert_eq!(c.remote, vec!["a", "R", "b"]);
        assert_eq!(c.rows.len(), 3);
        assert_eq!(c.rows[1].block, Some(2));

        // 未闭合的冲突标记：parse 不出块，按普通行处理
        let unclosed = build_compare("<<<<<<< HEAD\na\n");
        assert_eq!(unclosed.local, vec!["<<<<<<< HEAD", "a"]);
        assert_eq!(unclosed.remote, vec!["<<<<<<< HEAD", "a"]);
        assert_eq!(unclosed.rows.len(), 2);
        assert!(unclosed.rows.iter().all(|r| r.block.is_none()));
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

        resolve_blocks_in_file_with_path(
            &f,
            &[BlockChoice {
                start_line: 2,
                choice: "theirs".into(),
            }],
            &std::fs::read_to_string(&f).unwrap(),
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

        resolve_blocks_in_file_with_path(
            &f,
            &[BlockChoice {
                start_line: 1,
                choice: "both".into(),
            }],
            &std::fs::read_to_string(&f).unwrap(),
        )
        .unwrap();

        let out = std::fs::read_to_string(&f).unwrap();
        assert_eq!(out, "ours\ntheirs\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---------- 冲突块计数 / 部分解决 ----------

    #[test]
    fn test_count_conflict_blocks_parser_based() {
        use crate::vcs::git::count_conflict_blocks;
        let dir = std::env::temp_dir().join(format!("codemgr_blocks_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 2 个 git 风格块 + 1 个 diff3 块 → 3 块（marker 行数是 3+3+4=10，不能拿来当块数）
        let content = "a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\nm\n<<<<<<< HEAD\np\n=======\nq\n>>>>>>> b\n<<<<<<< ours\nd\n||||||| base\ne\n=======\nf\n>>>>>>> theirs\n";
        std::fs::write(dir.join("c.txt"), content).unwrap();
        assert_eq!(count_conflict_blocks(dir.to_str().unwrap(), "c.txt"), Some(3));
        // 非 UTF-8（二进制）→ None
        std::fs::write(dir.join("b.bin"), [0xFFu8, 0xFE, 0x00]).unwrap();
        assert_eq!(count_conflict_blocks(dir.to_str().unwrap(), "b.bin"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_is_binary_file() {
        use crate::vcs::git::is_binary_file;
        let dir = std::env::temp_dir().join(format!("codemgr_binary_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("text.txt"), "普通文本\r\n第二行\n").unwrap();
        assert!(!is_binary_file(dir.to_str().unwrap(), "text.txt"));
        // 前 8000 字节含 NUL → 二进制
        std::fs::write(dir.join("nul.bin"), [0u8, 1, 2, 3, 0, 0]).unwrap();
        assert!(is_binary_file(dir.to_str().unwrap(), "nul.bin"));
        // 不含 NUL 但不是合法 UTF-8（如 GBK / 其它编码）→ 也按二进制处理
        std::fs::write(dir.join("gbk.txt"), [0xC4, 0xE3, 0xBA, 0xC3]).unwrap();
        assert!(is_binary_file(dir.to_str().unwrap(), "gbk.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_manual_rejects_incomplete_invalid_duplicate_unknown_choices_and_stale_snapshot() {
        let f = std::env::temp_dir().join(format!("codemgr_stale_{}.txt", std::process::id()));
        let block = "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n";
        let content = block.repeat(2);
        let choice = |start_line, s: &str| BlockChoice {start_line, choice: s.into()};
        for choices in [vec![], vec![choice(1,"ours")], vec![choice(1,"ours"), choice(1,"both")],
                        vec![choice(1,"ours"), choice(6,"bad")], vec![choice(1,"ours"), choice(7,"both")]] {
            std::fs::write(&f, &content).unwrap();
            assert!(resolve_blocks_in_file_with_path(&f, &choices, &content).is_err());
            assert_eq!(std::fs::read_to_string(&f).unwrap(), content);
        }
        std::fs::write(&f, "external edit").unwrap();
        assert!(resolve_blocks_in_file_with_path(&f, &[choice(1,"ours"), choice(6,"theirs")], &content).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "external edit");
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn test_auto_partial_preserves_remaining_bytes_and_mixed_eol() {
        let untouched = "<<<<<<< a\nXXXXX\r\n||||||| b\nZ\n=======\r\nYYYYY\n>>>>>>> r\r\n尾部";
        let working = format!("\u{feff}α\r\ncontext\n<<<<<<< H\nold\r\n||||||| b\nold\r\n=======\r\nNEW\n>>>>>>> r\n{untouched}");
        let (r, out) = crate::conflict_engine::plan_auto_resolution("p.txt", &working);
        assert_eq!((r.total_blocks, r.resolved_blocks), (2,1));
        assert!(r.skipped && r.skip_reason.contains("仍有 1 块"));
        assert_eq!(out.unwrap(), format!("\u{feff}α\r\ncontext\nNEW\n{untouched}"));
    }
}
