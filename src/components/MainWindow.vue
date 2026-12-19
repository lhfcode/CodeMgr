<script setup lang="ts">
/**
 * 主窗口内容：左侧项目列表 + 右侧详情（概览/变更/冲突/历史）
 * 在 NMessageProvider 内部渲染，负责把 message API 暴露到 window.$message
 */
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useMessage } from "naive-ui";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import {
  CodeSlashOutline,
  FolderOpenOutline,
  RefreshOutline,
  TerminalOutline,
  CloudDownloadOutline,
  GlobeOutline,
} from "@vicons/ionicons5";
import { api, type Project } from "../api";
import { useProjectStore } from "../stores/projects";
import { useSettingsStore } from "../stores/settings";
import { checkNewVersion } from "../version";
import { createPoller } from "../polling";
import ProjectSidebar from "./ProjectSidebar.vue";
import StatusBadge from "./StatusBadge.vue";
import ScanDialog from "./ScanDialog.vue";
import SettingsDialog from "./SettingsDialog.vue";
import BatchUpdateDialog from "./BatchUpdateDialog.vue";
import CommandPalette from "./CommandPalette.vue";
import OverviewTab from "./tabs/OverviewTab.vue";
import ChangesTab from "./tabs/ChangesTab.vue";
import ConflictTab from "./tabs/ConflictTab.vue";
import HistoryTab from "./tabs/HistoryTab.vue";

const message = useMessage();
// 供所有子组件（对话框等）以 window.$message 方式调用
window.$message = message;

const projectStore = useProjectStore();
const settingsStore = useSettingsStore();

const activeTab = ref("overview");
const addShow = ref(false);
const settingsShow = ref(false);
const batchShow = ref(false);
const batchTargets = ref<Project[]>([]);

const refreshing = ref(false);
const siderCollapsed = ref(false);
const paletteShow = ref(false);
const dragOver = ref(false);
const updating = ref(new Set<string>());
const refreshPoll = createPoller(refreshAll, e => message.error(String(e)));
const updatePoll = createPoller(runAutoPull, e => message.error(String(e)));
let disposed = false;
let updateCheckTimer: ReturnType<typeof setTimeout> | undefined;
let unlistenDrag: (() => void) | null = null;

const configReady = ref(false);
const configLoading = ref(false);
const configError = ref("");
async function initialize() {
  if (configLoading.value || configReady.value) return;
  configLoading.value = true;
  configError.value = "";
  try {
    await projectStore.load();
    await settingsStore.load();
    configReady.value = true;
  } catch (e) {
    configError.value = String(e);
    return;
  } finally {
    configLoading.value = false;
  }
  if (disposed) return;
  window.addEventListener("keydown", onPaletteHotkey);
  void setupDragDrop();
  setupAutoRefresh();
  setupUpdateCheck();
  setupAutoPull();
  await refreshAll();
}
onMounted(initialize);

/** 拖拽文件夹批量添加仓库 */
async function setupDragDrop() {
  try {
    const stop = await getCurrentWebviewWindow().onDragDropEvent((event) => {
      if (disposed) return;
      if (event.payload.type === "over") {
        dragOver.value = true;
      } else if (event.payload.type === "drop") {
        dragOver.value = false;
        void handleDropPaths(event.payload.paths);
      } else {
        dragOver.value = false;
      }
    });
    if (disposed) stop(); else unlistenDrag = stop;
  } catch {
    // 拖拽监听不可用时忽略
  }
}

async function handleDropPaths(paths: string[]) {
  if (!paths.length || disposed) return;
  try {
    const hits = await api.detectManyVcs(paths);
    if (disposed) return;
    const candidates: Project[] = [];
    for (const hit of hits) {
      if (!hit || (hit.vcs !== "git" && hit.vcs !== "svn")) continue;
      const { root: path, vcs } = hit;
      candidates.push({ path, vcs, name: path.split(/[\\/]/).filter(Boolean).pop() || path,
        alias: "", color: "", group: "", auto_update: false });
    }
    if (!candidates.length) { message.warning("拖入的内容中没有发现 Git 或 SVN 仓库"); return; }
    const { added, duplicates } = await projectStore.addProjects(candidates);
    if (disposed) return;
    const skipped = paths.length - candidates.length;
    const counts = [duplicates ? `重复 ${duplicates} 项` : "", skipped ? `未识别 ${skipped} 项` : ""].filter(Boolean).join("，");
    if (added) message.success(`已添加 ${added} 个项目${counts ? `（${counts}）` : ""}`);
    else message.info(`未新增项目（${counts}）`);
  } catch (e) { if (!disposed) message.error(String(e)); }
}

