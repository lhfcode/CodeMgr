/**
 * 版本检查：通过 GitHub Releases API 比较当前与最新版本
 */
import { getVersion } from "@tauri-apps/api/app";

const RELEASE_API =
  "https://api.github.com/repos/lhfcode/CodeMgr/releases/latest";

export interface UpdateCheckResult {
  hasUpdate: boolean;
  current: string;
  latest: string;
  url: string;
}

/** 比较 a 与 b（major.minor.patch），返回 1/0/-1 */
export function compareVersions(a: string, b: string): number {
  const pa = a.replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  const pb = b.replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < 3; i++) {
    if ((pa[i] ?? 0) > (pb[i] ?? 0)) return 1;
    if ((pa[i] ?? 0) < (pb[i] ?? 0)) return -1;
  }
  return 0;
}

/** 检查更新；网络失败返回 null（静默处理） */
export async function checkNewVersion(): Promise<UpdateCheckResult | null> {
  try {
    const res = await fetch(RELEASE_API, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!res.ok) return null;
    const data = (await res.json()) as {
      tag_name?: string;
      html_url?: string;
    };
    const latest = (data.tag_name ?? "").trim();
    if (!latest) return null;
    const current = await getVersion();
    return {
      hasUpdate: compareVersions(latest, current) > 0,
      current,
      latest,
      url: data.html_url ?? "https://github.com/lhfcode/CodeMgr/releases",
    };
  } catch {
    return null;
  }
}
