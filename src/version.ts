import { getVersion } from "@tauri-apps/api/app";

const RELEASE_API = "https://api.github.com/repos/lhfcode/CodeMgr/releases/latest";
const RELEASES = "https://github.com/lhfcode/CodeMgr/releases";
export interface UpdateCheckResult {
  hasUpdate: boolean;
  current: string;
  latest: string;
  url: string;
}

export function displayVersion(raw: string): string {
  const tag = raw.trim().replace(/^v/i, "");
  return tag ? "v" + tag : "—";
}

// Git tags may omit a minor/patch component. Otherwise use SemVer precedence;
// never interpret an invalid tag as version zero or silently drop a fourth component.
function parseVersion(raw: string) {
  const match = /^v?(0|[1-9]\d*)(?:\.(0|[1-9]\d*))?(?:\.(0|[1-9]\d*))?(?:-([\da-z-]+(?:\.[\da-z-]+)*))?(?:\+[\da-z-]+(?:\.[\da-z-]+)*)?$/i.exec(raw.trim());
  const pre = match?.[4]?.split(".") ?? [];
  if (!match || pre.some(id => /^0\d+$/.test(id))) throw new Error("版本格式无效，无法判断是否有更新");
  return { core: [match[1], match[2] ?? "0", match[3] ?? "0"], pre };
}

const order = (a: string, b: string) => a === b ? 0 : a < b ? -1 : 1;
// Digit strings are canonical: length first avoids precision loss for long identifiers.
const numeric = (a: string, b: string) => Math.sign(a.length - b.length) || order(a, b);
export function compareVersions(a: string, b: string): number {
  const x = parseVersion(a), y = parseVersion(b);
  for (let i = 0; i < 3; i++) {
    const cmp = numeric(x.core[i], y.core[i]);
    if (cmp) return cmp;
  }
  if (!x.pre.length || !y.pre.length) return Number(!x.pre.length) - Number(!y.pre.length);
  for (let i = 0; i < Math.min(x.pre.length, y.pre.length); i++) {
    const l = x.pre[i], r = y.pre[i];
    if (l === r) continue;
    const ln = /^\d+$/.test(l), rn = /^\d+$/.test(r);
    return ln && rn ? numeric(l, r) : ln !== rn ? (ln ? -1 : 1) : order(l, r);
  }
  return Math.sign(x.pre.length - y.pre.length);
}

/** Cover both the request and reading its response body with one deadline. */
export async function checkNewVersion(): Promise<UpdateCheckResult> {
  const signal = AbortSignal.timeout(8000);
  let data: { tag_name?: unknown; html_url?: unknown };
  try {
    const res = await fetch(RELEASE_API, { headers: { Accept: "application/vnd.github+json" }, signal });
    if (!res.ok) throw new Error(`GitHub 返回 HTTP ${res.status}`);
    data = await res.json();
  } catch (e) {
    if (signal.aborted) throw new Error("检查更新超时（8 秒），请稍后重试");
    throw new Error("检查更新失败：" + String(e));
  }
  if (typeof data?.tag_name !== "string") throw new Error("GitHub 未返回版本号");
  const current = await getVersion();
  return { hasUpdate: compareVersions(data.tag_name, current) > 0,
    current: displayVersion(current), latest: displayVersion(data.tag_name),
    url: typeof data.html_url === "string" && data.html_url ? data.html_url : RELEASES };
}