function onPaletteHotkey(e: KeyboardEvent) {
  if (e.defaultPrevented || e.isComposing || e.repeat ||
      (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest('input,textarea,select,[role="textbox"]')))) return;
  if ((e.ctrlKey || e.metaKey) && (e.key === "p" || e.key === "k")) {
    e.preventDefault();
    paletteShow.value = true;
  }
}

/** 定时自动拉取：仅对开启了「自动更新」的仓库执行 */
function setupAutoPull() {
  updatePoll(configReady.value && !disposed ? settingsStore.settings.auto_update_interval_mins * 60_000 : 0);
}

async function runAutoPull() {
  const targets = projectStore.projects.filter((p) => p.auto_update);
  if (targets.length === 0) return;
  for (const p of targets) {
    if (disposed || !settingsStore.settings.auto_update_interval_mins) break;
    if (updating.value.has(p.path) || !projectStore.projects.some(x => x.path === p.path && x.auto_update)) continue;
    updating.value.add(p.path);
    try {
      const r = await api.pull(p.path, p.vcs);
      if (r.record_warning) message.warning(`${p.name} 更新已完成，但更新时间未保存：${r.record_warning}`);
      await api
        .appendAutoLog({
          time: new Date().toISOString(),
          kind: "auto",
          project: p.name,
          path: p.path,
          ok: r.ok,
          has_conflict: r.has_conflict,
          summary: r.output.slice(0, 200),
        })
        .catch(e => message.warning(`${p.name} 的更新日志未保存：${String(e)}`));
      if (r.has_conflict) {
        message.warning(`${p.name} 自动拉取出现冲突，请手动处理`);
      }
    } catch (e) {
      await api
        .appendAutoLog({
          time: new Date().toISOString(),
          kind: "auto",
          project: p.name,
          path: p.path,
          ok: false,
          has_conflict: false,
          summary: String(e).slice(0, 200),
        })
        .catch(e => message.warning(`${p.name} 的更新日志未保存：${String(e)}`));
    } finally {
      updating.value.delete(p.path);
      await projectStore.refreshStatus(p.path);
    }
  }
}

/** 启动后 5 秒静默检查一次更新（可在设置中关闭） */
function setupUpdateCheck() {
  if (!settingsStore.settings.auto_check_update) return;
  updateCheckTimer = setTimeout(async () => {
    try {
      const r = await checkNewVersion();
      if (!disposed && r.hasUpdate) message.info(`发现新版本 ${r.latest}，可在「设置」中前往下载`);
    } catch {
      // 启动检查静默失败；设置页的手动检查会显示具体错误。
    }
  }, 5000);
}

function setupAutoRefresh() {
  refreshPoll(configReady.value && !disposed ? settingsStore.settings.auto_refresh_secs * 1000 : 0);
}

// 设置变化后重建定时器
watch(
  () => settingsStore.settings.auto_refresh_secs,
  () => setupAutoRefresh(),
);
watch(
  () => settingsStore.settings.auto_update_interval_mins,
  () => setupAutoPull(),
);

onUnmounted(() => {
  disposed = true;
  window.removeEventListener("keydown", onPaletteHotkey);
  clearTimeout(updateCheckTimer);
  refreshPoll(0);
  updatePoll(0);
  if (unlistenDrag) unlistenDrag();
});

async function refreshAll() {
  if (refreshing.value) return;
  refreshing.value = true;
  try { await projectStore.refreshAll(); } finally { refreshing.value = false; }
}

const project = computed(() => projectStore.selectedProject);
const status = computed(() =>
  project.value ? projectStore.statuses[project.value.path] : null,
);
const remoteUrl = computed(() =>
  project.value ? projectStore.remoteUrls[project.value.path] || "" : "",
);

