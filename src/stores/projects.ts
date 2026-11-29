import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, type Project, type RepoStatus } from "../api";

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

  async function load() {
    projects.value = await api.loadProjects();
    loaded.value = true;
  }

  async function persist() {
    await api.saveProjects(projects.value);
  }

  async function addProject(p: Project) {
    if (projects.value.some((x) => x.path === p.path)) return false;
    projects.value.push(p);
    await persist();
    refreshStatus(p.path);
    loadRemoteUrl(p.path);
    return true;
  }

  async function removeProject(path: string) {
    projects.value = projects.value.filter((p) => p.path !== path);
    delete statuses.value[path];
    if (selectedPath.value === path) selectedPath.value = null;
    checkedPaths.value = checkedPaths.value.filter((c) => c !== path);
    await persist();
  }

  async function setGroup(path: string, group: string) {
    const p = projects.value.find((x) => x.path === path);
    if (p) {
      p.group = group;
      await persist();
    }
  }

  /** 设置别名 / 颜色标记 */
  async function setMeta(
    path: string,
    patch: Partial<Pick<Project, "alias" | "color" | "auto_update">>,
  ) {
    const p = projects.value.find((x) => x.path === path);
    if (p) {
      Object.assign(p, patch);
      await persist();
    }
  }

  async function refreshStatus(path: string) {
    const p = projects.value.find((x) => x.path === path);
    if (!p) return;
    try {
      statuses.value[path] = await api.getStatus(p.path, p.vcs);
    } catch (e) {
      statuses.value[path] = {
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
  }

  async function refreshAll() {
    await Promise.all(projects.value.map((p) => refreshStatus(p.path)));
  }

  /** 懒加载并缓存项目的远程地址 */
  async function loadRemoteUrl(path: string) {
    const p = projects.value.find((x) => x.path === path);
    if (!p || remoteUrls.value[path]) return;
    try {
      remoteUrls.value[path] = await api.getRemoteUrl(p.path, p.vcs);
    } catch {
      // 无远程地址等情况：不展示
    }
  }

  function select(path: string | null) {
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
    groups,
    displayName,
    load,
    persist,
    addProject,
    removeProject,
    setGroup,
    setMeta,
    refreshStatus,
    refreshAll,
    select,
  };
});
