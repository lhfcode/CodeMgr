import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, type Project, type RepoStatus } from "../api";

/** 只用于登记去重；保留 UNC 前缀及盘符根，绝不改写展示/调用 VCS 的路径。 */
export function projectPathKey(path: string): string {
  const folded = path.replace(/\\/g, "/").toLowerCase();
  const prefix = folded.startsWith("//") ? "//" : folded.startsWith("/") ? "/" : "";
  const body = folded.slice(prefix.length).split("/").filter(Boolean).join("/");
  // C: 是盘符相对路径，与 C:/ 不同。
  if (!prefix && /^[a-z]:\/+$/.test(folded)) return body + "/";
  return prefix + body;
}

export const useProjectStore = defineStore("projects", () => {
  const projects = ref<Project[]>([]);
  const statuses = ref<Record<string, RepoStatus>>({});
  /** 项目远程地址缓存（path -> url），懒加载 */
  const remoteUrls = ref<Record<string, string>>({});
  const selectedPath = ref<string | null>(null);
  const search = ref("");
  const batchMode = ref(false);
  const checkedPaths = ref<string[]>([]);
  const loaded = ref(false);

  const selectedProject = computed(
    () => projects.value.find((p) => p.path === selectedPath.value) ?? null,
  );

  /** 显示名：别名优先 */
  function displayName(p: Project): string {
    return p.alias || p.name;
  }

  /** 按搜索词过滤后的项目 */
  const filteredProjects = computed(() => {
    const kw = search.value.trim().toLowerCase();
    if (!kw) return projects.value;
    return projects.value.filter(
      (p) =>
        p.name.toLowerCase().includes(kw) ||
        p.path.toLowerCase().includes(kw) ||
        (p.alias && p.alias.toLowerCase().includes(kw)),
    );
  });

  // 隐藏的勾选在取消搜索后恢复，但从当前搜索发起的更新不能包含它们。
  const batchSelection = computed(() => {
    const checked = new Set(checkedPaths.value);
    return filteredProjects.value.filter(p => checked.has(p.path));
  });
  const allFilteredChecked = computed(() => filteredProjects.value.length > 0 &&
    batchSelection.value.length === filteredProjects.value.length);
  const someFilteredChecked = computed(() => batchSelection.value.length > 0 && !allFilteredChecked.value);
  function toggleFilteredSelection(checked: boolean) {
    const next = new Set(checkedPaths.value);
    for (const p of filteredProjects.value) {
      if (checked) next.add(p.path); else next.delete(p.path);
    }
    checkedPaths.value = [...next];
  }

  /** 分组映射：组名 -> 项目列表（空分组名为"默认分组"） */
  const groups = computed(() => {
    const map = new Map<string, Project[]>();
    for (const p of filteredProjects.value) {
      const g = p.group || "默认分组";
      if (!map.has(g)) map.set(g, []);
      map.get(g)!.push(p);
    }
    return map;
  });

  // 每个路径、每类读取各有独立令牌；显式刷新始终发起新读取，不复用写操作前的结果。
  const statusRequests = new Map<string, symbol>();
  const remoteRequests = new Map<string, symbol>();

  function publishProjects(next: Project[]) {
    const members = new Map(next.map(p => [p.path, p.vcs]));
    for (const p of projects.value) {
      if (members.get(p.path) === p.vcs) continue;
      statusRequests.delete(p.path);
      remoteRequests.delete(p.path);
      delete statuses.value[p.path];
      delete remoteUrls.value[p.path];
    }
    if (selectedPath.value !== null && !members.has(selectedPath.value)) selectedPath.value = null;
    checkedPaths.value = checkedPaths.value.filter(path => members.has(path));
    projects.value = next;
  }

  async function load() {
    publishProjects(await api.loadProjects());
    loaded.value = true;
  }

  // 在队列内从最新已保存状态派生下一版。写入失败时不发布到界面，也不阻塞后续重试。
  let saves = Promise.resolve();
  function changeProjects(change: (current: Project[]) => Project[] | null) {
    const result = saves.then(async () => {
      if (!loaded.value) throw new Error("项目清单尚未加载，不能保存");
      const next = change(projects.value);
      if (!next) return false;
      await api.saveProjects(next);
      publishProjects(next);
      return true;
    });
    saves = result.then(() => {}, () => {});
    return result;
  }

  async function addProjects(candidates: Project[]): Promise<{ added: number; duplicates: number }> {
    const batch = candidates.map(p => ({ ...p }));
    const added: Project[] = [];
    await changeProjects(list => {
      const seen = new Set(list.map(p => projectPathKey(p.path)));
      for (const p of batch) {
        const key = projectPathKey(p.path);
        if (seen.has(key)) continue;
        seen.add(key);
        added.push(p);
      }
      return added.length ? [...list, ...added] : null;
    });
    for (const p of added) {
      void refreshStatus(p.path);
      void loadRemoteUrl(p.path);
    }
    return { added: added.length, duplicates: batch.length - added.length };
  }

  async function addProject(p: Project): Promise<boolean> {
    return (await addProjects([p])).added === 1;
  }

  async function removeProject(path: string) {
    await changeProjects(list => list.filter(p => p.path !== path));
  }

  function setGroup(path: string, group: string) {
    return setMeta(path, { group });
  }

  function setMeta(path: string, patch: Partial<Pick<Project, "alias" | "group" | "color" | "auto_update">>) {
    return changeProjects(list => list.some(p => p.path === path)
      ? list.map(p => p.path === path ? { ...p, ...patch } : p) : null);
  }

  async function refreshStatus(path: string) {
    const p = projects.value.find((x) => x.path === path);
    if (!p) return;
    const request = Symbol();
    statusRequests.set(path, request);
    let status: RepoStatus;
    try {
      status = await api.getStatus(path, p.vcs);
    } catch (e) {
      status = {
        vcs: p.vcs,
        branch: "",
        ahead: 0,
        behind: 0,
        changes: [],
        conflict_count: 0,
        clean: false,
        error: String(e),
        last_fetched: null,
      };
    }
    if (statusRequests.get(path) !== request) return;
    statusRequests.delete(path);
    statuses.value[path] = status;
  }

  async function refreshAll() {
    await Promise.all(projects.value.map((p) => refreshStatus(p.path)));
  }

  /** 懒加载并缓存项目的远程地址 */
  async function loadRemoteUrl(path: string) {
    const p = projects.value.find((x) => x.path === path);
    if (!p || remoteUrls.value[path]) return;
    const request = Symbol();
    remoteRequests.set(path, request);
    try {
      const url = await api.getRemoteUrl(path, p.vcs);
      if (remoteRequests.get(path) === request) remoteUrls.value[path] = url;
    } catch {
      // 无远程地址等情况：不展示
    } finally {
      if (remoteRequests.get(path) === request) remoteRequests.delete(path);
    }
  }

  function select(path: string | null) {
    if (path !== null && !projects.value.some(p => p.path === path)) return;
    selectedPath.value = path;
    if (path && !batchMode.value) {
      // 确保所选项目状态新鲜
      refreshStatus(path);
      loadRemoteUrl(path);
    }
  }

  return {
    projects,
    statuses,
    remoteUrls,
    selectedPath,
    selectedProject,
    search,
    batchMode,
    checkedPaths,
    loaded,
    filteredProjects,
    batchSelection, allFilteredChecked, someFilteredChecked, toggleFilteredSelection,
    groups,
    displayName,
    load,
    addProject,
    addProjects,
    removeProject,
    setGroup,
    setMeta,
    refreshStatus,
    refreshAll,
    select,
  };
});