function openRemote() {
  const p = project.value;
  if (!p) return;
  api
    .openRepoHome(p.path, p.vcs)
    .catch((e) => message.error(String(e)));
}

function openDir() {
  const p = project.value;
  if (!p) return;
  api
    .openIn(p.path, "explorer")
    .catch((e) => message.error(String(e)));
}

async function pullProject(p: Project, navigate = false) {
  if (updating.value.has(p.path)) return;
  updating.value.add(p.path);
  try {
    const r = await api.pull(p.path, p.vcs);
    if (r.record_warning) message.warning(`${p.name} 更新已完成，但更新时间未保存：${r.record_warning}`);
    if (r.has_conflict) {
      message.warning(`${p.name} 更新出现冲突，请到冲突页处理`);
      if (navigate && project.value?.path === p.path) activeTab.value = "conflict";
    } else if (r.ok) {
      message.success("更新完成");
    } else {
      message.error("更新失败");
    }
  } catch (e) {
    message.error(String(e));
  } finally {
    updating.value.delete(p.path);
    void projectStore.refreshStatus(p.path);
  }
}

function startBatchUpdate() {
  if (!projectStore.batchSelection.length) return;
  batchTargets.value = [...projectStore.batchSelection];
  batchShow.value = true;
}

function onPullOne(p: Project) { void pullProject(p); }

function gotoConflict() {
  activeTab.value = "conflict";
}

/** 命令面板打开指定项目 */
function paletteOpenProject(p: Project) {
  projectStore.batchMode = false;
  projectStore.select(p.path);
}
</script>

<template>
  <div v-if="!configReady" style="padding: 24px">
    <n-alert v-if="configError" type="error" title="无法加载配置，已暂停项目操作">
      <p>{{ configError }}</p>
      <p>请检查文件内容或访问权限，修复后重新读取。CodeMgr 不会用空清单覆盖原文件。</p>
      <n-button @click="initialize">重新读取</n-button>
    </n-alert>
    <span v-else>正在读取配置…</span>
  </div>
  <n-layout v-else has-sider style="height: 100vh">
    <n-layout-sider
      bordered
      :width="288"
      :min-width="240"
      :max-width="420"
      :collapsed-width="64"
      :collapsed="siderCollapsed"
      @update:collapsed="(v: boolean) => (siderCollapsed = v)"
      collapse-mode="width"
      show-trigger="bar"
      style="background: transparent"
    >
      <ProjectSidebar
        @refresh-all="refreshAll"
        :collapsed="siderCollapsed"
        @open-add="addShow = true"
        @open-settings="settingsShow = true"
        @open-palette="paletteShow = true"
        @batch-update="startBatchUpdate"
        @pull-project="onPullOne"
      />
    </n-layout-sider>

    <n-layout-content content-style="height: 100%; display: flex; flex-direction: column; overflow: hidden;">
      <template v-if="project">
        <!-- 项目头部 -->
        <div class="proj-header">
          <div class="proj-title">
            <span class="proj-name">{{ project.name }}</span>
            <StatusBadge :status="status" />
            <n-tag size="small" :bordered="false" round>
              {{ project.vcs === "git" ? "Git" : "SVN" }}
            </n-tag>
          </div>
          <div
            class="proj-path"
            title="点击在资源管理器中打开"
            @click="openDir"
          >
            <n-icon :component="FolderOpenOutline" size="12" />
            <span class="proj-path-text">{{ project.path }}</span>
          </div>
          <div
            v-if="remoteUrl"
            class="proj-remote"
            :title="'点击在浏览器打开：' + remoteUrl"
            @click="openRemote"
          >
            <n-icon :component="GlobeOutline" size="12" />
            <span class="proj-remote-text">{{ remoteUrl }}</span>
          </div>
          <div class="proj-actions">
            <n-space size="small">
              <n-button size="small" :loading="refreshing" @click="refreshAll">
                <template #icon><n-icon :component="RefreshOutline" /></template>
                刷新
              </n-button>
              <n-button size="small" type="primary" :loading="updating.has(project.path)" @click="pullProject(project, true)">
                <template #icon><n-icon :component="CloudDownloadOutline" /></template>
                更新 ({{ project.vcs === "git" ? "pull" : "update" }})
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'explorer').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="FolderOpenOutline" /></template>
                目录
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'vscode').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="CodeSlashOutline" /></template>
                VS Code
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'terminal').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="TerminalOutline" /></template>
                终端
              </n-button>
              <n-button
                size="small"
                title="在浏览器中打开仓库页面"
                @click="api.openRepoHome(project.path, project.vcs).catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="GlobeOutline" /></template>
                浏览器
              </n-button>
            </n-space>
          </div>
        </div>

        <!-- Tab 区域 -->
        <n-tabs
          v-model:value="activeTab"
          type="line"
          size="medium"
          style="flex: 1; min-height: 0; display: flex; flex-direction: column; padding: 0 16px"
          pane-wrapper-style="flex: 1; min-height: 0;"
          pane-style="height: 100%; overflow: hidden;"
        >
          <n-tab-pane name="overview" tab="概览">
            <OverviewTab :project="project" @goto="(t: string) => (activeTab = t)" />
          </n-tab-pane>
          <n-tab-pane name="changes" tab="变更">
            <ChangesTab :project="project" @goto-conflict="gotoConflict" />
          </n-tab-pane>
          <n-tab-pane name="conflict" tab="冲突">
            <ConflictTab :project="project" />
          </n-tab-pane>
          <n-tab-pane name="history" tab="历史">
            <HistoryTab :project="project" />
          </n-tab-pane>
        </n-tabs>
      </template>

      <div v-else class="empty-main">
        <n-empty description="选择左侧项目，或添加新项目" style="margin-top: 120px">
          <template #extra>
            <n-button type="primary" @click="addShow = true">添加项目</n-button>
          </template>
        </n-empty>
      </div>
    </n-layout-content>
  </n-layout>

  <!-- 拖拽遮罩 -->
  <div v-if="dragOver" class="drag-mask">
    <div class="drag-hint">松开鼠标，批量添加仓库（自动向上定位仓库根）</div>
  </div>

  <template v-if="configReady">
  <ScanDialog v-model:show="addShow" />
  <SettingsDialog v-model:show="settingsShow" />
  <BatchUpdateDialog v-model:show="batchShow" :projects="batchTargets" />
  <CommandPalette
    v-model:show="paletteShow"
    @open-add="addShow = true"
    @open-settings="settingsShow = true"
    @batch-update="startBatchUpdate"
    @refresh-all="refreshAll"
    @pull-project="onPullOne"
    @open-project="paletteOpenProject"
  />
  </template>
</template>

<style>
html,
body,
#app {
  height: 100%;
  margin: 0;
  padding: 0;
  font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
  font-size: 14px;
  overflow: hidden;
}
.proj-header {
  flex: none;
  padding: 14px 16px 0;
}
.proj-title {
  display: flex;
  align-items: center;
  gap: 10px;
}
.proj-name {
  font-size: 17px;
  font-weight: 700;
}
.proj-path {
  display: flex;
  align-items: center;
  gap: 4px;
  color: #999;
  font-size: 12px;
  margin-top: 3px;
  cursor: pointer;
  max-width: 100%;
  overflow: hidden;
}
.proj-path:hover {
  color: #2080f0;
}
.proj-path-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.proj-remote {
  display: flex;
  align-items: center;
  gap: 4px;
  color: #999;
  font-size: 12px;
  margin-top: 2px;
  cursor: pointer;
  max-width: 100%;
  overflow: hidden;
}
.proj-remote:hover {
  color: #2080f0;
}
.proj-remote-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.proj-actions {
  margin-top: 10px;
  display: flex;
  align-items: center;
  gap: 10px;
}
.palette-btn {
  flex: none;
}
.drag-mask {
  position: fixed;
  inset: 0;
  z-index: 2000;
  background: rgba(0, 120, 212, 0.15);
  border: 3px dashed #2080f0;
  display: flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}
.drag-hint {
  background: #fff;
  padding: 24px 40px;
  border-radius: 10px;
  font-size: 16px;
  font-weight: 600;
  box-shadow: 0 8px 40px rgba(0, 0, 0, 0.2);
}
.empty-main {
  flex: 1;
  display: flex;
  align-items: flex-start;
  justify-content: center;
}
</style>
